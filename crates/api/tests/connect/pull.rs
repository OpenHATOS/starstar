//! End-to-end pairing and job pulling: register, claim, collect the token,
//! download a file over the session, then start a print.

use std::time::Duration;

use starstar_api::connect::frame::ServerMessage;
use starstar_api::connect::wire::{Command, DeviceState, EventKind};
use starstar_api::connect::{CommandOutcome, MAX_SEGMENT, Poll};

use crate::client::{self, OP_TEXT, SimPrinter};
use crate::server::{FINGERPRINT, PRINTER, TOKEN, start, wait_for};

const INFO: &str = include_str!("fixtures/event_info.json");
const JOB_INFO: &str = include_str!("fixtures/event_job_info.json");
const REGISTER: &str = include_str!("fixtures/register_request.json");

const FILE_ID: u32 = 2_882_400_001;
const PREFIX: &str = "ABCDEFGHIJKLMNOP";

fn segment(hash: bool, file_id: u32, start: u64, end: u64) -> String {
    let first = if hash {
        r#""hash":"abc123","team_id":1,"transfer_id":7,"#
    } else {
        ""
    };
    format!(
        r#"{{"transfer":"inline",{first}"chunk":4096,"file_id":{file_id},"start":{start},"end":{end}}}"#
    )
}

fn transfer_info(id: u32, size: u64) -> String {
    format!(
        r#"{{"event":"TRANSFER_INFO","command_id":{id},"transfer_id":7,"data":{{"type":"FROM_CONNECT","size":{size},"transferred":0,"path":"/usb/cube.bgcode"}}}}"#
    )
}

#[tokio::test]
async fn registration_issues_a_code_and_hands_over_the_token() {
    let s = start().await;

    let response = client::http(
        s.addr,
        "POST",
        "/p/register",
        &[("Fingerprint", PREFIX)],
        Some(REGISTER),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.status);
    let code = response.header("code").expect("a Code header").to_owned();
    assert_eq!(code.chars().count(), 8);

    let pending = client::http(
        s.addr,
        "GET",
        "/p/register",
        &[("Code", &code), ("Fingerprint", PREFIX)],
        None,
    )
    .await;
    assert_eq!(pending.status, 202, "not claimed yet");

    let unknown = client::http(
        s.addr,
        "GET",
        "/p/register",
        &[("Code", "ZZZZZZZZ"), ("Fingerprint", PREFIX)],
        None,
    )
    .await;
    assert_eq!(unknown.status, 202, "an unknown code keeps polling");
    assert!(unknown.header("token").is_none());

    let claim = s.hub.claim_registration(&code, PRINTER).await.unwrap();
    assert_eq!(claim.sn, "CZPX1234X004XK56789");
    assert_eq!(claim.fingerprint, FINGERPRINT);

    let spoofed = client::http(
        s.addr,
        "POST",
        "/p/register",
        &[("Fingerprint", "1234567890123456")],
        Some(REGISTER),
    )
    .await;
    assert_eq!(
        spoofed.status, 403,
        "an optional header must agree with the body"
    );

    let wrong = client::http(
        s.addr,
        "GET",
        "/p/register",
        &[("Code", &code), ("Fingerprint", "1234567890123456")],
        None,
    )
    .await;
    assert_eq!(wrong.status, 403);
    assert!(wrong.header("token").is_none());

    let issued = client::http(
        s.addr,
        "GET",
        "/p/register",
        &[("Code", &code), ("Fingerprint", PREFIX)],
        None,
    )
    .await;
    assert_eq!(issued.status, 200);
    let token = issued.header("token").expect("a Token header").to_owned();
    assert_eq!(token.len(), 20);

    // The token from the registration authorizes the session.
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, &token).await;
    printer.send_text(INFO).await;
    wait_for("the registered printer is online", || {
        s.hub
            .snapshot(PRINTER)
            .and_then(|snapshot| snapshot.info)
            .is_some_and(|info| info.sn == "CZPX1234X004XK56789")
    })
    .await;
}

#[tokio::test]
async fn registration_rejects_bodies_that_are_not_a_printer() {
    let s = start().await;
    let bad = r#"{"sn":"","fingerprint":"short","printer_type":"1.4","firmware":""}"#;
    let response = client::http(s.addr, "POST", "/p/register", &[], Some(bad)).await;
    assert_eq!(response.status, 400);

    // A claim of an unknown code is reported, not silently accepted.
    assert!(matches!(
        s.hub.claim_registration("NOPE2345", PRINTER).await,
        Err(starstar_api::connect::ClaimError::NotFound)
    ));
}

