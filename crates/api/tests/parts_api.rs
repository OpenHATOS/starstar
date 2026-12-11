use axum::{
    body::Body,
    http::{Method, StatusCode},
};
use starstar_shared::Role;
mod common;
mod fake_prusalink;
use fake_prusalink::TestApi;

#[tokio::test]
async fn creates_parts_and_retires_library() {
    let api = TestApi::start().await;
    let response = api
        .call(
            Role::Operator,
            Method::POST,
            "/api/parts",
            &[("content-type", "application/json")],
            Body::from(r#"{"name":"Cube"}"#),
        )
        .await;
    assert_eq!(response.status, StatusCode::CREATED);
    assert_eq!(response.json()["name"], "Cube");
    assert_eq!(
        api.call(
            Role::Viewer,
            Method::GET,
            "/api/library",
            &[],
            Body::empty()
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn upload_tree_preview_download_and_match() {
    let api = TestApi::start().await;
    let json_headers = [("content-type", "application/json")];
    let part = api
        .call(
            Role::Operator,
            Method::POST,
            "/api/parts",
            &json_headers,
            Body::from(r#"{"name":"Cube"}"#),
        )
        .await
        .json();
    let id = part["id"].as_i64().unwrap();
    let api_ref = &api;
    let upload = |path: String, data: &'static [u8]| async move {
        api_ref
            .call(
                Role::Operator,
                Method::POST,
                &path,
                &[("content-length", &data.len().to_string())],
                Body::from(data),
            )
            .await
    };
    let source = upload(format!("/api/parts/{id}/files?name=cube.step"), b"STEP").await;
    assert_eq!(source.status, 201);
    let duplicate = upload(format!("/api/parts/{id}/files?name=cube.step"), b"STEP").await;
    assert_eq!(duplicate.status, 200);
    assert_eq!(duplicate.json()["id"], source.json()["id"]);
    assert_eq!(
        api.call(
            Role::Operator,
            Method::POST,
            &format!("/api/parts/{id}/files?name=x.step"),
            &[],
            Body::from("x")
        )
        .await
        .status,
        411
    );
    let setup = api
        .call(
            Role::Operator,
            Method::POST,
            &format!("/api/parts/{id}/setups"),
            &json_headers,
            Body::from(r#"{"name":"Plate"}"#),
        )
        .await
        .json();
    let sid = setup["id"].as_i64().unwrap();
    let data: &'static [u8] = include_bytes!("../../../prints/cube-12mm/cube-12mm.MK4.bgcode");
    let slice = upload(
        format!("/api/parts/{id}/files?name=cube.bgcode&setup={sid}&profile=speed"),
        data,
    )
    .await;
    assert_eq!(slice.status, 201);
    let file = slice.json();
    let fid = file["id"].as_i64().unwrap();
    let tree = api
        .call(
            Role::Viewer,
            Method::GET,
            &format!("/api/parts/{id}"),
            &[],
            Body::empty(),
        )
        .await
        .json();
    assert_eq!(tree["setups"][0]["revisions"][0]["number"], 1);
    assert_eq!(tree["setups"][0]["revisions"][0]["slices"][0]["id"], fid);
    assert_eq!(
        tree["setups"][0]["revisions"][0]["slices"][0]["target"]["profile"],
        "speed"
    );
    let preview = api
        .call(
            Role::Viewer,
            Method::GET,
            &format!("/api/files/{fid}/preview"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(preview.status, 200);
    assert_eq!(preview.headers["content-type"], "image/png");
    assert_eq!(preview.headers["cache-control"], "private, max-age=300");
    assert_eq!(preview.headers["x-content-type-options"], "nosniff");
    assert_eq!(
        preview.headers["content-security-policy"],
        "default-src 'none'; sandbox; frame-ancestors 'none'"
    );
    let download = api
        .call(
            Role::Viewer,
            Method::GET,
            &format!("/api/files/{fid}/download"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(download.body, data);
    assert_eq!(download.headers["content-type"], "application/octet-stream");
    assert_eq!(download.headers["x-content-type-options"], "nosniff");
    assert_eq!(
        download.headers["content-disposition"],
        "attachment; filename*=UTF-8''cube.bgcode"
    );
    let result = api
        .call(
            Role::Operator,
            Method::GET,
            &format!("/api/parts/{id}/match?setup={sid}&profile=speed"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(result.status, 200);
    assert_eq!(result.json()[0]["slice"]["id"], fid);
    tokio::fs::remove_file(
        api.state
            .parts
            .blobs
            .preview(file["sha256"].as_str().unwrap()),
    )
    .await
    .unwrap();
    assert_eq!(
        api.get(Role::Viewer, &format!("/api/files/{fid}/preview"))
            .await
            .status,
        500
    );
}

#[tokio::test]
async fn other_download_and_unreachable_printer() {
    let api = TestApi::start().await;
    api.add_printer("offline", "127.0.0.1:1", fake_prusalink::PASSWORD)
        .await;
    let p = api
        .call(
            Role::Operator,
            Method::POST,
            "/api/parts",
            &[("content-type", "application/json")],
            Body::from(r#"{"name":"Other"}"#),
        )
        .await
        .json();
    let id = p["id"].as_i64().unwrap();
    let file = api
        .call(
            Role::Operator,
            Method::POST,
            &format!("/api/parts/{id}/files?role=other&name=note.txt"),
            &[("content-length", "4")],
            Body::from("test"),
        )
        .await
        .json();
    let fid = file["id"].as_i64().unwrap();
    assert_eq!(
        api.call(
            Role::Viewer,
            Method::GET,
            &format!("/api/files/{fid}/preview"),
            &[],
            Body::empty()
        )
        .await
        .status,
        404
    );
    let d = api
        .call(
            Role::Viewer,
            Method::GET,
            &format!("/api/files/{fid}/download"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(
        d.headers["content-disposition"],
        "attachment; filename*=UTF-8''note.txt"
    );
    let result = api
        .call(
            Role::Operator,
            Method::GET,
            &format!("/api/parts/{id}/match"),
            &[],
            Body::empty(),
        )
        .await
        .json();
    let offline = result
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["printer"] == "offline")
        .unwrap();
    assert_eq!(offline["blocked"], "printer unreachable");
}

#[tokio::test]
async fn upload_limit_and_missing_asset() {
    let api = TestApi::start_with(starstar_api::config::Config {
        max_upload_bytes: 4,
        ..Default::default()
    })
    .await;
    let part = api
        .send_json(
            Role::Operator,
            Method::POST,
            "/api/parts",
            serde_json::json!({"name":"p"}),
        )
        .await
        .json();
    let id = part["id"].as_i64().unwrap();
    let path = format!("/api/parts/{id}/files?name=a.step");
    assert_eq!(
        api.call(
            Role::Operator,
            Method::POST,
            &path,
            &[("content-length", "5")],
            Body::from("12345")
        )
        .await
        .status,
        413
    );
    let file = api
        .call(
            Role::Operator,
            Method::POST,
            &path,
            &[("content-length", "4")],
            Body::from("1234"),
        )
        .await
        .json();
    let fid = file["id"].as_i64().unwrap();
    tokio::fs::remove_file(api.state.parts.blobs.path(file["sha256"].as_str().unwrap()))
        .await
        .unwrap();
    assert_eq!(
        api.get(Role::Viewer, &format!("/api/files/{fid}/download"))
            .await
            .status,
        500
    );
}

#[tokio::test]
async fn upload_uses_latest_model_after_streaming() {
    let api = TestApi::start().await;
    let part = api
        .send_json(
            Role::Operator,
            Method::POST,
            "/api/parts",
            serde_json::json!({"name":"p"}),
        )
        .await
        .json();
    let id = part["id"].as_i64().unwrap();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (resume_tx, resume_rx) = tokio::sync::oneshot::channel();
    let stream = futures_util::stream::once(async move {
        started_tx.send(()).unwrap();
        resume_rx.await.unwrap();
        Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"STEP"))
    });
    let path = format!("/api/parts/{id}/files?name=a.step");
    let upload = api.call(
        Role::Operator,
        Method::POST,
        &path,
        &[("content-length", "4")],
        Body::from_stream(stream),
    );
    let revision = async {
        started_rx.await.unwrap();
        let r = api
            .send_json(
                Role::Operator,
                Method::POST,
                &format!("/api/parts/{id}/revisions"),
                serde_json::json!({"carry":[]}),
            )
            .await;
        assert_eq!(r.status, 201);
        let revision = r.json()["id"].as_i64().unwrap();
        resume_tx.send(()).unwrap();
        revision
    };
    let (file, revision) = tokio::join!(upload, revision);
    assert_eq!(file.status, 201);
    assert_eq!(file.json()["model_revision_id"], revision);
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../prints/cube-12mm/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// The cube slice without its thumbnail blocks, so the server has to add them.
fn without_thumbnails(name: &str) -> Vec<u8> {
    starstar_printfile::bgcode::insert_thumbnails(&fixture(name), &[]).expect("thumbnail removal")
}

async fn part_with_revision(api: &TestApi) -> (i64, i64) {
    let part = api
        .send_json(
            Role::Operator,
            Method::POST,
            "/api/parts",
            serde_json::json!({"name":"Cube"}),
        )
        .await
        .json();
    (
        part["id"].as_i64().unwrap(),
        part["model_revisions"][0]["id"].as_i64().unwrap(),
    )
}

async fn setup_for(api: &TestApi, part: i64) -> i64 {
    api.send_json(
        Role::Operator,
        Method::POST,
        &format!("/api/parts/{part}/setups"),
        serde_json::json!({"name":"Plate"}),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap()
}

async fn upload(
    api: &TestApi,
    part: i64,
    query: &str,
    data: &[u8],
) -> fake_prusalink::TestResponse {
    let len = data.len().to_string();
    api.call(
        Role::Operator,
        Method::POST,
        &format!("/api/parts/{part}/files?{query}"),
        &[("content-length", &len)],
        Body::from(data.to_vec()),
    )
    .await
}

#[tokio::test]
async fn upload_adds_thumbnails_when_model_has_stl() {
    let api = TestApi::start().await;
    let (part, revision) = part_with_revision(&api).await;
    let stl = upload(
        &api,
        part,
        &format!("name=cube-12mm.stl&role=source&model_revision={revision}"),
        &fixture("cube-12mm.stl"),
    )
    .await;
    assert_eq!(stl.status, 201);
    let setup = setup_for(&api, part).await;
    let data = without_thumbnails("cube-12mm.MK4S.bgcode");
    let response = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &data,
    )
    .await;
    assert_eq!(response.status, 201, "{}", response.text());
    let file = response.json();
    assert_eq!(file["thumbnails_added"], true);
    assert_eq!(file["has_preview"], true);
    assert_eq!(file["note"], "thumbnails added by starstar");
    let id = file["id"].as_i64().unwrap();
    let download = api
        .get(Role::Viewer, &format!("/api/files/{id}/download"))
        .await;
    assert_ne!(download.body, data);
    assert!(starstar_printfile::bgcode::has_thumbnails(&download.body));
}

#[tokio::test]
async fn reupload_keeps_note_and_does_not_claim_new_thumbnails() {
    let api = TestApi::start().await;
    let (part, revision) = part_with_revision(&api).await;
    let stl = upload(
        &api,
        part,
        &format!("name=cube-12mm.stl&role=source&model_revision={revision}"),
        &fixture("cube-12mm.stl"),
    )
    .await;
    assert_eq!(stl.status, 201);
    let setup = setup_for(&api, part).await;
    let data = without_thumbnails("cube-12mm.MK4S.bgcode");
    let first = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &data,
    )
    .await
    .json();
    assert_eq!(first["thumbnails_added"], true);
    let id = first["id"].as_i64().unwrap();
    api.call(
        Role::Operator,
        Method::PATCH,
        &format!("/api/files/{id}"),
        &[("content-type", "application/json")],
        Body::from(r#"{"note":"manual note"}"#),
    )
    .await;
    let again = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &data,
    )
    .await;
    assert_eq!(again.status, 200, "{}", again.text());
    let file = again.json();
    assert_eq!(file["id"], id);
    assert_eq!(file["thumbnails_added"], false);
    assert_eq!(file["note"], "manual note");
}

#[tokio::test]
async fn upload_keeps_bytes_without_source_model() {
    let api = TestApi::start().await;
    let (part, _) = part_with_revision(&api).await;
    let setup = setup_for(&api, part).await;
    let data = without_thumbnails("cube-12mm.MK4S.bgcode");
    let response = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &data,
    )
    .await;
    assert_eq!(response.status, 201);
    let file = response.json();
    assert_eq!(file["thumbnails_added"], false);
    assert_eq!(file["thumbnails_skipped"], "no source model");
    let id = file["id"].as_i64().unwrap();
    let download = api
        .get(Role::Viewer, &format!("/api/files/{id}/download"))
        .await;
    assert_eq!(download.body, data);
}

#[tokio::test]
async fn upload_keeps_corrupt_bgcode() {
    let api = TestApi::start().await;
    let (part, _) = part_with_revision(&api).await;
    let setup = setup_for(&api, part).await;
    let mut data = without_thumbnails("cube-12mm.MK4S.bgcode");
    data.truncate(16);
    let response = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &data,
    )
    .await;
    assert_eq!(response.status, 201, "{}", response.text());
    let id = response.json()["id"].as_i64().unwrap();
    let download = api
        .get(Role::Viewer, &format!("/api/files/{id}/download"))
        .await;
    assert_eq!(download.body, data);
}

#[tokio::test]
async fn backfill_creates_replacement() {
    let api = TestApi::start().await;
    let (part, revision) = part_with_revision(&api).await;
    let setup = setup_for(&api, part).await;
    let data = without_thumbnails("cube-12mm.MK4S.bgcode");
    let slice = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &data,
    )
    .await
    .json();
    let old = slice["id"].as_i64().unwrap();
    assert_eq!(slice["thumbnails_skipped"], "no source model");
    let stl = upload(
        &api,
        part,
        &format!("name=cube-12mm.stl&role=source&model_revision={revision}"),
        &fixture("cube-12mm.stl"),
    )
    .await;
    assert_eq!(stl.status, 201);
    let response = api
        .call(
            Role::Operator,
            Method::POST,
            &format!("/api/files/{old}/thumbnails"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let new = response.json();
    assert_eq!(new["has_preview"], true);
    assert_eq!(new["note"], "thumbnails added by starstar");
    let new_id = new["id"].as_i64().unwrap();
    assert_ne!(new_id, old);
    let previous = api.get(Role::Viewer, &format!("/api/files/{old}")).await;
    assert_eq!(previous.json()["superseded_by"], new_id);
}

#[tokio::test]
async fn backfill_supersedes_requested_slice_after_profile_reset() {
    let api = TestApi::start().await;
    let (part, revision) = part_with_revision(&api).await;
    let setup = setup_for(&api, part).await;
    let old = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &without_thumbnails("cube-12mm.MK4S.bgcode"),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap();
    let stl = upload(
        &api,
        part,
        &format!("name=cube-12mm.stl&role=source&model_revision={revision}"),
        &fixture("cube-12mm.stl"),
    )
    .await;
    assert_eq!(stl.status, 201);
    let cleared = api
        .call(
            Role::Operator,
            Method::PATCH,
            &format!("/api/files/{old}"),
            &[("content-type", "application/json")],
            Body::from(r#"{"profile":null}"#),
        )
        .await;
    assert_eq!(cleared.status, 200);
    let response = api
        .call(
            Role::Operator,
            Method::POST,
            &format!("/api/files/{old}/thumbnails"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let new = response.json()["id"].as_i64().unwrap();
    assert_ne!(new, old);
    let previous = api.get(Role::Viewer, &format!("/api/files/{old}")).await;
    assert_eq!(previous.json()["superseded_by"], new);
}

#[tokio::test]
async fn backfill_conflict_when_already_has() {
    let api = TestApi::start().await;
    let (part, revision) = part_with_revision(&api).await;
    let stl = upload(
        &api,
        part,
        &format!("name=cube-12mm.stl&role=source&model_revision={revision}"),
        &fixture("cube-12mm.stl"),
    )
    .await;
    assert_eq!(stl.status, 201);
    let setup = setup_for(&api, part).await;
    let id = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4.bgcode&role=slice&setup={setup}"),
        &fixture("cube-12mm.MK4.bgcode"),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap();
    let response = api
        .call(
            Role::Operator,
            Method::POST,
            &format!("/api/files/{id}/thumbnails"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(response.status, 409);
    assert_eq!(response.json()["error"], "already has thumbnails");
}

#[tokio::test]
async fn backfill_requires_operator() {
    let api = TestApi::start().await;
    let response = api
        .call(
            Role::Viewer,
            Method::POST,
            "/api/files/1/thumbnails",
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(response.status, 403);
}

#[tokio::test]
async fn backfill_prefers_stl_over_step() {
    let api = TestApi::start().await;
    let (part, revision) = part_with_revision(&api).await;
    let setup = setup_for(&api, part).await;
    let old = upload(
        &api,
        part,
        &format!("name=cube-12mm.MK4S.bgcode&role=slice&setup={setup}"),
        &without_thumbnails("cube-12mm.MK4S.bgcode"),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap();
    let step = upload(
        &api,
        part,
        &format!("name=broken.step&role=source&model_revision={revision}"),
        b"",
    )
    .await;
    assert_eq!(step.status, 201);
    let stl = upload(
        &api,
        part,
        &format!("name=cube-12mm.stl&role=source&model_revision={revision}"),
        &fixture("cube-12mm.stl"),
    )
    .await;
    assert_eq!(stl.status, 201);
    let response = api
        .call(
            Role::Operator,
            Method::POST,
            &format!("/api/files/{old}/thumbnails"),
            &[],
            Body::empty(),
        )
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["has_preview"], true);
}
