//! Printer-initiated connections: the server side of the Prusa Buddy
//! "Connect" protocol.
//!
//! A printer opens a WebSocket to `/p/ws`, authenticates with its fingerprint
//! and token, and streams telemetry and events. The hub keeps the latest
//! [`Snapshot`] of each printer. This listener is authenticated by printer
//! credentials only; it has no user identity and exposes no user-level
//! operation. See `docs/printer-connect/`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use axum::extract::ws::Message;
use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub mod frame;
mod session;
pub mod snapshot;
pub mod wire;
mod ws;

pub use snapshot::Snapshot;
pub use ws::router;

use frame::{FrameError, ServerMessage};
use wire::Command;

/// WebSocket subprotocol the printer requires in the `101` response.
pub const SUBPROTOCOL: &str = "prusa-connect";
/// Length of the fingerprint prefix the printer sends in its `Fingerprint` header.
pub const FINGERPRINT_HEADER_LEN: usize = 16;
/// Longest token the printer can store.
pub const MAX_TOKEN_LEN: usize = 20;

/// Size and timing limits of a session.
#[derive(Clone, Debug)]
pub struct ConnectLimits {
    /// Largest reassembled message accepted from a printer.
    pub max_message_bytes: usize,
    /// Largest single WebSocket frame accepted from a printer.
    pub max_frame_bytes: usize,
    /// A session with no frame for this long is closed.
    pub idle_timeout: Duration,
    /// Interval of Starstar's own pings, to detect half-open connections.
    pub ping_interval: Duration,
    /// Messages queued towards one printer.
    pub outbound_queue: usize,
}

impl Default for ConnectLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 256 * 1024,
            max_frame_bytes: 64 * 1024,
            idle_timeout: Duration::from_secs(45),
            ping_interval: Duration::from_secs(30),
            outbound_queue: 16,
        }
    }
}

/// What the hub needs to know to authenticate a printer.
#[derive(Clone, Debug)]
pub struct Credential {
    /// Name of the printer record the connection belongs to.
    pub printer: String,
    /// SHA-256 of the token; see [`hash_token`].
    pub token_hash: [u8; 32],
}

/// Hash stored for a token. Tokens are 20 random characters, so a fast hash
/// without salt is enough to keep the stored value from being a credential.
pub fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Source of printer credentials.
pub trait ConnectStore: Send + Sync + 'static {
    /// The credential bound to the first 16 characters of a fingerprint.
    fn credential<'a>(&'a self, fingerprint_prefix: &'a str) -> BoxFuture<'a, Option<Credential>>;
}

/// A credential store held in memory. Nothing survives a restart.
#[derive(Default)]
pub struct MemoryConnectStore {
    credentials: Mutex<HashMap<String, Credential>>,
}

impl MemoryConnectStore {
    /// Binds `token` and `printer` to a fingerprint (any length; only the first
    /// 16 characters are used).
    pub fn insert(&self, fingerprint: &str, printer: &str, token: &str) {
        let prefix: String = fingerprint.chars().take(FINGERPRINT_HEADER_LEN).collect();
        lock(&self.credentials).insert(
            prefix,
            Credential {
                printer: printer.to_owned(),
                token_hash: hash_token(token),
            },
        );
    }
}

impl ConnectStore for MemoryConnectStore {
    fn credential<'a>(&'a self, fingerprint_prefix: &'a str) -> BoxFuture<'a, Option<Credential>> {
        let found = lock(&self.credentials).get(fingerprint_prefix).cloned();
        Box::pin(async move { found })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("printer is not connected")]
    NotConnected,
    #[error("the printer's outbound queue is full")]
    QueueFull,
    #[error(transparent)]
    Frame(#[from] FrameError),
}

struct SessionHandle {
    id: u64,
    cancel: CancellationToken,
    outbound: mpsc::Sender<Message>,
    next_command_id: u32,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, SessionHandle>,
    snapshots: HashMap<String, Snapshot>,
    next_session_id: u64,
}

/// The live sessions and the latest snapshot of every printer that connected.
pub struct ConnectHub {
    store: Arc<dyn ConnectStore>,
    limits: ConnectLimits,
    inner: Mutex<Inner>,
}

/// What a new session needs to run.
pub(crate) struct SessionParts {
    pub id: u64,
    pub cancel: CancellationToken,
    pub outbound: mpsc::Receiver<Message>,
}

impl ConnectHub {
    pub fn new(store: Arc<dyn ConnectStore>, limits: ConnectLimits) -> Arc<Self> {
        Arc::new(Self {
            store,
            limits,
            inner: Mutex::default(),
        })
    }

