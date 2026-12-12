//! Registering, listing and removing printers.

use std::net::Ipv6Addr;

use starstar_shared::{
    ConnectClaimed, ConnectProvision, PrinterKind, PrinterSummary, RegisterPrinter, Role,
    is_valid_printer_name,
};

use super::{client, find};
use crate::AppState;
use crate::auth::Caller;
use crate::error::ApiError;
use crate::store::StoredPrinter;

pub const LIST_PRINTERS_ROLE: Role = Role::Viewer;
pub const SHOW_PRINTER_ROLE: Role = Role::Viewer;
pub const REGISTER_PRINTER_ROLE: Role = Role::Admin;
pub const REMOVE_PRINTER_ROLE: Role = Role::Admin;
pub const CLAIM_CONNECT_ROLE: Role = Role::Admin;
pub const PROVISION_CONNECT_ROLE: Role = Role::Admin;

pub async fn list_printers(
    state: &AppState,
    caller: &Caller,
) -> Result<Vec<PrinterSummary>, ApiError> {
    caller.require(LIST_PRINTERS_ROLE)?;
    Ok(state
        .store
        .list()
        .await?
        .iter()
        .map(StoredPrinter::summary)
        .collect())
}

pub async fn show_printer(
    state: &AppState,
    caller: &Caller,
    name: &str,
) -> Result<PrinterSummary, ApiError> {
    caller.require(SHOW_PRINTER_ROLE)?;
    Ok(find(state, name).await?.summary())
}

pub async fn register_printer(
    state: &AppState,
    caller: &Caller,
    req: RegisterPrinter,
) -> Result<PrinterSummary, ApiError> {
    caller.require(REGISTER_PRINTER_ROLE)?;
    validate_registration(&req)?;
    if state.store.get(&req.name).await?.is_some() {
        return Err(ApiError::Conflict(format!(
            "printer `{}` already exists",
            req.name
        )));
    }

    let printer = StoredPrinter {
        name: req.name,
        kind: req.kind,
        host: req.host,
        username: req.username,
        password: req.password,
    };

    // Confirm the printer is reachable and the credentials work before saving.
    client(state, &printer)
        .version()
        .await
        .map_err(|err| with_prefix(ApiError::from(err), "could not verify printer: "))?;

    state.store.insert(printer.clone()).await?;
    Ok(printer.summary())
}

/// Claims a pairing code for a printer that pushes to Starstar. Creates the
/// printer record when missing, since such a printer has no address Starstar
/// can reach it on.
pub async fn claim_connect(
    state: &AppState,
    caller: &Caller,
    name: &str,
    code: &str,
) -> Result<ConnectClaimed, ApiError> {
    caller.require(CLAIM_CONNECT_ROLE)?;
    if !is_valid_printer_name(name) {
        return Err(ApiError::BadRequest(format!(
            "invalid printer name `{name}`: use 1-63 lowercase letters, digits or dashes"
        )));
    }
    ensure_connect_record(state, name, PrinterKind::Mk4).await?;
    let claim = state
        .connect
        .claim_registration(code, name)
        .await
        .map_err(|err| match err {
            crate::connect::ClaimError::NotFound => {
                ApiError::NotFound("no registration with that code".to_owned())
            }
            crate::connect::ClaimError::AlreadyClaimed => {
                ApiError::Conflict("the code was already claimed".to_owned())
            }
            crate::connect::ClaimError::Bind(err) => match err.kind {
                crate::connect::BindKind::Conflict => ApiError::Conflict(err.message),
                crate::connect::BindKind::Internal => {
                    ApiError::Internal("internal error".to_owned())
                }
            },
        })?;

    let kind = kind_from_printer_type(&claim.printer_type);
    if kind != PrinterKind::Mk4 {
        state.store.update_kind(name, kind).await?;
    }

    Ok(ConnectClaimed {
        printer: name.to_owned(),
        fingerprint: claim.fingerprint,
        sn: claim.sn,
        firmware: claim.firmware,
    })
}

