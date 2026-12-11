//! The task that serves one connected printer.

use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket};
use tokio::time::{Instant, interval_at, sleep};

use super::frame::PrinterMessage;
use super::{ConnectHub, SessionParts};

pub(super) async fn run(hub: Arc<ConnectHub>, printer: String, mut socket: WebSocket) {
    let SessionParts {
        id,
        cancel,
        mut outbound,
    } = hub.begin_session(&printer);
    let limits = hub.limits().clone();
    let mut ping = interval_at(Instant::now() + limits.ping_interval, limits.ping_interval);
    let idle = sleep(limits.idle_timeout);
    tokio::pin!(idle);

    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
            () = &mut idle => break,
            _ = ping.tick() => {
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            queued = outbound.recv() => match queued {
                Some(message) => {
                    if socket.send(message).await.is_err() {
                        break;
                    }
                }
                None => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(message)) => {
                    idle.as_mut().reset(Instant::now() + limits.idle_timeout);
                    handle(&hub, &printer, id, message);
                }
            },
        }
    }
    hub.end_session(&printer, id);
}

fn handle(hub: &ConnectHub, printer: &str, id: u64, message: Message) {
    let Message::Text(text) = message else {
        // Pings and pongs only count as activity; the printer sends no binary.
        hub.update_snapshot(printer, id, |_| {});
        return;
    };
    // A message that does not parse is dropped; it still counts as activity.
    let decoded = PrinterMessage::decode(text.as_str()).ok();
    hub.update_snapshot(printer, id, |snapshot| match decoded {
        Some(PrinterMessage::Telemetry(t)) => snapshot.apply_telemetry(t),
        Some(PrinterMessage::Event(e)) => {
            if let Some(Ok(info)) = e.info() {
                snapshot.apply_info(info);
            }
            snapshot.apply_event(&e);
        }
        // File segments are served by a later step.
        Some(PrinterMessage::Segment(_)) | None => {}
    });
}
