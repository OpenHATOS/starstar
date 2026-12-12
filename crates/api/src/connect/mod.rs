//! Printer-initiated connections: the server side of the Prusa Buddy
//! "Connect" protocol.
//!
//! A printer opens a WebSocket to `/p/ws`, authenticates with its fingerprint
//! and token, and streams telemetry and events. The hub keeps the latest
//! [`Snapshot`] of each printer. This listener is authenticated by printer
//! credentials only; it has no user identity and exposes no user-level
//! operation. See `docs/printer-connect/`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::extract::ws::Message;
use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub mod frame;
pub mod register;
mod serve;
mod session;
pub mod snapshot;
pub mod wire;
mod ws;

pub use register::{ClaimError, ClaimInfo, Poll, Registrations};
pub use serve::MAX_SEGMENT;
pub use snapshot::Snapshot;
pub use wire::RegisterRequest;

use frame::{FrameError, ServerMessage};
use serve::{Download, DownloadMatch};
use wire::{Command, Event, EventKind};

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
    /// How long to wait for a command reply.
    pub command_timeout: Duration,
    /// How long to wait for a file download's first `TRANSFER_INFO`.
    pub download_timeout: Duration,
    /// How long to wait for the printer's initial INFO event.
    pub info_wait: Duration,
}

impl Default for ConnectLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 256 * 1024,
            max_frame_bytes: 64 * 1024,
            idle_timeout: Duration::from_secs(45),
            ping_interval: Duration::from_secs(30),
            outbound_queue: 16,
            command_timeout: Duration::from_secs(30),
            download_timeout: Duration::from_secs(10),
            info_wait: Duration::from_secs(5),
        }
    }
}

/// What the hub needs to know to authenticate a printer.
#[derive(Clone, Debug)]
pub struct Credential {
    /// Name of the printer record the connection belongs to.
    pub printer: String,
    /// Full fingerprint bound during pairing.
    pub fingerprint: String,
    /// SHA-256 of the token; see [`hash_token`].
    pub token_hash: [u8; 32],
}

/// Hash stored for a token. Tokens are 20 random characters, so a fast hash
/// without salt is enough to keep the stored value from being a credential.
pub fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// A claim that could not be bound to its printer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindKind {
    Conflict,
    Internal,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct BindError {
    pub kind: BindKind,
    pub message: String,
}

impl BindError {
    pub fn conflict(message: &str) -> Self {
        Self {
            kind: BindKind::Conflict,
            message: message.to_owned(),
        }
    }

    pub fn internal() -> Self {
        Self {
            kind: BindKind::Internal,
            message: "credential store unavailable".to_owned(),
        }
    }
}

/// Source of printer credentials.
pub trait ConnectStore: Send + Sync + 'static {
    /// The credential bound to the first 16 characters of a fingerprint.
    fn credential<'a>(&'a self, fingerprint_prefix: &'a str) -> BoxFuture<'a, Option<Credential>>;

    /// Binds a token to a printer and its full fingerprint. Replaces a token
    /// the same printer held before.
    fn bind<'a>(
        &'a self,
        printer: &'a str,
        fingerprint: &'a str,
        token_hash: [u8; 32],
    ) -> BoxFuture<'a, Result<(), BindError>>;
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
        lock(&self.credentials).insert(
            prefix(fingerprint),
            Credential {
                printer: printer.to_owned(),
                fingerprint: fingerprint.to_owned(),
                token_hash: hash_token(token),
            },
        );
    }

    fn bind_inner(
        &self,
        printer: &str,
        fingerprint: &str,
        token_hash: [u8; 32],
    ) -> Result<(), BindError> {
        let prefix = prefix(fingerprint);
        let mut credentials = lock(&self.credentials);
        if credentials
            .get(&prefix)
            .is_some_and(|credential| credential.printer != printer)
        {
            return Err(BindError::conflict(
                "the fingerprint is already bound to another printer",
            ));
        }
        credentials.retain(|_, credential| credential.printer != printer);
        credentials.insert(
            prefix,
            Credential {
                printer: printer.to_owned(),
                fingerprint: fingerprint.to_owned(),
                token_hash,
            },
        );
        Ok(())
    }
}

fn prefix(fingerprint: &str) -> String {
    fingerprint.chars().take(FINGERPRINT_HEADER_LEN).collect()
}

