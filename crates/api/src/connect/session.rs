//! The task that serves one connected printer.

use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::time::{Instant, interval_at, sleep};

use super::frame::PrinterMessage;
use super::serve;
use super::wire::EventKind;
use super::{ConnectHub, Credential, SessionParts};

pub(super) async fn run(
    hub: Arc<ConnectHub>,
    credential: Credential,
    fingerprint: String,
    token: String,
    socket: WebSocket,
) {
    // Recheck at session start: the handshake's credential may have been
    // replaced or revoked while the upgrade was pending.
    if !hub.credential(&fingerprint).await.is_some_and(|current| {
        super::hash_token(&token).ct_eq(&current.token_hash).into()
            && current.printer == credential.printer
    }) {
        let (mut tx, _rx) = socket.split();
        let _ = tx.send(Message::Close(None)).await;
        return;
    }
    let printer = credential.printer;
    let SessionParts {
        id,
        cancel,
        mut outbound,
    } = hub.begin_session(&printer);
    // A rotation can land between the check above and registration; take the
    // registered session down when the stored credential is no longer ours.
    if !hub.credential(&fingerprint).await.is_some_and(|current| {
        super::hash_token(&token).ct_eq(&current.token_hash).into() && current.printer == printer
    }) {
        hub.end_session(&printer, id);
        let (mut tx, _rx) = socket.split();
        let _ = tx.send(Message::Close(None)).await;
        return;
    }
    let limits = hub.limits().clone();
    let (mut tx, mut rx) = socket.split();
    let mut ping = interval_at(Instant::now() + limits.ping_interval, limits.ping_interval);
    let idle = sleep(limits.idle_timeout);
    let info_wait = sleep(limits.info_wait);
    let mut info_checked = false;
    let mut job_info_requested: Option<(u32, Instant)> = None;
    tokio::pin!(idle, info_wait);

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                let _ = tx.send(Message::Close(None)).await;
                break;
            }
            () = &mut idle => break,
            () = &mut info_wait, if !info_checked => {
                info_checked = true;
                if !hub.snapshot(&printer).is_some_and(|snapshot| snapshot.info.is_some()) {
                    let hub = hub.clone();
                    let printer = printer.clone();
                    tokio::spawn(async move {
                        let _ = hub.request_for_session(&printer, id, super::wire::Command::SendInfo).await;
                    });
                }
            }
            _ = ping.tick() => {
                if tx.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            queued = outbound.recv() => match queued {
                Some(message) => {
                    if tx.send(message).await.is_err() {
                        break;
                    }
                }
                None => break,
            },
            incoming = rx.next() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(message)) => {
                    idle.as_mut().reset(Instant::now() + limits.idle_timeout);
                    if !handle(
                        &hub,
                        &printer,
                        &credential.fingerprint,
                        id,
                        message,
                        &mut tx,
                        &mut job_info_requested,
                    )
                    .await
                    {
                        break;
                    }
                }
            },
        }
    }
    hub.end_session(&printer, id);
}

async fn handle(
    hub: &Arc<ConnectHub>,
    printer: &str,
    fingerprint: &str,
    id: u64,
    message: Message,
    tx: &mut SplitSink<WebSocket, Message>,
    job_info_requested: &mut Option<(u32, Instant)>,
) -> bool {
    let Message::Text(text) = message else {
        // Pings and pongs only count as activity; the printer sends no binary.
        hub.update_snapshot(printer, id, |_| {});
        return true;
    };
    match PrinterMessage::decode(text.as_str()) {
        Ok(PrinterMessage::Telemetry(telemetry)) => {
            let job_id = telemetry.job_id;
            hub.update_snapshot(printer, id, |snapshot| snapshot.apply_telemetry(telemetry));
            let missing = hub
                .snapshot(printer)
                .is_some_and(|snapshot| snapshot.job.is_some() && snapshot.job_info.is_none());
            if missing && let Some(job_id) = job_id {
                let retry = job_info_requested.is_none_or(|(requested, at)| {
                    requested != job_id || at.elapsed() >= Duration::from_secs(10)
                });
                if retry {
                    *job_info_requested = Some((job_id, Instant::now()));
                    // Best effort, never blocks state handling: the reply
                    // arrives as an ordinary JOB_INFO event.
                    let _ = hub.send_command_to_session(
                        printer,
                        id,
                        super::wire::Command::SendJobInfo { job_id },
                    );
                }
            }
            true
        }
        Ok(PrinterMessage::Event(event)) => {
            let info = match event.info() {
                Some(Ok(info)) if info.fingerprint != fingerprint => return false,
                Some(Ok(info)) => Some(info),
                _ => None,
            };
            hub.update_snapshot(printer, id, |snapshot| {
                if let Some(info) = info {
                    snapshot.apply_info(info);
                }
                snapshot.apply_event(&event);
            });
            hub.complete_command(printer, id, &event);
            if matches!(
                event.event,
                EventKind::TransferFinished
                    | EventKind::TransferStopped
                    | EventKind::TransferAborted
            ) {
                hub.finish_download(
                    printer,
                    id,
                    event.transfer_id,
                    event.event == EventKind::TransferFinished,
                );
            }
            true
        }
        Ok(PrinterMessage::Segment(request)) => {
            serve::serve_segment(hub, printer, tx, &request).await
        }
        // A message that does not parse is dropped; it still counts as activity.
        Err(_) => {
            hub.update_snapshot(printer, id, |_| {});
            true
        }
    }
}
