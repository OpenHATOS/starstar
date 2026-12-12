//! The `/p/ws` upgrade handler.

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use subtle::ConstantTimeEq;

use super::{
    ConnectHub, Credential, FINGERPRINT_HEADER_LEN, MAX_TOKEN_LEN, SUBPROTOCOL, hash_token, session,
};

/// Routes of the printer listener. They carry their own authentication
/// (fingerprint and token) and no user identity.
pub fn router(hub: Arc<ConnectHub>) -> Router {
    Router::new().route("/p/ws", get(upgrade)).with_state(hub)
}

async fn upgrade(
    State(hub): State<Arc<ConnectHub>>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    // Authenticate before looking at the upgrade itself, so an
    // unauthenticated caller learns nothing else about the endpoint.
    let (credential, fingerprint, token) = match authenticate(&hub, &headers).await {
        Ok(parts) => parts,
        Err(status) => return status.into_response(),
    };
    let ws = match ws {
        Ok(ws) => ws,
        Err(rejection) => return rejection.into_response(),
    };
    if !offers_subprotocol(&headers) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let limits = hub.limits();
    // No extensions are negotiated: the firmware rejects RSV bits.
    ws.protocols([SUBPROTOCOL])
        .max_message_size(limits.max_message_bytes)
        .max_frame_size(limits.max_frame_bytes)
        .on_upgrade(move |socket| session::run(hub, credential, fingerprint, token, socket))
}

/// 403 for a missing or unknown fingerprint, 401 for a missing or wrong token.
/// The response body is always empty.
async fn authenticate(
    hub: &ConnectHub,
    headers: &HeaderMap,
) -> Result<(Credential, String, String), StatusCode> {
    let fingerprint = header_str(headers, "fingerprint")
        .filter(|f| {
            f.len() == FINGERPRINT_HEADER_LEN && f.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .ok_or(StatusCode::FORBIDDEN)?;
    let credential = hub
        .credential(fingerprint)
        .await
        .ok_or(StatusCode::FORBIDDEN)?;
    let token = header_str(headers, "token")
        .filter(|t| !t.is_empty() && t.len() <= MAX_TOKEN_LEN)
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if hash_token(token).ct_eq(&credential.token_hash).into() {
        Ok((credential, fingerprint.to_owned(), token.to_owned()))
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn offers_subprotocol(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|p| p.trim() == SUBPROTOCOL)
}