#[tokio::test]
async fn registration_is_rate_limited_by_fingerprint() {
    let s = start().await;
    for _ in 0..4 {
        let response = client::http(
            s.addr,
            "POST",
            "/p/register",
            &[("Fingerprint", PREFIX)],
            Some(REGISTER),
        )
        .await;
        assert_eq!(response.status, 200);
    }
    let response = client::http(
        s.addr,
        "POST",
        "/p/register",
        &[("Fingerprint", PREFIX)],
        Some(REGISTER),
    )
    .await;
    assert_eq!(response.status, 429);
}

#[tokio::test]
async fn registration_is_rate_limited_by_source_ip() {
    let s = start().await;
    for n in 0..31 {
        let prefix = format!("{n:016}");
        let fingerprint = format!("{prefix}{}", "A".repeat(34));
        let mut body: serde_json::Value = serde_json::from_str(REGISTER).unwrap();
        body["fingerprint"] = fingerprint.into();
        let response = client::http(
            s.addr,
            "POST",
            "/p/register",
            &[("Fingerprint", &prefix)],
            Some(&body.to_string()),
        )
        .await;
        assert_eq!(response.status, if n < 30 { 200 } else { 429 });
    }
}

#[tokio::test]
async fn a_code_can_be_claimed_once() {
    let s = start().await;
    let response = client::http(
        s.addr,
        "POST",
        "/p/register",
        &[("Fingerprint", PREFIX)],
        Some(REGISTER),
    )
    .await;
    let code = response.header("code").unwrap().to_owned();
    s.hub.claim_registration(&code, PRINTER).await.unwrap();
    assert!(matches!(
        s.hub.claim_registration(&code, "other").await,
        Err(starstar_api::connect::ClaimError::AlreadyClaimed)
    ));
    // The first claim keeps the token; the rejected second claim changes nothing.
    assert!(matches!(
        s.hub.poll_registration(&code),
        Some(Poll::Issued { .. })
    ));
}

#[tokio::test]
async fn printer_pulls_the_file_in_segments() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;

    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("cube.bgcode");
    std::fs::write(&local, &data).unwrap();

    let hub = s.hub.clone();
    let download = tokio::spawn(async move {
        hub.start_download(
            PRINTER,
            "/usb/cube.bgcode",
            local,
            "abc123".to_owned(),
            1,
            Duration::from_secs(5),
        )
        .await
    });

    let frame = printer.recv_data().await.expect("the download command");
    assert_eq!(frame.opcode, OP_TEXT);
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a J command");
    };
    assert_eq!(
        command,
        Command::StartInlineDownload {
            path: "/usb/cube.bgcode".to_owned(),
            orig_size: 10_000,
            team_id: 1,
            hash: "abc123".to_owned(),
        }
    );

    printer.send_text(&transfer_info(id, 10_000)).await;
    let completion = download
        .await
        .unwrap()
        .expect("the printer accepted the download");
    assert!(s.hub.is_downloading(PRINTER));

    printer
        .send_text(&segment(true, FILE_ID, 0, MAX_SEGMENT.min(9_999)))
        .await;
    let mut received = Vec::new();
    while received.len() < data.len() {
        let frame = printer.recv_data().await.expect("a T message");
        let ServerMessage::FileData { file_id, bytes } =
            ServerMessage::decode(&frame.payload).expect("a T message")
        else {
            panic!("expected file data");
        };
        assert_eq!(file_id, FILE_ID);
        assert!(!bytes.is_empty(), "a valid segment is never empty");
        assert!(
            bytes.len() <= 4096,
            "the printer asks for 4096-byte messages"
        );
        received.extend_from_slice(&bytes);
    }
    assert_eq!(
        received, data,
        "the printer receives the file byte for byte"
    );

    // A following request identifies the transfer by file_id alone.
    printer.send_text(&segment(false, 1234, 0, 0)).await;
    let frame = printer.recv_data().await.expect("an error T message");
    let ServerMessage::FileData { file_id, bytes } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected file data");
    };
    assert_eq!(file_id, 1234, "an unknown file_id fails that transfer only");
    assert!(bytes.is_empty(), "an empty payload reports the failure");

    printer
        .send_text(r#"{"event":"TRANSFER_FINISHED","transfer_id":7,"data":{"start_cmd_id":1}}"#)
        .await;
    assert!(completion.await.expect("transfer completion"));
    wait_for("the download ended", || !s.hub.is_downloading(PRINTER)).await;
}

