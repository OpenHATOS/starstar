//! Pairing: `POST /p/register` issues a code, the operator claims it, and the
//! printer collects its token with `GET /p/register`.
//!
//! Registration state lives in memory. A claim that is not collected within
//! [`REGISTRATION_TTL`] is discarded; the printer shows the code again if the
//! user repeats it. The token itself is bound to the printer record through
//! [`super::ConnectStore`], so it outlives a restart.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;

use super::ConnectHub;
use super::wire::RegisterRequest;

/// How long an uncollected registration code stays valid.
pub const REGISTRATION_TTL: Duration = Duration::from_secs(15 * 60);
/// Length of a pairing code. The firmware screen shows it as is.
pub const CODE_LEN: usize = 8;
/// Length of a token. The firmware stores at most 20 characters.
pub const TOKEN_LEN: usize = 20;

/// No `0`/`O`/`1`/`I`: the code is read off a printer screen and typed by hand.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const TOKEN_ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const MAX_PENDING: usize = 1024;
const CLAIM_COLLECT_TTL: Duration = Duration::from_secs(5 * 60);
const WINDOW: Duration = Duration::from_secs(60);
const MAX_IP_ATTEMPTS: u32 = 30;
const MAX_FINGERPRINT_ATTEMPTS: u32 = 4;

/// The answer to a poll of `GET /p/register`.
#[derive(Clone, PartialEq)]
pub enum Poll {
    /// Not claimed yet; keep polling.
    Pending,
    /// Claimed. The token is handed over exactly once.
    Issued { fingerprint: String, token: String },
}

impl std::fmt::Debug for Poll {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pending => f.write_str("Pending"),
            Self::Issued { fingerprint, .. } => f
                .debug_struct("Issued")
                .field("fingerprint", fingerprint)
                .field("token", &"<redacted>")
                .finish(),
        }
    }
}

/// What a claim learned about the printer.
#[derive(Clone, PartialEq)]
pub struct ClaimInfo {
    /// Delivered to the printer on its next poll; never returned to users.
    pub(crate) token: String,
    pub fingerprint: String,
    pub sn: String,
    pub printer_type: String,
    pub firmware: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ClaimError {
    #[error("no registration with that code")]
    NotFound,
    #[error("the code was already claimed")]
    AlreadyClaimed,
    #[error("{0}")]
    Bind(super::BindError),
}

struct Registration {
    request: RegisterRequest,
    claimed_by: Option<String>,
    token: Option<String>,
    created: Instant,
    /// When the claim reserved the code; used for the collection window.
    claimed_at: Option<Instant>,
}

#[derive(Default)]
struct Inner {
    by_code: HashMap<String, Registration>,
    ip_attempts: HashMap<String, (Instant, u32)>,
    fingerprint_attempts: HashMap<String, (Instant, u32)>,
}

/// Pending pairing codes, keyed by the code shown on the printer.
pub struct Registrations {
    ttl: Duration,
    inner: Mutex<Inner>,
}

impl Default for Registrations {
    fn default() -> Self {
        Self::new(REGISTRATION_TTL)
    }
}

impl Registrations {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Stores the request under a fresh code.
    pub fn insert(&self, request: RegisterRequest) -> String {
        let mut inner = self.lock();
        self.prune(&mut inner);
        Self::insert_locked(&mut inner, request)
    }

    fn insert_checked(&self, request: RegisterRequest, ip: String) -> Option<String> {
        let mut inner = self.lock();
        self.prune(&mut inner);
        let now = Instant::now();
        inner
            .ip_attempts
            .retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
        inner
            .fingerprint_attempts
            .retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
        if inner.by_code.len() >= MAX_PENDING
            || inner.ip_attempts.len() >= MAX_PENDING && !inner.ip_attempts.contains_key(&ip)
            || inner.fingerprint_attempts.len() >= MAX_PENDING
                && !inner
                    .fingerprint_attempts
                    .contains_key(&request.fingerprint)
            || inner
                .ip_attempts
                .get(&ip)
                .is_some_and(|(_, count)| *count >= MAX_IP_ATTEMPTS)
            || inner
                .fingerprint_attempts
                .get(&request.fingerprint)
                .is_some_and(|(_, count)| *count >= MAX_FINGERPRINT_ATTEMPTS)
        {
            return None;
        }
        inner.ip_attempts.entry(ip).or_insert((now, 0)).1 += 1;
        inner
            .fingerprint_attempts
            .entry(request.fingerprint.clone())
            .or_insert((now, 0))
            .1 += 1;
        Some(Self::insert_locked(&mut inner, request))
    }

