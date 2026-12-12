//! End-to-end session tests over a simulated printer connection.

use std::time::Duration;

use starstar_api::connect::frame::ServerMessage;
use starstar_api::connect::wire::{Command, DeviceState};
use starstar_api::connect::{ConnectLimits, SendError};

use crate::client::{OP_PING, OP_TEXT, Request, SimPrinter, request};
use crate::server::{FINGERPRINT, PRINTER, TOKEN, start, start_with, wait_for};

const TELEMETRY: &str = include_str!("fixtures/telemetry_reduced_printing.json");
const TELEMETRY_FULL: &str = include_str!("fixtures/telemetry_full_printing.json");
const INFO: &str = include_str!("fixtures/event_info.json");

#[tokio::test]
async fn telemetry_updates_the_snapshot() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text(TELEMETRY).await;
    wait_for("printing telemetry", || {
        s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
            snapshot.state == Some(DeviceState::Printing)
                && snapshot.job.is_some_and(|job| job.job_id == 12)
        })
    })
    .await;
}

#[tokio::test]
async fn missing_initial_info_is_requested() {
    let limits = ConnectLimits {
        info_wait: Duration::from_millis(50),
        ..ConnectLimits::default()
    };
    let s = start_with(limits).await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    let frame = printer.recv_data().await.expect("SEND_INFO command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(command, Command::SendInfo);
    let mut info: serde_json::Value = serde_json::from_str(INFO).unwrap();
    info["command_id"] = id.into();
    printer.send_text(&info.to_string()).await;
    wait_for("printer INFO", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.info.is_some())
    })
    .await;
}

#[tokio::test]
async fn initial_info_avoids_an_extra_request() {
    let limits = ConnectLimits {
        info_wait: Duration::from_millis(50),
        ..ConnectLimits::default()
    };
    let s = start_with(limits).await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text(INFO).await;
    wait_for("printer INFO", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.info.is_some())
    })
    .await;
    assert!(
        tokio::time::timeout(Duration::from_millis(120), printer.recv_data())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn full_telemetry_reaches_tools_and_temperatures() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text(TELEMETRY_FULL).await;
    wait_for("full telemetry", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.temp_bed.is_some() && snapshot.tools.contains_key("0"))
    })
    .await;
}

#[tokio::test]
async fn info_event_fills_device_information() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text(INFO).await;
    wait_for("info event", || {
        s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
            snapshot
                .info
                .as_ref()
                .is_some_and(|info| info.sn == "CZPX1234X004XK56789")
        })
    })
    .await;
}

#[tokio::test]
async fn fragmented_message_is_reassembled() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    // Control frames may appear between fragments.
    printer
        .send_fragmented_with(TELEMETRY_FULL, 64, |index| {
            (index == 1).then(|| (OP_PING, b"keepalive".to_vec()))
        })
        .await;
    wait_for("fragmented telemetry", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|s| s.state == Some(DeviceState::Printing))
    })
    .await;
}

#[tokio::test]
async fn binary_frames_count_as_activity_only() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer
        .send_frame(crate::client::OP_BINARY, true, b"binary")
        .await;
    printer.send_text(TELEMETRY).await;
    wait_for("telemetry after a binary frame", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|s| s.state == Some(DeviceState::Printing))
    })
    .await;
}

#[tokio::test]
async fn mismatched_full_fingerprint_closes_the_session() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    let other = format!("{}{}", &FINGERPRINT[..16], "Z".repeat(34));
    printer.send_text(&INFO.replace(FINGERPRINT, &other)).await;
    printer.expect_closed().await;
    assert!(
        s.hub
            .snapshot(PRINTER)
            .is_none_or(|snapshot| snapshot.info.is_none())
    );
}

#[tokio::test]
async fn malformed_message_is_dropped_without_closing() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text("{not json").await;
    printer.send_text("{\"state\":\"BOGUS\"}").await;
    printer.send_text(TELEMETRY).await;
    wait_for("valid telemetry after junk", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|s| s.state == Some(DeviceState::Printing))
    })
    .await;
}

#[tokio::test]
async fn commands_are_framed_with_the_returned_id() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let id = s.hub.send_command(PRINTER, Command::SendInfo).unwrap();
    assert_ne!(id, 0, "id 0 means unknown to the printer");
    let frame = printer.recv_data().await.expect("a command frame");
    assert_eq!(frame.opcode, OP_TEXT);
    assert_eq!(
        ServerMessage::decode(&frame.payload).expect("valid frame"),
        ServerMessage::Command {
            id,
            command: Command::SendInfo
        }
    );
}