#[tokio::test]
async fn incomplete_overwrite_does_not_delete_existing_file() {
    use axum::{body::Body, http::Request};
    use starstar_api::store::StoredPrinter;
    use starstar_shared::{PrinterKind, Role};
    use tower::ServiceExt;

    let s = start().await;
    let mut state = crate::common::test_state().await;
    state.connect = s.hub.clone();
    state
        .store
        .insert(StoredPrinter {
            name: PRINTER.to_owned(),
            kind: PrinterKind::Mk4,
            host: String::new(),
            username: String::new(),
            password: String::new(),
        })
        .await
        .unwrap();
    state
        .store
        .bind_connect(
            PRINTER,
            FINGERPRINT,
            &starstar_api::connect::hash_token(TOKEN),
        )
        .await
        .unwrap();
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let request = crate::common::authorize(
        Request::put("/api/printers/mk4/files/usb/cube.bgcode?overwrite=true")
            .header("content-length", "100"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::from("short"))
    .unwrap();
    let response = starstar_api::router(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::BAD_REQUEST);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), printer.recv_data())
            .await
            .is_err(),
        "no delete command should be sent"
    );
}

#[tokio::test]
async fn cancelled_api_upload_releases_transfer() {
    use axum::{body::Body, http::Request};
    use starstar_api::store::StoredPrinter;
    use starstar_shared::{PrinterKind, Role};
    use tower::ServiceExt;

    let s = start().await;
    let mut state = crate::common::test_state().await;
    state.connect = s.hub.clone();
    state
        .store
        .insert(StoredPrinter {
            name: PRINTER.to_owned(),
            kind: PrinterKind::Mk4,
            host: String::new(),
            username: String::new(),
            password: String::new(),
        })
        .await
        .unwrap();
    state
        .store
        .bind_connect(
            PRINTER,
            FINGERPRINT,
            &starstar_api::connect::hash_token(TOKEN),
        )
        .await
        .unwrap();
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let request = crate::common::authorize(
        Request::put("/api/printers/mk4/files/usb/cube.bgcode").header("content-length", "4"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::from("test"))
    .unwrap();
    let app = starstar_api::router(state.clone());
    let action = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("download command");
    let ServerMessage::Command { id, .. } = ServerMessage::decode(&frame.payload).unwrap() else {
        panic!("expected inline download");
    };
    printer.send_text(&transfer_info(id, 4)).await;
    wait_for("download active", || s.hub.is_downloading(PRINTER)).await;
    let concurrent = crate::common::authorize(
        Request::put("/api/printers/mk4/files/usb/other.bgcode?overwrite=true")
            .header("content-length", "4"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::from("test"))
    .unwrap();
    let response = starstar_api::router(state)
        .oneshot(concurrent)
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);
    action.abort();
    let _ = action.await;
    wait_for("download released", || !s.hub.is_downloading(PRINTER)).await;
}

#[tokio::test]
async fn api_upload_print_serves_file_then_starts_job() {
    use starstar_shared::Role;
    use std::net::SocketAddr;

    let mut state = crate::common::test_state().await;
    state.connect = starstar_api::connect::ConnectHub::new(
        state.store.clone(),
        starstar_api::connect::ConnectLimits::default(),
    );
    let admin = crate::common::token_for(&state, "pair-admin", Role::Admin).await;
    let operator = crate::common::token_for(&state, "print-operator", Role::Operator).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = starstar_api::router(state.clone());
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let response = client::http(
        addr,
        "POST",
        "/p/register",
        &[("Fingerprint", PREFIX)],
        Some(REGISTER),
    )
    .await;
    assert_eq!(response.status, 200);
    let code = response.header("code").unwrap().to_owned();
    let pending = client::http(
        addr,
        "GET",
        "/p/register",
        &[("Code", &code), ("Fingerprint", PREFIX)],
        None,
    )
    .await;
    assert_eq!(pending.status, 202);
    let auth = format!("Bearer {admin}");
    let claim = client::http(
        addr,
        "POST",
        "/api/printers/mk4/connect/claim",
        &[("Authorization", &auth)],
        Some(&serde_json::json!({"code": code}).to_string()),
    )
    .await;
    assert_eq!(claim.status, 200);
    let issued = client::http(
        addr,
        "GET",
        "/p/register",
        &[("Code", &code), ("Fingerprint", PREFIX)],
        None,
    )
    .await;
    assert_eq!(issued.status, 200);
    let token = issued.header("token").unwrap().to_owned();
    let mut printer = SimPrinter::connect(addr, FINGERPRINT, &token).await;
    wait_for("connected", || state.connect.is_connected(PRINTER)).await;
    let bytes = b"G28\nG1 X10\n";
    let auth = format!("Bearer {operator}");
    let action = tokio::spawn(async move {
        client::http(
            addr,
            "PUT",
            "/api/printers/mk4/files/usb/cube.bgcode?print=true",
            &[("Authorization", &auth)],
            Some("G28\nG1 X10\n"),
        )
        .await
    });
    let frame = printer.recv_data().await.expect("download command");
    let ServerMessage::Command {
        id,
        command:
            Command::StartInlineDownload {
                hash,
                team_id,
                orig_size,
                ..
            },
    } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected inline download");
    };
    assert_eq!(orig_size, bytes.len() as u64);
    printer.send_text(&transfer_info(id, orig_size)).await;
    printer.send_text(&format!(
        r#"{{"transfer":"inline","hash":"{hash}","team_id":{team_id},"transfer_id":7,"chunk":4096,"file_id":{FILE_ID},"start":0,"end":{}}}"#,
        bytes.len() - 1
    )).await;
    let frame = printer.recv_data().await.expect("file bytes");
    assert_eq!(
        ServerMessage::decode(&frame.payload).unwrap(),
        ServerMessage::FileData {
            file_id: FILE_ID,
            bytes: bytes.to_vec()
        }
    );
    printer
        .send_text(r#"{"event":"TRANSFER_FINISHED","transfer_id":7}"#)
        .await;
    let frame = printer.recv_data().await.expect("start print");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected start print");
    };
    assert_eq!(
        command,
        Command::StartPrint {
            path: "/usb/cube.bgcode".to_owned()
        }
    );
    printer
        .send_text(&JOB_INFO.replace("\"command_id\":47", &format!("\"command_id\":{id}")))
        .await;
    assert_eq!(action.await.unwrap().status, 201);
    server.abort();
}