    fn insert_locked(inner: &mut Inner, request: RegisterRequest) -> String {
        loop {
            let code = random_string(CODE_LEN, CODE_ALPHABET);
            if !inner.by_code.contains_key(&code) {
                inner.by_code.insert(
                    code.clone(),
                    Registration {
                        request,
                        claimed_by: None,
                        token: None,
                        created: Instant::now(),
                        claimed_at: None,
                    },
                );
                return code;
            }
        }
    }

    /// Pending, issued, or `None` when the code is unknown or expired.
    pub fn poll(&self, code: &str) -> Option<Poll> {
        self.poll_checked(code, None).ok().flatten()
    }

    fn poll_checked(&self, code: &str, fingerprint: Option<&str>) -> Result<Option<Poll>, ()> {
        let mut inner = self.lock();
        self.prune(&mut inner);
        let Some(registration) = inner.by_code.get(code) else {
            return Ok(None);
        };
        if fingerprint.is_some_and(|prefix| !registration.request.fingerprint.starts_with(prefix)) {
            return Err(());
        }
        let Some(token) = registration.token.clone() else {
            return Ok(Some(Poll::Pending));
        };
        let fingerprint = registration.request.fingerprint.clone();
        inner.by_code.remove(code);
        Ok(Some(Poll::Issued { fingerprint, token }))
    }

    /// Reserves the code and mints a token, which is not available to pollers
    /// until the credential store has accepted it.
    pub fn claim(&self, code: &str, printer: &str) -> Result<ClaimInfo, ClaimError> {
        let mut inner = self.lock();
        self.prune(&mut inner);
        let registration = inner.by_code.get_mut(code).ok_or(ClaimError::NotFound)?;
        if registration.claimed_by.is_some() {
            return Err(ClaimError::AlreadyClaimed);
        }
        let token = random_string(TOKEN_LEN, TOKEN_ALPHABET);
        registration.claimed_by = Some(printer.to_owned());
        registration.claimed_at = Some(Instant::now());
        Ok(ClaimInfo {
            token,
            fingerprint: registration.request.fingerprint.clone(),
            sn: registration.request.sn.clone(),
            printer_type: registration.request.printer_type.clone(),
            firmware: registration.request.firmware.clone(),
        })
    }

    /// Makes a successfully bound token available to the printer.
    pub fn finish(&self, code: &str, token: String) {
        let mut inner = self.lock();
        if let Some(registration) = inner.by_code.get_mut(code) {
            registration.token = Some(token);
        }
    }

    /// Undoes [`Self::claim`] when the token could not be bound.
    pub fn revert(&self, code: &str) {
        let mut inner = self.lock();
        if let Some(registration) = inner.by_code.get_mut(code) {
            registration.claimed_by = None;
            registration.token = None;
            registration.claimed_at = None;
        }
    }