#[tokio::test]
async fn commands_wait_for_the_previous_reply() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let hub = s.hub.clone();
    let first = tokio::spawn(async move { hub.request(PRINTER, Command::PausePrint).await });
    let frame = printer.recv_data().await.expect("first command");
    let ServerMessage::Command { id, .. } = ServerMessage::decode(&frame.payload).unwrap() else {
        panic!("expected command");
    };
    let hub = s.hub.clone();
    let second = tokio::spawn(async move { hub.request(PRINTER, Command::ResumePrint).await });
    assert!(
        tokio::time::timeout(Duration::from_millis(100), printer.recv_data())
            .await
            .is_err()
    );
    printer
        .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
        .await;
    first.await.unwrap().unwrap();
    let frame = printer.recv_data().await.expect("second command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected command");
    };
    assert_eq!(command, Command::ResumePrint);
    printer
        .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
        .await;
    second.await.unwrap().unwrap();
}

#[tokio::test]
async fn queued_dialog_action_is_rechecked_before_sending() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text(r#"{"event":"STATE_CHANGED","dialog_id":3,"state":"ATTENTION","data":{"buttons":["Continue"]}}"#).await;
    wait_for("Continue offered", || {
        s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
            snapshot
                .dialog_buttons
                .as_ref()
                .is_some_and(|buttons| buttons.iter().any(|button| button == "Continue"))
        })
    })
    .await;
    let hub = s.hub.clone();
    let first = tokio::spawn(async move { hub.request(PRINTER, Command::PausePrint).await });
    let frame = printer.recv_data().await.expect("first command");
    let ServerMessage::Command { id, .. } = ServerMessage::decode(&frame.payload).unwrap() else {
        panic!("expected a command");
    };
    let hub = s.hub.clone();
    let action = tokio::spawn(async move {
        hub.request(
            PRINTER,
            Command::DialogAction {
                dialog_id: 3,
                button: "Continue".to_owned(),
            },
        )
        .await
    });
    printer.send_text(r#"{"event":"STATE_CHANGED","dialog_id":3,"state":"ATTENTION","data":{"buttons":["Stop"]}}"#).await;
    wait_for("Continue withdrawn", || {
        s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
            snapshot
                .dialog_buttons
                .as_ref()
                .is_some_and(|buttons| buttons == &["Stop"])
        })
    })
    .await;
    printer
        .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
        .await;
    first.await.unwrap().unwrap();
    assert!(matches!(
        action.await.unwrap(),
        Err(starstar_api::connect::CommandError::DialogUnavailable)
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(100), printer.recv_data())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn queued_job_and_transfer_commands_recheck_their_targets() {
    for transfer in [false, true] {
        let s = start().await;
        let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
        let initial = if transfer {
            r#"{"transfer_id":7,"state":"BUSY"}"#
        } else {
            r#"{"job_id":12,"state":"PRINTING"}"#
        };
        printer.send_text(initial).await;
        wait_for("initial target", || {
            s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
                if transfer {
                    snapshot
                        .transfer
                        .is_some_and(|value| value.transfer_id == 7)
                } else {
                    snapshot.job.is_some_and(|value| value.job_id == 12)
                }
            })
        })
        .await;
        let hub = s.hub.clone();
        let first = tokio::spawn(async move { hub.request(PRINTER, Command::SendInfo).await });
        let (id, command) = loop {
            let frame = printer.recv_data().await.expect("first command");
            let ServerMessage::Command { id, command } =
                ServerMessage::decode(&frame.payload).unwrap()
            else {
                panic!("expected command");
            };
            if let Command::SendJobInfo { .. } = command {
                printer
                    .send_text(&format!(
                        r#"{{"event":"JOB_INFO","command_id":{id},"data":{{"path":"/usb/CUBE~1.BGC"}}}}"#
                    ))
                    .await;
                continue;
            }
            break (id, command);
        };
        assert_eq!(command, Command::SendInfo);
        let hub = s.hub.clone();
        let second = tokio::spawn(async move {
            if transfer {
                hub.request_for_transfer(PRINTER, 7, Command::StopTransfer)
                    .await
            } else {
                hub.request_for_job(PRINTER, 12, Command::StopPrint).await
            }
        });
        let changed = if transfer {
            r#"{"transfer_id":8,"state":"BUSY"}"#
        } else {
            r#"{"job_id":13,"state":"PRINTING"}"#
        };
        printer.send_text(changed).await;
        wait_for("changed target", || {
            s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
                if transfer {
                    snapshot
                        .transfer
                        .is_some_and(|value| value.transfer_id == 8)
                } else {
                    snapshot.job.is_some_and(|value| value.job_id == 13)
                }
            })
        })
        .await;
        printer
            .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
            .await;
        first.await.unwrap().unwrap();
        assert!(matches!(
            second.await.unwrap(),
            Err(starstar_api::connect::CommandError::TargetChanged)
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(100), printer.recv_data())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn cancelled_inflight_command_closes_the_session() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let hub = s.hub.clone();
    let command = tokio::spawn(async move { hub.request(PRINTER, Command::PausePrint).await });
    printer.recv_data().await.expect("command");
    command.abort();
    let _ = command.await;
    printer.expect_closed().await;
}