#[tokio::test]
async fn api_status_uses_current_connect_telemetry() {
    use axum::{body::Body, http::Request};
    use starstar_api::store::StoredPrinter;
    use starstar_shared::{PrinterKind, Role};
    use tower::ServiceExt;

    let s = start().await;
    let mut state = crate::common::test_state().await;
    state.connect = s.hub.clone();
    state
        .store
        .insert(StoredPrinter {
            name: PRINTER.to_owned(),
            kind: PrinterKind::Mk4,
            host: String::new(),
            username: String::new(),
            password: String::new(),
        })
        .await
        .unwrap();
    state
        .store
        .bind_connect(
            PRINTER,
            FINGERPRINT,
            &starstar_api::connect::hash_token(TOKEN),
        )
        .await
        .unwrap();
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    printer.send_text(INFO).await;
    printer
        .send_text(include_str!("fixtures/telemetry_full_printing.json"))
        .await;
    wait_for("telemetry", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.info.is_some() && snapshot.temp_bed.is_some())
    })
    .await;
    // Telemetry with a job makes the session probe for its file information.
    if let Ok(Some(frame)) =
        tokio::time::timeout(std::time::Duration::from_millis(300), printer.recv_data()).await
        && let ServerMessage::Command {
            id,
            command: Command::SendJobInfo { .. },
        } = ServerMessage::decode(&frame.payload).unwrap()
    {
        printer
            .send_text(&JOB_INFO.replace("\"command_id\":47", &format!("\"command_id\":{id}")))
            .await;
    }
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/status"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let response = starstar_api::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["state"], "PRINTING");
    assert_eq!(value["nozzle_temp"], 215.1);
    assert_eq!(value["bed_temp"], 60.0);
    let request =
        crate::common::authorize(Request::get("/api/printers/mk4/info"), &state, Role::Viewer)
            .await
            .body(Body::empty())
            .unwrap();
    let response = starstar_api::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let info: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["serial"], "CZPX1234X004XK56789");
    assert_eq!(info["firmware"], "8.0.3+17111");
    assert!(info["api_version"].is_null());
    assert_eq!(info["nozzle_diameter"], 0.4);
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/storage"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let response = starstar_api::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let storage: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(storage[0]["path"], "/usb");
    assert_eq!(storage[0]["free_space"], 1234567);
    assert!(storage[0]["total_space"].is_null());
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/files/usb"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let listing = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("file info command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(
        command,
        Command::SendFileInfo {
            path: "/usb/".to_owned()
        }
    );
    let reply = include_str!("fixtures/event_file_info_folder.json")
        .replace("\"command_id\":49", &format!("\"command_id\":{id}"));
    printer.send_text(&reply).await;
    let response = listing.await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let listing: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(listing["children"][0]["display_name"], "cube.bgcode");
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/files/usb/cube.bgcode"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let details = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("file info command");
    let ServerMessage::Command { id, .. } = ServerMessage::decode(&frame.payload).unwrap() else {
        panic!("expected a command");
    };
    let reply = include_str!("fixtures/event_file_info_file.json")
        .replace("\"command_id\":48", &format!("\"command_id\":{id}"));
    printer.send_text(&reply).await;
    let response = details.await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let details: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(details["meta"]["layer_height"], 0.2);
    assert_eq!(details["meta"]["estimated_print_time"], 3900);
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/thumbnails/usb/cube.bgcode"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let thumbnail = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("file info command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(
        command,
        Command::SendFileInfo {
            path: "/usb/cube.bgcode".to_owned()
        }
    );
    printer
        .send_text(&format!(
            r#"{{"event":"FILE_INFO","command_id":{id},"data":{{"preview":"iVBORw0KGgo="}}}}"#
        ))
        .await;
    let response = thumbnail.await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    assert_eq!(response.headers().get("content-type").unwrap(), "image/png");
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), b"\x89PNG\r\n\x1a\n");
    printer.send_text(JOB_INFO).await;
    wait_for("job info", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.job_info.is_some())
    })
    .await;
    let request =
        crate::common::authorize(Request::get("/api/printers/mk4/job"), &state, Role::Viewer)
            .await
            .body(Body::empty())
            .unwrap();
    let response = starstar_api::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let job: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(job["id"], 12);
    assert_eq!(job["file"]["display_name"], "cube.bgcode");

    let request = crate::common::authorize(
        Request::head("/api/printers/mk4/files/usb/cube.bgcode"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let head = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("file info command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(
        command,
        Command::SendFileInfo {
            path: "/usb/cube.bgcode".to_owned()
        }
    );
    let reply = include_str!("fixtures/event_file_info_file.json")
        .replace("\"command_id\":48", &format!("\"command_id\":{id}"));
    printer.send_text(&reply).await;
    let response = head.await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    assert_eq!(response.headers()["currently-printed"], "true");

    let request = crate::common::authorize(
        Request::delete("/api/printers/mk4/files/usb/cube.bgcode"),
        &state,
        Role::Admin,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let deletion = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    for _ in 0..2 {
        let frame = printer.recv_data().await.expect("file info command");
        let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
        else {
            panic!("expected a command");
        };
        assert_eq!(
            command,
            Command::SendFileInfo {
                path: "/usb/cube.bgcode".to_owned()
            }
        );
        let reply = include_str!("fixtures/event_file_info_file.json")
            .replace("\"command_id\":48", &format!("\"command_id\":{id}"));
        printer.send_text(&reply).await;
    }
    assert_eq!(
        deletion.await.unwrap().status(),
        axum::http::StatusCode::CONFLICT
    );

    let request = crate::common::authorize(
        Request::delete("/api/printers/mk4/files/usb/other.bgcode"),
        &state,
        Role::Admin,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let deletion = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    for _ in 0..2 {
        let frame = printer.recv_data().await.expect("file info command");
        let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
        else {
            panic!("expected a command");
        };
        assert_eq!(
            command,
            Command::SendFileInfo {
                path: "/usb/other.bgcode".to_owned()
            }
        );
        let reply = include_str!("fixtures/event_file_info_file.json")
            .replace("\"command_id\":48", &format!("\"command_id\":{id}"))
            .replace("/usb/CUBE~1.BGC", "/usb/OTHER.BGC");
        printer.send_text(&reply).await;
    }
    let frame = printer.recv_data().await.expect("delete command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(
        command,
        Command::DeleteFile {
            path: "/usb/other.bgcode".to_owned()
        }
    );
    printer
        .send_text(&format!(
            r#"{{"event":"FILE_CHANGED","command_id":{id},"data":{{}}}}"#
        ))
        .await;
    assert_eq!(
        deletion.await.unwrap().status(),
        axum::http::StatusCode::NO_CONTENT
    );

    for force in [false, true] {
        let uri = format!("/api/printers/mk4/files/usb/folder?force={force}");
        let request = crate::common::authorize(Request::delete(uri), &state, Role::Admin)
            .await
            .body(Body::empty())
            .unwrap();
        let app = starstar_api::router(state.clone());
        let deletion = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
        let frame = printer.recv_data().await.expect("folder info command");
        let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
        else {
            panic!("expected a command");
        };
        assert_eq!(
            command,
            Command::SendFileInfo {
                path: "/usb/folder".to_owned()
            }
        );
        printer.send_text(&format!(
            r#"{{"event":"FILE_INFO","command_id":{id},"data":{{"type":"FOLDER","read_only":false,"path":"/usb/folder","children":[{{"name":"CHILD.GCO","type":"FILE","read_only":false}}]}}}}"#
        )).await;
        if force {
            for _ in 0..2 {
                let frame = printer.recv_data().await.expect("child info command");
                let ServerMessage::Command { id, command } =
                    ServerMessage::decode(&frame.payload).unwrap()
                else {
                    panic!("expected a command");
                };
                assert_eq!(
                    command,
                    Command::SendFileInfo {
                        path: "/usb/folder/CHILD.GCO".to_owned()
                    }
                );
                printer.send_text(&format!(
                    r#"{{"event":"FILE_INFO","command_id":{id},"data":{{"type":"FILE","read_only":false,"path":"/usb/folder/CHILD.GCO"}}}}"#
                )).await;
            }
            for expected in [
                Command::DeleteFile {
                    path: "/usb/folder/CHILD.GCO".to_owned(),
                },
                Command::DeleteFolder {
                    path: "/usb/folder".to_owned(),
                },
            ] {
                let frame = printer.recv_data().await.expect("delete command");
                let ServerMessage::Command { id, command } =
                    ServerMessage::decode(&frame.payload).unwrap()
                else {
                    panic!("expected a command");
                };
                assert_eq!(command, expected);
                printer
                    .send_text(&format!(
                        r#"{{"event":"FILE_CHANGED","command_id":{id},"data":{{}}}}"#
                    ))
                    .await;
            }
        }
        assert_eq!(
            deletion.await.unwrap().status(),
            if force {
                axum::http::StatusCode::NO_CONTENT
            } else {
                axum::http::StatusCode::CONFLICT
            }
        );
    }

    let invalid = crate::common::authorize(
        Request::put("/api/printers/mk4/job/999/pause"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::empty())
    .unwrap();
    assert_eq!(
        starstar_api::router(state.clone())
            .oneshot(invalid)
            .await
            .unwrap()
            .status(),
        axum::http::StatusCode::NOT_FOUND
    );
    for (method, path, expected) in [
        ("PUT", "/api/printers/mk4/job/12/pause", Command::PausePrint),
        (
            "PUT",
            "/api/printers/mk4/job/12/resume",
            Command::ResumePrint,
        ),
        ("DELETE", "/api/printers/mk4/job/12", Command::StopPrint),
    ] {
        let request = crate::common::authorize(
            Request::builder().method(method).uri(path),
            &state,
            Role::Operator,
        )
        .await
        .body(Body::empty())
        .unwrap();
        let app = starstar_api::router(state.clone());
        let action = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
        let frame = printer.recv_data().await.expect("job command");
        let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
        else {
            panic!("expected a command");
        };
        assert_eq!(command, expected);
        printer
            .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
            .await;
        assert_eq!(
            action.await.unwrap().status(),
            axum::http::StatusCode::NO_CONTENT
        );
    }
    for buttons in [r#"["Stop"]"#, r#"["continue"]"#] {
        let expected: Vec<String> = serde_json::from_str(buttons).unwrap();
        printer.send_text(&format!(
            r#"{{"event":"STATE_CHANGED","dialog_id":3,"state":"ATTENTION","data":{{"buttons":{buttons}}}}}"#
        )).await;
        wait_for("dialog buttons", || {
            s.hub
                .snapshot(PRINTER)
                .is_some_and(|snapshot| snapshot.dialog_buttons.as_ref() == Some(&expected))
        })
        .await;
        let request = crate::common::authorize(
            Request::put("/api/printers/mk4/job/12/continue"),
            &state,
            Role::Operator,
        )
        .await
        .body(Body::empty())
        .unwrap();
        let response = starstar_api::router(state.clone())
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);
    }
    printer
        .send_text(include_str!("fixtures/event_state_changed.json"))
        .await;
    wait_for("Continue offered", || {
        s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
            snapshot
                .dialog_buttons
                .as_ref()
                .is_some_and(|buttons| buttons.iter().any(|button| button == "Continue"))
        })
    })
    .await;
    let request = crate::common::authorize(
        Request::put("/api/printers/mk4/job/12/continue"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let action = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("dialog action command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(
        command,
        Command::DialogAction {
            dialog_id: 3,
            button: "Continue".to_owned()
        }
    );
    printer
        .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
        .await;
    assert_eq!(
        action.await.unwrap().status(),
        axum::http::StatusCode::NO_CONTENT
    );
    printer
        .send_text(include_str!("fixtures/telemetry_reduced_transfer.json"))
        .await;
    wait_for("transfer telemetry", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.transfer.is_some())
    })
    .await;
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/transfer"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let transfer = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("transfer info command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected command");
    };
    assert_eq!(command, Command::SendTransferInfo);
    let reply = include_str!("fixtures/event_transfer_info.json")
        .replace("\"command_id\":50", &format!("\"command_id\":{id}"));
    printer.send_text(&reply).await;
    let response = transfer.await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let transfer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(transfer["id"], 7);
    assert_eq!(transfer["path"], "/usb/cube.bgcode");
    assert!(transfer["to_print"].is_null());
    let invalid = crate::common::authorize(
        Request::delete("/api/printers/mk4/transfer/999"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::empty())
    .unwrap();
    assert_eq!(
        starstar_api::router(state.clone())
            .oneshot(invalid)
            .await
            .unwrap()
            .status(),
        axum::http::StatusCode::NOT_FOUND
    );
    let request = crate::common::authorize(
        Request::delete("/api/printers/mk4/transfer/7"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state.clone());
    let action = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("stop transfer command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(command, Command::StopTransfer);
    printer
        .send_text(&format!(r#"{{"event":"FINISHED","command_id":{id}}}"#))
        .await;
    assert_eq!(
        action.await.unwrap().status(),
        axum::http::StatusCode::NO_CONTENT
    );
    let request = crate::common::authorize(
        Request::get("/api/printers/mk4/transfer"),
        &state,
        Role::Viewer,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let app = starstar_api::router(state);
    let action = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("transfer info command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(command, Command::SendTransferInfo);
    let reply = include_str!("fixtures/event_transfer_info_none.json")
        .replace("\"command_id\":51", &format!("\"command_id\":{id}"));
    printer.send_text(&reply).await;
    assert_eq!(
        action.await.unwrap().status(),
        axum::http::StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn api_print_dispatches_to_connected_printer() {
    use axum::{body::Body, http::Request};
    use starstar_api::store::StoredPrinter;
    use starstar_shared::{PrinterKind, Role};
    use tower::ServiceExt;

    let s = start().await;
    let mut state = crate::common::test_state().await;
    state.connect = s.hub.clone();
    state
        .store
        .insert(StoredPrinter {
            name: PRINTER.to_owned(),
            kind: PrinterKind::Mk4,
            host: String::new(),
            username: String::new(),
            password: String::new(),
        })
        .await
        .unwrap();
    state
        .store
        .bind_connect(
            PRINTER,
            FINGERPRINT,
            &starstar_api::connect::hash_token(TOKEN),
        )
        .await
        .unwrap();
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let app = starstar_api::router(state.clone());
    let request = crate::common::authorize(
        Request::post("/api/printers/mk4/files/usb/cube.bgcode/print"),
        &state,
        Role::Operator,
    )
    .await
    .body(Body::empty())
    .unwrap();
    let action = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    let frame = printer.recv_data().await.expect("start print command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a command");
    };
    assert_eq!(
        command,
        Command::StartPrint {
            path: "/usb/cube.bgcode".to_owned()
        }
    );
    printer
        .send_text(&JOB_INFO.replace("\"command_id\":47", &format!("\"command_id\":{id}")))
        .await;
    assert_eq!(
        action.await.unwrap().status(),
        axum::http::StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn back_to_back_transfer_end_resolves_the_upload() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    let data = b"G28\n".to_vec();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("cube.bgcode");
    std::fs::write(&local, &data).unwrap();
    let hub = s.hub.clone();
    let download = tokio::spawn(async move {
        hub.start_download(
            PRINTER,
            "/usb/cube.bgcode",
            local,
            "abc123".to_owned(),
            1,
            Duration::from_secs(5),
        )
        .await
    });
    let frame = printer.recv_data().await.expect("download command");
    let ServerMessage::Command { id, .. } = ServerMessage::decode(&frame.payload).unwrap() else {
        panic!("expected a command");
    };
    // Both frames arrive before the start caller resumes.
    printer
        .send_text(&transfer_info(id, data.len() as u64))
        .await;
    printer
        .send_text(r#"{"event":"TRANSFER_ABORTED","transfer_id":7,"machine_reason":"STORAGE_FAILURE","data":{}}"#)
        .await;
    let completion = download
        .await
        .unwrap()
        .expect("the printer accepted the download");
    assert!(!completion.await.expect("transfer completion"));
    wait_for("the download ended", || !s.hub.is_downloading(PRINTER)).await;
}

#[tokio::test]
async fn start_print_waits_for_the_job_info() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;
    printer.send_text(INFO).await;

    let hub = s.hub.clone();
    let request = tokio::spawn(async move {
        hub.request(
            PRINTER,
            Command::StartPrint {
                path: "/usb/cube.bgcode".to_owned(),
            },
        )
        .await
    });

    let frame = printer.recv_data().await.expect("the start command");
    let ServerMessage::Command { id, command } = ServerMessage::decode(&frame.payload).unwrap()
    else {
        panic!("expected a J command");
    };
    assert_eq!(
        command,
        Command::StartPrint {
            path: "/usb/cube.bgcode".to_owned(),
        }
    );

    printer
        .send_text(&JOB_INFO.replace("\"command_id\":47", &format!("\"command_id\":{id}")))
        .await;
    match request.await.unwrap().unwrap() {
        CommandOutcome::Data(event) => {
            assert_eq!(event.event, EventKind::JobInfo);
            let data = event.job_info().expect("job info").unwrap();
            assert_eq!(data.path.as_deref(), Some("/usb/CUBE~1.BGC"));
            assert_eq!(data.display_name.as_deref(), Some("cube.bgcode"));
        }
        other => panic!("expected JOB_INFO, got {other:?}"),
    }
    wait_for("the job file is in the snapshot", || {
        s.hub.snapshot(PRINTER).is_some_and(|snapshot| {
            snapshot
                .job_info
                .and_then(|info| info.path)
                .is_some_and(|path| path == "/usb/CUBE~1.BGC")
        })
    })
    .await;
}

#[tokio::test]
async fn rejected_command_returns_its_reason() {
    let s = start().await;
    let mut printer = SimPrinter::connect(s.addr, FINGERPRINT, TOKEN).await;
    wait_for("connected", || s.hub.is_connected(PRINTER)).await;

    let hub = s.hub.clone();
    let request = tokio::spawn(async move { hub.request(PRINTER, Command::PausePrint).await });
    let frame = printer.recv_data().await.expect("the pause command");
    let ServerMessage::Command { id, .. } = ServerMessage::decode(&frame.payload).unwrap() else {
        panic!("expected a J command");
    };
    printer
        .send_text(&format!(
            r#"{{"event":"REJECTED","command_id":{id},"reason":"No print to pause"}}"#
        ))
        .await;
    match request.await.unwrap().unwrap() {
        CommandOutcome::Rejected(event) => {
            assert_eq!(event.reason.as_deref(), Some("No print to pause"));
        }
        other => panic!("expected REJECTED, got {other:?}"),
    }
    // The snapshot still reports the printer's own state.
    printer.send_text(r#"{"state":"IDLE"}"#).await;
    wait_for("idle telemetry", || {
        s.hub
            .snapshot(PRINTER)
            .is_some_and(|snapshot| snapshot.state == Some(DeviceState::Idle))
    })
    .await;
}