/// Mints a token for a printer provisioned from an INI file. The operator
/// supplies the full fingerprint, because no registration request carries it.
pub async fn provision_connect(
    state: &AppState,
    caller: &Caller,
    name: &str,
    fingerprint: &str,
) -> Result<ConnectProvision, ApiError> {
    caller.require(PROVISION_CONNECT_ROLE)?;
    if !is_valid_printer_name(name) {
        return Err(ApiError::BadRequest(format!(
            "invalid printer name `{name}`: use 1-63 lowercase letters, digits or dashes"
        )));
    }
    if fingerprint.len() != 50 || !fingerprint.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(ApiError::BadRequest(
            "fingerprint must be the printer's full 50 alphanumeric characters".to_owned(),
        ));
    }
    let url = url::Url::parse(&state.config.public_url)
        .map_err(|_| ApiError::Internal("invalid public URL".to_owned()))?;
    let host = url.host_str().unwrap_or_default();
    if host.chars().count() > 20 {
        return Err(ApiError::BadRequest(
            "the printer stores at most 20 host characters; use a shorter STARSTAR_PUBLIC_URL"
                .to_owned(),
        ));
    }
    let tls = match url.scheme() {
        "https" => 1,
        "http" => 0,
        _ => {
            return Err(ApiError::BadRequest(
                "STARSTAR_PUBLIC_URL must use http or https".to_owned(),
            ));
        }
    };
    let port = url
        .port_or_known_default()
        .ok_or_else(|| ApiError::Internal("invalid public URL".to_owned()))?;
    ensure_connect_record(state, name, PrinterKind::Mk4).await?;
    let token = state
        .connect
        .provision(name, fingerprint)
        .await
        .map_err(|err| match err.kind {
            crate::connect::BindKind::Conflict => ApiError::Conflict(err.message),
            crate::connect::BindKind::Internal => ApiError::Internal("internal error".to_owned()),
        })?;
    Ok(ConnectProvision {
        printer: name.to_owned(),
        fingerprint: fingerprint.to_owned(),
        ini: format!(
            "[service::connect]\nhostname = {host}\nport = {port}\ntls = {tls}\ntoken = {token}\n"
        ),
    })
}

async fn ensure_connect_record(
    state: &AppState,
    name: &str,
    kind: PrinterKind,
) -> Result<(), ApiError> {
    if state.store.get(name).await?.is_some() {
        return Ok(());
    }
    let created = StoredPrinter {
        name: name.to_owned(),
        kind,
        host: String::new(),
        username: String::new(),
        password: String::new(),
    };
    match state.store.insert(created).await {
        Ok(()) | Err(crate::store::StoreError::Duplicate(_)) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// The firmware reports `type.version.subversion`; `1.3.x` builds are MINI.
fn kind_from_printer_type(printer_type: &str) -> PrinterKind {
    if printer_type.starts_with("1.3.") {
        PrinterKind::Mini
    } else {
        PrinterKind::Mk4
    }
}

pub async fn remove_printer(state: &AppState, caller: &Caller, name: &str) -> Result<(), ApiError> {
    caller.require(REMOVE_PRINTER_ROLE)?;
    if state.store.remove(name).await? {
        state.connect.disconnect(name);
        Ok(())
    } else {
        Err(ApiError::NotFound(format!("no printer named `{name}`")))
    }
}

/// Prepends `prefix` to the message of an upstream-derived error, keeping its
/// status mapping (so a timeout stays a 504).
fn with_prefix(err: ApiError, prefix: &str) -> ApiError {
    match err {
        ApiError::Upstream(m) => ApiError::Upstream(format!("{prefix}{m}")),
        ApiError::GatewayTimeout(m) => ApiError::GatewayTimeout(format!("{prefix}{m}")),
        ApiError::Printer(status, m) => ApiError::Printer(status, format!("{prefix}{m}")),
        other => other,
    }
}

fn valid_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

/// `host[:port]` only: no scheme, credentials, path, query or fragment. IPv6
/// literals must be bracketed.
fn valid_host(host: &str) -> bool {
    if host.is_empty()
        || host.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '/' | '@' | '?' | '#' | '\\')
        })
    {
        return false;
    }
    if let Some(rest) = host.strip_prefix('[') {
        let Some((addr, after)) = rest.split_once(']') else {
            return false;
        };
        return addr.parse::<Ipv6Addr>().is_ok()
            && (after.is_empty() || after.strip_prefix(':').is_some_and(valid_port));
    }
    let mut parts = host.split(':');
    let name = parts.next().unwrap_or_default();
    match (parts.next(), parts.next()) {
        (None, _) => !name.is_empty(),
        (Some(port), None) => !name.is_empty() && valid_port(port),
        _ => false,
    }
}

fn validate_registration(req: &RegisterPrinter) -> Result<(), ApiError> {
    if !is_valid_printer_name(&req.name) {
        return Err(ApiError::BadRequest(
            "printer names must be 1-63 lowercase letters, digits or dashes, and cannot start with a dash"
                .to_owned(),
        ));
    }
    if !valid_host(&req.host) {
        return Err(ApiError::BadRequest(
            "host must be a hostname or IP address, optionally with a port".to_owned(),
        ));
    }
    if req.username.is_empty() || req.password.is_empty() {
        return Err(ApiError::BadRequest(
            "username and password are required".to_owned(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::valid_host;

    #[test]
    fn valid_host_accepts_bracketed_ipv6_with_or_without_port() {
        for host in ["[::1]", "[::1]:1", "[fe80::1]", "[fe80::1]:8080"] {
            assert!(valid_host(host), "{host}");
        }
    }

    #[test]
    fn valid_host_rejects_bare_or_malformed_ipv6() {
        for host in ["fe80::1", "::1", "[::1", "[::1]:", "[::1]:99999", "[nope]"] {
            assert!(!valid_host(host), "{host}");
        }
    }
}