    /// A hub with an empty in-memory store: every printer is unknown.
    pub fn empty() -> Arc<Self> {
        Self::new(
            Arc::new(MemoryConnectStore::default()),
            ConnectLimits::default(),
        )
    }

    pub fn limits(&self) -> &ConnectLimits {
        &self.limits
    }

    /// The latest state of a printer that has connected since startup, kept
    /// after it disconnects.
    pub fn snapshot(&self, printer: &str) -> Option<Snapshot> {
        lock(&self.inner).snapshots.get(printer).cloned()
    }

    pub fn is_connected(&self, printer: &str) -> bool {
        lock(&self.inner).sessions.contains_key(printer)
    }

    /// Queues a `J` command and returns the id the printer will echo.
    pub fn send_command(&self, printer: &str, command: Command) -> Result<u32, SendError> {
        let mut inner = lock(&self.inner);
        let session = inner
            .sessions
            .get_mut(printer)
            .ok_or(SendError::NotConnected)?;
        let id = session.next_command_id;
        let message = ServerMessage::Command { id, command };
        enqueue(session, &message)?;
        // Id 0 means "unknown id" to the printer; skip it on wrap-around.
        session.next_command_id = id.checked_add(1).unwrap_or(1);
        Ok(id)
    }

    /// Queues any server message.
    pub fn send(&self, printer: &str, message: &ServerMessage) -> Result<(), SendError> {
        let mut inner = lock(&self.inner);
        let session = inner
            .sessions
            .get_mut(printer)
            .ok_or(SendError::NotConnected)?;
        enqueue(session, message)
    }

    pub(crate) async fn credential(&self, fingerprint_prefix: &str) -> Option<Credential> {
        self.store.credential(fingerprint_prefix).await
    }

    /// Registers a session for `printer`. A session that is already there is
    /// cancelled: a printer that lost its network reconnects before the old
    /// TCP connection times out.
    pub(crate) fn begin_session(&self, printer: &str) -> SessionParts {
        let mut inner = lock(&self.inner);
        inner.next_session_id += 1;
        let id = inner.next_session_id;
        let cancel = CancellationToken::new();
        let (tx, rx) = mpsc::channel(self.limits.outbound_queue);
        let old = inner.sessions.insert(
            printer.to_owned(),
            SessionHandle {
                id,
                cancel: cancel.clone(),
                outbound: tx,
                next_command_id: 1,
            },
        );
        if let Some(old) = old {
            old.cancel.cancel();
        }
        inner.snapshots.entry(printer.to_owned()).or_default();
        SessionParts {
            id,
            cancel,
            outbound: rx,
        }
    }

    /// Removes the session unless a newer one replaced it.
    pub(crate) fn end_session(&self, printer: &str, id: u64) {
        let mut inner = lock(&self.inner);
        if inner.sessions.get(printer).is_some_and(|s| s.id == id) {
            inner.sessions.remove(printer);
        }
    }

    /// Updates the snapshot, only while `id` is still the printer's session.
    pub(crate) fn update_snapshot(&self, printer: &str, id: u64, f: impl FnOnce(&mut Snapshot)) {
        let mut inner = lock(&self.inner);
        if !inner.sessions.get(printer).is_some_and(|s| s.id == id) {
            return;
        }
        let snapshot = inner.snapshots.entry(printer.to_owned()).or_default();
        f(snapshot);
        snapshot.last_seen = Some(SystemTime::now());
    }
}

fn enqueue(session: &SessionHandle, message: &ServerMessage) -> Result<(), SendError> {
    let bytes = message.encode()?;
    let ws = match message {
        // J and G are UTF-8 by construction.
        ServerMessage::Command { .. } | ServerMessage::Gcode { .. } => Message::Text(
            String::from_utf8(bytes)
                .map_err(|_| FrameError::NotUtf8)?
                .into(),
        ),
        ServerMessage::FileData { .. } => Message::Binary(bytes.into()),
    };
    session
        .outbound
        .try_send(ws)
        .map_err(|_| SendError::QueueFull)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