#[tokio::test]
async fn commands_are_rejected_when_the_printer_is_not_connected() {
    let s = start().await;
    assert!(matches!(
        s.hub.send_command(PRINTER, Command::SendInfo),
        Err(SendError::NotConnected)
    ));
}

#[tokio::test]
async fn revoked_session_is_closed() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    s.hub.disconnect(PRINTER);
    printer.expect_closed().await;
    wait_for("disconnected", || !s.hub.is_connected(PRINTER)).await;
}

#[tokio::test]
async fn reconnect_replaces_the_old_session() {
    let s = start().await;
    let mut old = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let mut new = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    old.expect_closed().await;
    new.send_text(TELEMETRY).await;
    wait_for("new session updates the snapshot", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|s| s.state == Some(DeviceState::Printing))
    })
    .await;
    assert!(s.hub.is_connected(PRINTER));
}

#[tokio::test]
async fn snapshot_survives_disconnect() {
    let s = start().await;
    {
        let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
        printer.send_text(TELEMETRY).await;
        wait_for("telemetry", || s.hub.snapshot(PRINTER).is_some()).await;
    }
    wait_for("disconnected", || !s.hub.is_connected(PRINTER)).await;
    assert_eq!(
        s.hub.snapshot(PRINTER).and_then(|s| s.state),
        Some(DeviceState::Printing)
    );
}

#[tokio::test]
async fn idle_connection_is_closed() {
    let limits = ConnectLimits {
        idle_timeout: Duration::from_millis(150),
        ..ConnectLimits::default()
    };
    let s = start_with(limits).await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.expect_closed().await;
    wait_for("session removed", || !s.hub.is_connected(PRINTER)).await;
}

#[tokio::test]
async fn server_pings_and_accepts_pongs() {
    let limits = ConnectLimits {
        ping_interval: Duration::from_millis(100),
        idle_timeout: Duration::from_secs(5),
        ..ConnectLimits::default()
    };
    let s = start_with(limits).await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    let frame = printer.recv_frame().await.expect("a ping");
    assert!(frame.fin, "control frames are not fragmented");
    assert_eq!(frame.opcode, OP_PING);
    printer
        .send_frame(crate::client::OP_PONG, true, &frame.payload)
        .await;
    printer.send_text(TELEMETRY).await;
    wait_for("telemetry after pong", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|s| s.state == Some(DeviceState::Printing))
    })
    .await;
}

#[tokio::test]
async fn authentication_rejections_are_explicit() {
    let s = start().await;

    let mut wrong_token = Request::new(FINGERPRINT, TOKEN);
    wrong_token.token = Some("wrong-token".to_owned());
    assert_eq!(request(s.addr, &wrong_token).await.status, 401);

    let mut unknown = Request::new(FINGERPRINT, TOKEN);
    unknown.fingerprint = Some("Z".repeat(16));
    assert_eq!(request(s.addr, &unknown).await.status, 403);

    let mut short = Request::new(FINGERPRINT, TOKEN);
    short.fingerprint = Some("SHORT".to_owned());
    assert_eq!(request(s.addr, &short).await.status, 403);

    let mut no_token = Request::new(FINGERPRINT, TOKEN);
    no_token.token = None;
    assert_eq!(request(s.addr, &no_token).await.status, 401);

    let mut no_protocol = Request::new(FINGERPRINT, TOKEN);
    no_protocol.protocol = None;
    assert_eq!(request(s.addr, &no_protocol).await.status, 400);

    let mut no_upgrade = Request::new(FINGERPRINT, TOKEN);
    no_upgrade.upgrade = false;
    assert_eq!(request(s.addr, &no_upgrade).await.status, 400);
}