impl ConnectStore for MemoryConnectStore {
    fn credential<'a>(&'a self, fingerprint_prefix: &'a str) -> BoxFuture<'a, Option<Credential>> {
        let found = lock(&self.credentials).get(fingerprint_prefix).cloned();
        Box::pin(async move { found })
    }

    fn bind<'a>(
        &'a self,
        printer: &'a str,
        fingerprint: &'a str,
        token_hash: [u8; 32],
    ) -> BoxFuture<'a, Result<(), BindError>> {
        Box::pin(async move { self.bind_inner(printer, fingerprint, token_hash) })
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

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("printer is not connected")]
    NotConnected,
    #[error("the printer's outbound queue is full")]
    QueueFull,
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("the printer did not reply in time")]
    Timeout,
    #[error("the printer reconnected before replying")]
    Replaced,
    #[error("the printer no longer offers that dialog action")]
    DialogUnavailable,
    #[error("the requested job or transfer is no longer current")]
    TargetChanged,
}

impl From<SendError> for CommandError {
    fn from(err: SendError) -> Self {
        match err {
            SendError::NotConnected => Self::NotConnected,
            SendError::QueueFull => Self::QueueFull,
            SendError::Frame(err) => Self::Frame(err),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("a download is already running on this printer")]
    Busy,
    #[error("the printer is not connected")]
    NotConnected,
    #[error("the path must be under /usb/ and free of `..`")]
    ForbiddenPath,
    #[error("the hash must be 1 to 28 characters")]
    BadHash,
    #[error("cannot read the file: {0}")]
    Io(std::io::Error),
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("the printer did not reply in time")]
    Timeout,
    #[error("the printer reconnected before replying")]
    Replaced,
    #[error("the printer's outbound queue is full")]
    QueueFull,
    #[error("the printer refused the download: {0}")]
    Refused(String),
}

impl From<CommandError> for DownloadError {
    fn from(err: CommandError) -> Self {
        match err {
            CommandError::NotConnected => Self::NotConnected,
            CommandError::QueueFull => Self::QueueFull,
            CommandError::Frame(err) => Self::Frame(err),
            CommandError::Timeout => Self::Timeout,
            CommandError::Replaced => Self::Replaced,
            CommandError::DialogUnavailable => {
                Self::Refused("dialog action unavailable".to_owned())
            }
            CommandError::TargetChanged => Self::Refused("job or transfer changed".to_owned()),
        }
    }
}

/// How a command ended. `ACCEPTED` is not terminal: the reply follows later.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandOutcome {
    /// The command's own data event: `INFO`, `JOB_INFO`, `FILE_INFO`, ...
    Data(Event),
    Finished,
    Failed(Event),
    Rejected(Event),
}

struct PendingCommand {
    expected: Option<EventKind>,
    starts_download: bool,
    reply: oneshot::Sender<CommandOutcome>,
}

struct InFlightGuard<'a> {
    hub: &'a ConnectHub,
    printer: &'a str,
    session_id: u64,
    command_id: u32,
    armed: bool,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        let mut inner = lock(&self.hub.inner);
        if let Some(session) = inner.sessions.get_mut(self.printer)
            && session.id == self.session_id
        {
            if self.armed {
                session.pending.remove(&self.command_id);
                session.cancel.cancel();
            }
            session.in_flight = false;
        }
    }
}

struct SessionHandle {
    id: u64,
    cancel: CancellationToken,
    outbound: mpsc::Sender<Message>,
    next_command_id: u32,
    in_flight: bool,
    pending: HashMap<u32, PendingCommand>,
    command_lock: Arc<tokio::sync::Mutex<()>>,
    command_slots: Arc<tokio::sync::Semaphore>,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, SessionHandle>,
    snapshots: HashMap<String, Snapshot>,
    downloads: HashMap<String, Download>,
    upload_locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    next_session_id: u64,
}