    fn prune(&self, inner: &mut Inner) {
        let ttl = self.ttl;
        inner.by_code.retain(|_, r| match r.claimed_at {
            // A claimed code stays collectible for a bounded window, even
            // when the claim landed just before the pairing deadline.
            Some(claimed) => claimed.elapsed() < CLAIM_COLLECT_TTL,
            None => r.created.elapsed() < ttl,
        });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Routes of the registration flow. Like `/p/ws`, they carry no user identity.
pub(super) fn router(hub: Arc<ConnectHub>) -> Router {
    Router::new()
        .route(
            "/p/register",
            post(start)
                .get(poll)
                .head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .layer(axum::extract::DefaultBodyLimit::max(8 * 1024))
        .with_state(hub)
}

/// `POST /p/register`: issue a code. The response body is ignored by the
/// printer; a missing `Code` header counts as a server error there.
async fn start(
    State(hub): State<Arc<ConnectHub>>,
    parts: Parts,
    Json(request): Json<RegisterRequest>,
) -> Response {
    if let Err(reason) = validate(&request) {
        return (StatusCode::BAD_REQUEST, reason).into_response();
    }
    // Stock firmware sends no Fingerprint header here. A supplied one must be
    // well formed and agree with the body.
    let headers = &parts.headers;
    let prefix = match optional_prefix(headers) {
        Ok(prefix) => prefix,
        Err(()) => return StatusCode::FORBIDDEN.into_response(),
    };
    if prefix.is_some_and(|prefix| !request.fingerprint.starts_with(prefix)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let client = crate::auth::client_ip::client_ip(&parts, &hub.trusted_proxies());
    let Some(code) = hub.registrations.insert_checked(request, client) else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let mut response = StatusCode::OK.into_response();
    match HeaderValue::from_str(&code) {
        Ok(value) => {
            response.headers_mut().insert("code", value);
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `GET /p/register`: `200` with `Token` once claimed, `202` until then.
async fn poll(State(hub): State<Arc<ConnectHub>>, headers: HeaderMap) -> Response {
    let Some(code) = header(&headers, "code") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    // The printer polls with only the code; a Fingerprint header is optional
    // and, when present, must be well formed and match the registered printer.
    let prefix = match optional_prefix(&headers) {
        Ok(prefix) => prefix,
        Err(()) => return StatusCode::FORBIDDEN.into_response(),
    };
    match hub.registrations.poll_checked(code, prefix) {
        Ok(Some(Poll::Issued { token, .. })) => {
            let mut response = StatusCode::OK.into_response();
            match HeaderValue::from_str(&token) {
                Ok(value) => {
                    response.headers_mut().insert("token", value);
                    response
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        // An unknown or expired code also keeps polling: the printer retries
        // every five seconds and shows an error only on other statuses.
        Ok(Some(Poll::Pending) | None) => StatusCode::ACCEPTED.into_response(),
        Err(()) => StatusCode::FORBIDDEN.into_response(),
    }
}

/// Absent or empty means "not supplied"; anything else must be a full 16
/// character alphanumeric prefix.
fn optional_prefix(headers: &HeaderMap) -> Result<Option<&str>, ()> {
    match header(headers, "fingerprint") {
        None => Ok(None),
        Some(prefix)
            if prefix.len() == super::FINGERPRINT_HEADER_LEN
                && prefix.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            Ok(Some(prefix))
        }
        Some(_) => Err(()),
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().filter(|v| !v.is_empty())
}

/// The firmware sends a 50-character fingerprint, a serial number and a
/// `type.version.subversion` printer type. Anything else is not a printer.
fn validate(request: &RegisterRequest) -> Result<(), String> {
    if request.fingerprint.len() != 50
        || !request
            .fingerprint
            .bytes()
            .all(|b| b.is_ascii_alphanumeric())
    {
        return Err("fingerprint must be 50 alphanumeric characters".to_owned());
    }
    if request.sn.is_empty() || request.sn.len() > 64 {
        return Err("invalid serial number".to_owned());
    }
    if request.printer_type.len() > 32 {
        return Err("printer_type is too long".to_owned());
    }
    if !valid_printer_type(&request.printer_type) {
        return Err("printer_type must be `major.minor.patch`".to_owned());
    }
    if request.firmware.is_empty() || request.firmware.len() > 64 {
        return Err("invalid firmware version".to_owned());
    }
    Ok(())
}

fn valid_printer_type(value: &str) -> bool {
    let mut parts = value.split('.');
    let all_numeric = (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    });
    all_numeric && parts.next().is_none()
}

/// A token or code from the operating system's randomness. Rejection sampling
/// keeps the symbols uniform over the alphabet.
/// A fresh connect token for the offline provisioning path.
pub(crate) fn mint_token() -> String {
    random_string(TOKEN_LEN, TOKEN_ALPHABET)
}

fn random_string(len: usize, alphabet: &[u8]) -> String {
    let mut out = String::with_capacity(len);
    let limit = (256 / alphabet.len()) * alphabet.len();
    while out.len() < len {
        let mut buf = [0u8; 32];
        getrandom::fill(&mut buf).expect("operating system randomness");
        for byte in buf {
            let byte = byte as usize;
            if byte < limit {
                out.push(alphabet[byte % alphabet.len()] as char);
                if out.len() == len {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> RegisterRequest {
        RegisterRequest {
            sn: "CZPX1234X004XK56789".to_owned(),
            fingerprint: "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQR".to_owned(),
            printer_type: "1.4.0".to_owned(),
            firmware: "8.0.3+17111".to_owned(),
        }
    }

    #[test]
    fn codes_and_tokens_have_the_expected_shape() {
        let registrations = Registrations::default();
        let code = registrations.insert(request());
        assert_eq!(code.len(), CODE_LEN);
        assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)));
        let claim = registrations.claim(&code, "mk4").unwrap();
        assert_eq!(claim.token.len(), TOKEN_LEN);
        assert!(claim.token.bytes().all(|b| TOKEN_ALPHABET.contains(&b)));
    }

    #[test]
    fn poll_waits_for_the_claim_and_delivers_once() {
        let registrations = Registrations::default();
        let code = registrations.insert(request());
        assert_eq!(registrations.poll(&code), Some(Poll::Pending));
        let claim = registrations.claim(&code, "mk4").unwrap();
        assert_eq!(registrations.poll(&code), Some(Poll::Pending));
        registrations.finish(&code, claim.token);
        match registrations.poll(&code) {
            Some(Poll::Issued { token, fingerprint }) => {
                assert_eq!(token.len(), TOKEN_LEN);
                assert_eq!(fingerprint, request().fingerprint);
            }
            other => panic!("expected an issued token, got {other:?}"),
        }
        assert_eq!(
            registrations.poll(&code),
            None,
            "the token is delivered once"
        );
    }

    #[test]
    fn a_claim_is_exclusive() {
        let registrations = Registrations::default();
        let code = registrations.insert(request());
        registrations.claim(&code, "mk4").unwrap();
        assert!(matches!(
            registrations.claim(&code, "other"),
            Err(ClaimError::AlreadyClaimed)
        ));
    }

    #[test]
    fn revert_makes_the_code_claimable_again() {
        let registrations = Registrations::default();
        let code = registrations.insert(request());
        registrations.claim(&code, "mk4").unwrap();
        registrations.revert(&code);
        assert_eq!(registrations.poll(&code), Some(Poll::Pending));
        assert!(registrations.claim(&code, "mk4").is_ok());
    }

    #[test]
    fn expired_codes_disappear() {
        let registrations = Registrations::new(Duration::from_millis(1));
        let code = registrations.insert(request());
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(registrations.poll(&code), None);
        assert!(matches!(
            registrations.claim(&code, "mk4"),
            Err(ClaimError::NotFound)
        ));
    }

    #[test]
    fn registration_request_validation() {
        assert!(validate(&request()).is_ok());
        let mut bad = request();
        bad.fingerprint.push('X');
        assert!(validate(&bad).is_err());
        let mut bad = request();
        bad.printer_type = "1.4".to_owned();
        assert!(validate(&bad).is_err());
        let mut bad = request();
        bad.sn.clear();
        assert!(validate(&bad).is_err());
        assert!(valid_printer_type("1.4.0"));
        assert!(!valid_printer_type("1.4.0.1"));
        assert!(!valid_printer_type("1.x.0"));
    }
}
