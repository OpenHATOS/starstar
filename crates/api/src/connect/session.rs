//! The task that serves one connected printer.

use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use tokio::time::{Instant, interval_at, sleep};

use super::frame::PrinterMessage;
use super::serve;
use super::wire::EventKind;
use super::{ConnectHub, Credential, SessionParts};

pub(super) async fn run(hub: Arc<ConnectHub>, credential: Credential, socket: WebSocket) {
    let printer = credential.printer;
    let SessionParts {
        id,
        cancel,
        mut outbound,
    } = hub.begin_session(&printer);
    let limits = hub.limits().clone();
    let (mut tx, mut rx) = socket.split();
    let mut ping = interval_at(Instant::now() + limits.ping_interval, limits.ping_interval);
    let idle = sleep(limits.idle_timeout);
    let info_wait = sleep(limits.info_wait);
    let mut info_checked = false;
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
                    if !handle(&hub, &printer, &credential.fingerprint, id, message, &mut tx).await {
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
) -> bool {
    let Message::Text(text) = message else {
        // Pings and pongs only count as activity; the printer sends no binary.
        hub.update_snapshot(printer, id, |_| {});
        return true;
    };
    match PrinterMessage::decode(text.as_str()) {
        Ok(PrinterMessage::Telemetry(telemetry)) => {
            hub.update_snapshot(printer, id, |snapshot| snapshot.apply_telemetry(telemetry));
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
                hub.finish_download(printer, id, event.event == EventKind::TransferFinished);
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