/// The live sessions and the latest snapshot of every printer that connected.
pub struct ConnectHub {
    store: Arc<dyn ConnectStore>,
    limits: ConnectLimits,
    registrations: Registrations,
    trusted_proxies: Mutex<Vec<ipnet::IpNet>>,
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
        Self::with_registrations(
            store,
            limits,
            Registrations::new(register::REGISTRATION_TTL),
        )
    }

    fn with_registrations(
        store: Arc<dyn ConnectStore>,
        limits: ConnectLimits,
        registrations: Registrations,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            limits,
            registrations,
            trusted_proxies: Mutex::default(),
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

    /// Proxies whose `X-Forwarded-For` is trusted for rate limiting.
    pub fn set_trusted_proxies(&self, proxies: Vec<ipnet::IpNet>) {
        *lock(&self.trusted_proxies) = proxies;
    }

    pub(crate) fn trusted_proxies(&self) -> Vec<ipnet::IpNet> {
        lock(&self.trusted_proxies).clone()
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

    /// Close an active session after its printer credential is revoked.
    pub fn disconnect(&self, printer: &str) {
        if let Some(session) = lock(&self.inner).sessions.get(printer) {
            session.cancel.cancel();
        }
    }

    /// True while a file download is registered for `printer`.
    pub fn is_downloading(&self, printer: &str) -> bool {
        lock(&self.inner).downloads.contains_key(printer)
    }

    /// Reserve one upload per printer, including staging and overwrite.
    pub(crate) fn try_reserve_upload(
        &self,
        printer: &str,
    ) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        let mutex = lock(&self.inner)
            .upload_locks
            .entry(printer.to_owned())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone();
        mutex.try_lock_owned().ok()
    }

    /// Starts a pairing: returns the code the printer shows on its screen.
    pub fn start_registration(&self, request: RegisterRequest) -> String {
        self.registrations.insert(request)
    }

    /// What the printer's poll learns: pending, or the token once claimed.
    pub fn poll_registration(&self, code: &str) -> Option<Poll> {
        self.registrations.poll(code)
    }

    /// Binds a claimed code to `printer` and mints its token. The printer
    /// collects the token on its next poll.
    pub async fn claim_registration(
        &self,
        code: &str,
        printer: &str,
    ) -> Result<ClaimInfo, ClaimError> {
        let claim = self.registrations.claim(code, printer)?;
        let mut rollback = ClaimRollback {
            hub: self,
            code,
            armed: true,
        };
        let fingerprint = claim.fingerprint.clone();
        if let Err(err) = self
            .store
            .bind(printer, &fingerprint, hash_token(&claim.token))
            .await
        {
            self.registrations.revert(code);
            return Err(ClaimError::Bind(err));
        }
        self.registrations.finish(code, claim.token.clone());
        rollback.armed = false;
        self.disconnect(printer);
        Ok(claim)
    }

    /// Queues a `J` command and returns the id the printer will echo.
    pub fn send_command(&self, printer: &str, command: Command) -> Result<u32, SendError> {
        let mut inner = lock(&self.inner);
        let session = inner
            .sessions
            .get_mut(printer)
            .ok_or(SendError::NotConnected)?;
        let id = allocate_id(session);
        enqueue(session, &ServerMessage::Command { id, command })?;
        Ok(id)
    }

    /// Queues a command and waits for its reply, up to
    /// [`ConnectLimits::command_timeout`].
    pub async fn request(
        &self,
        printer: &str,
        command: Command,
    ) -> Result<CommandOutcome, CommandError> {
        self.request_with_timeout(printer, command, self.limits.command_timeout)
            .await
    }

    /// Queues a command and waits for its reply. Commands are serialized per
    /// session and the number of waiting callers is bounded.
    pub async fn request_with_timeout(
        &self,
        printer: &str,
        command: Command,
        timeout: Duration,
    ) -> Result<CommandOutcome, CommandError> {
        self.request_checked(printer, command, timeout, None, None, None)
            .await
    }

    /// Send a command only while the specified job remains current.
    pub async fn request_for_job(
        &self,
        printer: &str,
        job_id: u64,
        command: Command,
    ) -> Result<CommandOutcome, CommandError> {
        self.request_checked(
            printer,
            command,
            self.limits.command_timeout,
            Some(job_id),
            None,
            None,
        )
        .await
    }

    /// Send a command only while the specified transfer remains current.
    pub async fn request_for_transfer(
        &self,
        printer: &str,
        transfer_id: u64,
        command: Command,
    ) -> Result<CommandOutcome, CommandError> {
        self.request_checked(
            printer,
            command,
            self.limits.command_timeout,
            None,
            Some(transfer_id),
            None,
        )
        .await
    }

    pub(crate) async fn request_for_session(
        &self,
        printer: &str,
        session_id: u64,
        command: Command,
    ) -> Result<CommandOutcome, CommandError> {
        self.request_checked(
            printer,
            command,
            self.limits.command_timeout,
            None,
            None,
            Some(session_id),
        )
        .await
    }

    async fn request_checked(
        &self,
        printer: &str,
        command: Command,
        timeout: Duration,
        job_id: Option<u64>,
        transfer_id: Option<u64>,
        expected_session: Option<u64>,
    ) -> Result<CommandOutcome, CommandError> {
        let (session_id, command_lock, command_slots) = {
            let inner = lock(&self.inner);
            let session = inner
                .sessions
                .get(printer)
                .ok_or(CommandError::NotConnected)?;
            if expected_session.is_some_and(|id| id != session.id) {
                return Err(CommandError::Replaced);
            }
            (
                session.id,
                session.command_lock.clone(),
                session.command_slots.clone(),
            )
        };
        if expected_session.is_some_and(|expected| expected != session_id) {
            return Err(CommandError::Replaced);
        }
        let _slot = command_slots
            .try_acquire_owned()
            .map_err(|_| CommandError::QueueFull)?;
        let _guard = tokio::time::timeout(timeout, command_lock.lock())
            .await
            .map_err(|_| CommandError::Timeout)?;
        let expected = command.reply_kind();
        let starts_download = matches!(command, Command::StartInlineDownload { .. });
        let (tx, rx) = oneshot::channel();
        let id = {
            let mut inner = lock(&self.inner);
            if inner.sessions.get(printer).map(|session| session.id) != Some(session_id) {
                return Err(CommandError::Replaced);
            }
            if job_id.is_some_and(|id| {
                inner
                    .snapshots
                    .get(printer)
                    .and_then(|snapshot| snapshot.job.as_ref())
                    .map(|job| u64::from(job.job_id))
                    != Some(id)
            }) || transfer_id.is_some_and(|id| {
                inner
                    .snapshots
                    .get(printer)
                    .and_then(|snapshot| snapshot.transfer.as_ref())
                    .map(|transfer| u64::from(transfer.transfer_id))
                    != Some(id)
            }) {
                return Err(CommandError::TargetChanged);
            }
            if let Command::DialogAction { dialog_id, button } = &command
                && !inner.snapshots.get(printer).is_some_and(|snapshot| {
                    snapshot.dialog_id == Some(*dialog_id)
                        && snapshot
                            .dialog_buttons
                            .as_ref()
                            .is_some_and(|buttons| buttons.contains(button))
                })
            {
                return Err(CommandError::DialogUnavailable);
            }
            let session = inner
                .sessions
                .get_mut(printer)
                .ok_or(CommandError::NotConnected)?;
            if session.id != session_id {
                return Err(CommandError::Replaced);
            }
            let id = allocate_id(session);
            enqueue(session, &ServerMessage::Command { id, command })?;
            session.in_flight = true;
            session.pending.insert(
                id,
                PendingCommand {
                    expected,
                    starts_download,
                    reply: tx,
                },
            );
            id
        };
        let mut in_flight = InFlightGuard {
            hub: self,
            printer,
            session_id,
            command_id: id,
            armed: true,
        };
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(outcome)) => {
                in_flight.armed = false;
                Ok(outcome)
            }
            Ok(Err(_)) => {
                in_flight.armed = false;
                Err(CommandError::Replaced)
            }
            Err(_) => Err(CommandError::Timeout),
        }
    }

    /// Queue a command without waiting, only while `session_id` is current.
    pub(crate) fn send_command_to_session(
        &self,
        printer: &str,
        session_id: u64,
        command: Command,
    ) -> Result<u32, CommandError> {
        let mut inner = lock(&self.inner);
        let session = inner
            .sessions
            .get_mut(printer)
            .ok_or(CommandError::NotConnected)?;
        if session.id != session_id || session.in_flight || !session.pending.is_empty() {
            return Err(CommandError::QueueFull);
        }
        let id = allocate_id(session);
        enqueue(session, &ServerMessage::Command { id, command })?;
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

    /// Hands `local` to the printer as `/usb/...`, then waits for it to accept
    /// the download. The printer then pulls segments on its own.
    pub async fn download_file(
        &self,
        printer: &str,
        printer_path: &str,
        local: PathBuf,
        hash: String,
        team_id: u64,
        timeout: Duration,
    ) -> Result<(), DownloadError> {
        self.start_download(printer, printer_path, local, hash, team_id, timeout)
            .await
            .map(drop)
    }

    /// Start a download and observe whether the printer completes it.
    pub async fn start_download(
        &self,
        printer: &str,
        printer_path: &str,
        local: PathBuf,
        hash: String,
        team_id: u64,
        timeout: Duration,
    ) -> Result<oneshot::Receiver<bool>, DownloadError> {
        if !valid_printer_path(printer_path) {
            return Err(DownloadError::ForbiddenPath);
        }
        if hash.is_empty() || hash.len() > 28 {
            return Err(DownloadError::BadHash);
        }
        let size = std::fs::metadata(&local).map_err(DownloadError::Io)?.len();
        let (completion, receiver) = oneshot::channel();
        let session_id = {
            let mut inner = lock(&self.inner);
            if inner.downloads.contains_key(printer) {
                return Err(DownloadError::Busy);
            }
            if !inner.sessions.contains_key(printer) {
                return Err(DownloadError::NotConnected);
            }
            let session_id = inner.sessions[printer].id;
            inner.downloads.insert(
                printer.to_owned(),
                Download {
                    printer_path: printer_path.to_owned(),
                    local,
                    size,
                    hash: hash.clone(),
                    team_id,
                    file_id: None,
                    transfer_id: None,
                    completion: Some(completion),
                },
            );
            session_id
        };
        let command = Command::StartInlineDownload {
            path: printer_path.to_owned(),
            orig_size: size,
            team_id,
            hash,
        };
        let reply = self
            .request_checked(printer, command, timeout, None, None, Some(session_id))
            .await;
        match reply {
            Ok(CommandOutcome::Data(event)) => {
                if let Some(transfer_id) = event.transfer_id {
                    let mut inner = lock(&self.inner);
                    if let Some(download) = inner.downloads.get_mut(printer) {
                        download.transfer_id = Some(transfer_id);
                    }
                }
                Ok(receiver)
            }
            Ok(other) => {
                self.end_download(printer);
                Err(DownloadError::Refused(describe(&other)))
            }
            Err(err) => {
                self.end_download(printer);
                Err(err.into())
            }
        }
    }

    /// Bind a token minted for an offline-provisioned printer, returning it
    /// once for the operator to write into the printer's INI file.
    pub async fn provision(&self, printer: &str, fingerprint: &str) -> Result<String, BindError> {
        let token = register::mint_token();
        self.store
            .bind(printer, fingerprint, hash_token(&token))
            .await?;
        self.disconnect(printer);
        Ok(token)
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
                in_flight: false,
                pending: HashMap::new(),
                command_lock: Arc::new(tokio::sync::Mutex::new(())),
                command_slots: Arc::new(tokio::sync::Semaphore::new(self.limits.outbound_queue)),
            },
        );
        if let Some(old) = old {
            old.cancel.cancel();
            inner.downloads.remove(printer);
        }
        // A new connection must provide fresh INFO and telemetry before
        // callers may treat retained state as current.
        inner
            .snapshots
            .insert(printer.to_owned(), Snapshot::default());
        SessionParts {
            id,
            cancel,
            outbound: rx,
        }
    }

    /// Removes the session unless a newer one replaced it. A download the old
    /// connection was serving is lost with it.
    pub(crate) fn end_session(&self, printer: &str, id: u64) {
        let mut inner = lock(&self.inner);
        if inner.sessions.get(printer).is_some_and(|s| s.id == id) {
            inner.sessions.remove(printer);
            inner.downloads.remove(printer);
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

    /// Completes the command an event answers, if any. `ACCEPTED` is not
    /// terminal; any other event carrying the id ends the wait.
    pub(crate) fn complete_command(&self, printer: &str, id: u64, event: &Event) {
        let Some(command_id) = event.command_id else {
            return;
        };
        let mut inner = lock(&self.inner);
        let Some(session) = inner.sessions.get_mut(printer) else {
            return;
        };
        if session.id != id {
            return;
        }
        let terminal = match event.event {
            EventKind::Accepted => false,
            EventKind::Finished | EventKind::Failed | EventKind::Rejected => true,
            other => session
                .pending
                .get(&command_id)
                .is_some_and(|pending| pending.expected == Some(other)),
        };
        if !terminal {
            return;
        }
        let Some(pending) = session.pending.remove(&command_id) else {
            return;
        };
        if pending.starts_download
            && let EventKind::TransferInfo = event.event
            && let Some(transfer_id) = event.transfer_id
            && let Some(download) = inner.downloads.get_mut(printer)
        {
            download.transfer_id = Some(transfer_id);
        }
        let outcome = match event.event {
            EventKind::Finished => CommandOutcome::Finished,
            EventKind::Failed => CommandOutcome::Failed(event.clone()),
            EventKind::Rejected => CommandOutcome::Rejected(event.clone()),
            _ => CommandOutcome::Data(event.clone()),
        };
        let _ = pending.reply.send(outcome);
    }

    /// Resolves a segment request against the active download. A first request
    /// must carry the hash and team id the download was started with; later
    /// ones identify it by the printer's own `file_id`.
    pub(crate) fn download_segment(
        &self,
        printer: &str,
        request: &wire::SegmentRequest,
    ) -> Option<DownloadMatch> {
        let mut inner = lock(&self.inner);
        let download = inner.downloads.get_mut(printer)?;
        match (&request.hash, &request.team_id) {
            (Some(hash), Some(team_id)) => {
                if hash != &download.hash || *team_id != download.team_id {
                    return None;
                }
                download.file_id = Some(request.file_id);
            }
            _ => {
                if download.file_id != Some(request.file_id) {
                    return None;
                }
            }
        }
        Some(DownloadMatch {
            local: download.local.clone(),
            size: download.size,
        })
    }

    /// Ends the active download of `printer`, if any.
    pub(crate) fn end_download(&self, printer: &str) {
        lock(&self.inner).downloads.remove(printer);
    }

    pub(crate) fn cancel_download_if_matches(&self, printer: &str, hash: &str) {
        let mut inner = lock(&self.inner);
        if inner
            .downloads
            .get(printer)
            .is_some_and(|download| download.hash == hash)
        {
            inner.downloads.remove(printer);
        }
    }

    pub(crate) fn finish_download(
        &self,
        printer: &str,
        id: u64,
        transfer_id: Option<u32>,
        success: bool,
    ) {
        let mut inner = lock(&self.inner);
        if !inner
            .sessions
            .get(printer)
            .is_some_and(|session| session.id == id)
        {
            return;
        }
        if inner.downloads.get(printer).is_none_or(|download| {
            download
                .transfer_id
                .is_none_or(|expected| transfer_id != Some(expected))
        }) {
            return;
        }
        if let Some(mut download) = inner.downloads.remove(printer)
            && let Some(completion) = download.completion.take()
        {
            let _ = completion.send(success);
        }
    }

    /// The path the active download writes to, for tests and logging.
    pub fn download_path(&self, printer: &str) -> Option<String> {
        lock(&self.inner)
            .downloads
            .get(printer)
            .map(|download| download.printer_path.clone())
    }
}

fn describe(outcome: &CommandOutcome) -> String {
    match outcome {
        CommandOutcome::Data(event) => format!("{:?}", event.event),
        CommandOutcome::Finished => "FINISHED".to_owned(),
        CommandOutcome::Failed(_) => "FAILED".to_owned(),
        CommandOutcome::Rejected(event) => {
            let reason = event.reason.clone().unwrap_or_default();
            match event.machine_reason {
                Some(reason_kind) => format!("REJECTED ({reason}, {reason_kind:?})"),
                None => format!("REJECTED ({reason})"),
            }
        }
    }
}

/// Command ids are chosen by the server; 0 means "unknown" to the printer.
fn allocate_id(session: &mut SessionHandle) -> u32 {
    let id = session.next_command_id;
    session.next_command_id = id.checked_add(1).unwrap_or(1);
    id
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

fn valid_printer_path(path: &str) -> bool {
    path.starts_with("/usb/") && !path.split('/').any(|part| part == "..")
}

struct ClaimRollback<'a> {
    hub: &'a ConnectHub,
    code: &'a str,
    armed: bool,
}

impl Drop for ClaimRollback<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.hub.registrations.revert(self.code);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The listener routes: registration and the printer WebSocket. They carry
/// printer credentials, never a user identity.
pub fn router(hub: Arc<ConnectHub>) -> Router {
    register::router(hub.clone()).merge(ws::router(hub))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINGERPRINT: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQR";

    #[tokio::test]
    async fn provision_binds_the_token_to_the_fingerprint() {
        let store = Arc::new(MemoryConnectStore::default());
        let hub = ConnectHub::new(store.clone(), ConnectLimits::default());
        let token = hub.provision("mk4", FINGERPRINT).await.unwrap();
        assert_eq!(token.len(), MAX_TOKEN_LEN);
        let credential = store.credential(&FINGERPRINT[..16]).await.unwrap();
        assert_eq!(credential.printer, "mk4");
        assert_eq!(credential.token_hash, hash_token(&token));
        assert_eq!(credential.fingerprint, FINGERPRINT);
    }
}
