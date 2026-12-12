//! Files and folders on a printer's storage.

use base64::Engine;
use futures_util::StreamExt;
use starstar_shared::{
    DeleteOptions, FileEntry, FileKind, FileState, PrintMeta, Role, UploadOptions,
};
use tokio::io::AsyncWriteExt;

use super::paths::{file_segments, resolve_storage};
use super::{client, find};
use crate::AppState;
use crate::auth::Caller;
use crate::error::ApiError;

pub const FILE_INFO_ROLE: Role = Role::Viewer;
pub const FILE_STATE_ROLE: Role = Role::Viewer;
pub const PRINT_FILE_ROLE: Role = Role::Operator;
pub const DELETE_FILE_ROLE: Role = Role::Admin;
pub const UPLOAD_FILE_ROLE: Role = Role::Operator;

/// Metadata of a file or folder; `path: None` lists the storage root.
pub async fn file_info(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    storage: &str,
    path: Option<&str>,
) -> Result<FileEntry, ApiError> {
    caller.require(FILE_INFO_ROLE)?;
    let printer = find(state, printer).await?;
    let segments = path.map(file_segments).transpose()?.unwrap_or_default();
    if state.store.is_connect(&printer.name).await? {
        if storage != "usb" {
            return Err(ApiError::NotFound(
                "Connect printers only support usb storage".to_owned(),
            ));
        }
        let remote = if segments.is_empty() {
            "/usb/".to_owned()
        } else {
            format!("/usb/{}", segments.join("/"))
        };
        let outcome = state
            .connect
            .request(
                &printer.name,
                crate::connect::wire::Command::SendFileInfo { path: remote },
            )
            .await
            .map_err(|error| ApiError::Upstream(error.to_string()))?;
        return match outcome {
            crate::connect::CommandOutcome::Data(event) => {
                let data = event.data.ok_or_else(|| {
                    ApiError::Upstream("printer returned no file information".to_owned())
                })?;
                connect_file_entry(&data, segments.last().map_or("usb", String::as_str))
            }
            crate::connect::CommandOutcome::Rejected(event)
            | crate::connect::CommandOutcome::Failed(event) => {
                let reason = event
                    .reason
                    .unwrap_or_else(|| "printer refused file information request".to_owned());
                if reason.eq_ignore_ascii_case("file not found") {
                    Err(ApiError::NotFound(reason))
                } else {
                    Err(ApiError::Conflict(reason))
                }
            }
            crate::connect::CommandOutcome::Finished => Err(ApiError::Upstream(
                "printer returned no file information".to_owned(),
            )),
        };
    }
    let client = client(state, &printer);
    let storage = resolve_storage(&client, storage).await?;
    Ok(client.file_info(&storage, &segments).await?.into())
}

fn connect_file_entry(
    value: &serde_json::Value,
    fallback_name: &str,
) -> Result<FileEntry, ApiError> {
    let invalid = || ApiError::Upstream("printer returned incomplete file information".to_owned());
    let kind = match value
        .get("type")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(invalid)?
    {
        "PRINT_FILE" => FileKind::PrintFile,
        "FIRMWARE" => FileKind::Firmware,
        "FILE" => FileKind::File,
        "FOLDER" => FileKind::Folder,
        _ => FileKind::Other,
    };
    let children = value
        .get("children")
        .map(|children| {
            children
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(|child| {
                    let name = child
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(invalid)?;
                    connect_file_entry(child, name)
                })
                .collect::<Result<Vec<_>, ApiError>>()
        })
        .transpose()?;
    Ok(FileEntry {
        name: value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(fallback_name)
            .to_owned(),
        display_name: value
            .get("display_name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        kind,
        read_only: value
            .get("read_only")
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(invalid)?,
        size: value.get("size").and_then(serde_json::Value::as_u64),
        modified: value.get("m_timestamp").and_then(serde_json::Value::as_i64),
        meta: connect_file_metadata(value),
        has_thumbnail: value
            .get("preview")
            .and_then(serde_json::Value::as_str)
            .is_some(),
        children,
    })
}

fn connect_file_metadata(value: &serde_json::Value) -> Option<PrintMeta> {
    let text = |key| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let number = |key| {
        value
            .get(key)
            .and_then(|value| {
                value
                    .as_f64()
                    .or_else(|| value.as_str().and_then(|text| text.parse::<f64>().ok()))
            })
            .filter(|number| number.is_finite())
    };
    let estimated_print_time = value.get("estimated_print_time").and_then(|time| {
        time.as_u64()
            .or_else(|| time.as_str().and_then(crate::library::parse::parse_time))
    });
    let metadata = PrintMeta {
        estimated_print_time,
        filament_type: text("filament_type"),
        layer_height: number("layer_height"),
        nozzle_diameter: number("nozzle_diameter"),
        printer_model: text("printer_model"),
        print_settings_id: text("print_settings_id"),
        nozzle_temp: number("temperature"),
        bed_temp: number("bed_temperature"),
        filament_used_g: number("filament used [g]"),
        filament_used_mm: number("filament used [mm]"),
    };
    (metadata != PrintMeta::default()).then_some(metadata)
}

/// The file's preview image from the printer: (content type, bytes).
/// 404 when the printer reports no thumbnail, or a link that is not a path
/// on the same printer.
pub async fn file_thumbnail(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    storage: &str,
    path: &str,
) -> Result<(String, axum::body::Bytes), ApiError> {
    caller.require(FILE_INFO_ROLE)?;
    let printer = find(state, printer).await?;
    let segments = file_segments(path)?;
    if state.store.is_connect(&printer.name).await? {
        if storage != "usb" {
            return Err(ApiError::NotFound(
                "Connect printers only support usb storage".to_owned(),
            ));
        }
        let command = crate::connect::wire::Command::SendFileInfo {
            path: format!("/usb/{}", segments.join("/")),
        };
        let outcome = state
            .connect
            .request(&printer.name, command)
            .await
            .map_err(|error| ApiError::Upstream(error.to_string()))?;
        let crate::connect::CommandOutcome::Data(event) = outcome else {
            return Err(ApiError::NotFound("file has no preview".to_owned()));
        };
        let preview = event
            .data
            .as_ref()
            .and_then(|data| data.get("preview"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ApiError::NotFound("file has no preview".to_owned()))?;
        let image = base64::engine::general_purpose::STANDARD
            .decode(preview)
            .map_err(|_| ApiError::Upstream("printer returned invalid preview".to_owned()))?;
        if !image.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(ApiError::Upstream(
                "printer returned invalid preview".to_owned(),
            ));
        }
        return Ok(("image/png".to_owned(), image.into()));
    }
    let client = client(state, &printer);
    let storage = resolve_storage(&client, storage).await?;
    let file = client.file_info(&storage, &segments).await?;
    let no_preview = || ApiError::NotFound("file has no preview".to_owned());
    let link = file.thumbnail_ref().ok_or_else(no_preview)?;
    match client.thumbnail(link).await {
        Ok(image) => Ok(image),
        Err(crate::prusalink::PrusaError::Decode(_)) => Err(no_preview()),
        Err(e) => Err(e.into()),
    }
}

/// What a `HEAD` on the file says: read-only and currently being printed.
pub async fn file_state(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    storage: &str,
    path: &str,
) -> Result<FileState, ApiError> {
    caller.require(FILE_STATE_ROLE)?;
    let printer = find(state, printer).await?;
    let segments = file_segments(path)?;
    if state.store.is_connect(&printer.name).await? {
        if storage != "usb" {
            return Err(ApiError::NotFound(
                "Connect printers only support usb storage".to_owned(),
            ));
        }
        let outcome = state
            .connect
            .request(
                &printer.name,
                crate::connect::wire::Command::SendFileInfo {
                    path: format!("/usb/{}", segments.join("/")),
                },
            )
            .await
            .map_err(|error| ApiError::Upstream(error.to_string()))?;
        let crate::connect::CommandOutcome::Data(event) = outcome else {
            return Err(ApiError::Upstream(
                "printer did not return file information".to_owned(),
            ));
        };
        let data = event.data.ok_or_else(|| {
            ApiError::Upstream("printer returned incomplete file information".to_owned())
        })?;
        let read_only = data
            .get("read_only")
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(|| ApiError::Upstream("printer did not report file access".to_owned()))?;
        let file_path = data
            .get("path")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ApiError::Upstream("printer did not report file path".to_owned()))?;
        let snapshot = state
            .connect
            .snapshot(&printer.name)
            .filter(|snapshot| snapshot.info.is_some() && snapshot.state.is_some())
            .ok_or_else(|| {
                ApiError::ServiceUnavailable("printer telemetry not received".to_owned())
            })?;
        let currently_printed = if snapshot.job.is_some() {
            snapshot
                .job_info
                .as_ref()
                .and_then(|info| info.path.as_deref())
                .ok_or_else(|| {
                    ApiError::ServiceUnavailable("job file information not received".to_owned())
                })?
                == file_path
        } else if matches!(
            snapshot.state,
            Some(
                crate::connect::wire::DeviceState::Idle
                    | crate::connect::wire::DeviceState::Ready
                    | crate::connect::wire::DeviceState::Finished
                    | crate::connect::wire::DeviceState::Stopped
            )
        ) {
            false
        } else {
            return Err(ApiError::ServiceUnavailable(
                "current job information not received".to_owned(),
            ));
        };
        return Ok(FileState {
            read_only,
            currently_printed,
        });
    }
    let client = client(state, &printer);
    let storage = resolve_storage(&client, storage).await?;
    let (read_only, currently_printed) = client.file_head(&storage, &segments).await?;
    Ok(FileState {
        read_only,
        currently_printed,
    })
}

/// Starts printing a file that is already on the printer.
pub async fn print_file(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    storage: &str,
    path: &str,
) -> Result<(), ApiError> {
    caller.require(PRINT_FILE_ROLE)?;
    let printer = find(state, printer).await?;
    let segments = file_segments(path)?;
    if state.store.is_connect(&printer.name).await? {
        if storage != "usb" {
            return Err(ApiError::NotFound(
                "Connect printers only support usb storage".to_owned(),
            ));
        }
        let path = format!("/usb/{}", segments.join("/"));
        return match state
            .connect
            .request(
                &printer.name,
                crate::connect::wire::Command::StartPrint { path },
            )
            .await
        {
            Ok(crate::connect::CommandOutcome::Data(_)) => Ok(()),
            Ok(crate::connect::CommandOutcome::Rejected(event))
            | Ok(crate::connect::CommandOutcome::Failed(event)) => {
                Err(ApiError::Conflict(event.reason.unwrap_or_else(|| {
                    "printer refused the command".to_owned()
                })))
            }
            Ok(crate::connect::CommandOutcome::Finished) => Err(ApiError::Upstream(
                "printer did not return job information".to_owned(),
            )),
            Err(crate::connect::CommandError::Timeout) => {
                Err(ApiError::GatewayTimeout("printer did not reply".to_owned()))
            }
            Err(error) => Err(ApiError::Upstream(error.to_string())),
        };
    }
    let client = client(state, &printer);
    let storage = resolve_storage(&client, storage).await?;
    Ok(client.print_file(&storage, &segments).await?)
}

pub async fn delete_file(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    storage: &str,
    path: &str,
    opts: DeleteOptions,
) -> Result<(), ApiError> {
    caller.require(DELETE_FILE_ROLE)?;
    let printer = find(state, printer).await?;
    let segments = file_segments(path)?;
    if state.store.is_connect(&printer.name).await? {
        if storage != "usb" {
            return Err(ApiError::NotFound(
                "Connect printers only support usb storage".to_owned(),
            ));
        }
        let mut pending = vec![(segments.join("/"), false, 0usize)];
        let mut visited = 0usize;
        while let Some((current, folder_done, depth)) = pending.pop() {
            visited += 1;
            if visited > 10_000 || depth > 32 {
                return Err(ApiError::BadRequest(
                    "printer directory tree exceeds deletion limits".to_owned(),
                ));
            }
            if !folder_done {
                let entry =
                    file_info(state, caller, &printer.name, storage, Some(&current)).await?;
                if entry.read_only {
                    return Err(ApiError::Conflict(
                        "printer reports the file is read-only".to_owned(),
                    ));
                }
                if entry.kind == FileKind::Folder {
                    let children = entry.children.ok_or_else(|| {
                        ApiError::Upstream("printer did not provide folder contents".to_owned())
                    })?;
                    if !opts.force && !children.is_empty() {
                        return Err(ApiError::Conflict("folder is not empty".to_owned()));
                    }
                    pending.push((current.clone(), true, depth));
                    for child in children.into_iter().rev() {
                        let name = file_segments(&child.name)?;
                        if name.len() != 1 {
                            return Err(ApiError::Upstream(
                                "printer returned an invalid file name".to_owned(),
                            ));
                        }
                        pending.push((format!("{current}/{}", name[0]), false, depth + 1));
                    }
                    continue;
                }
                if file_state(state, caller, &printer.name, storage, &current)
                    .await?
                    .currently_printed
                {
                    return Err(ApiError::Conflict(
                        "file is currently being printed".to_owned(),
                    ));
                }
            }
            let remote = format!("/usb/{current}");
            let command = if folder_done {
                crate::connect::wire::Command::DeleteFolder { path: remote }
            } else {
                crate::connect::wire::Command::DeleteFile { path: remote }
            };
            match state.connect.request(&printer.name, command).await {
                Ok(
                    crate::connect::CommandOutcome::Data(_)
                    | crate::connect::CommandOutcome::Finished,
                ) => {}
                Ok(
                    crate::connect::CommandOutcome::Rejected(event)
                    | crate::connect::CommandOutcome::Failed(event),
                ) => {
                    return Err(ApiError::Conflict(
                        event
                            .reason
                            .unwrap_or_else(|| "printer refused deletion".to_owned()),
                    ));
                }
                Err(error) => return Err(ApiError::Upstream(error.to_string())),
            }
        }
        return Ok(());
    }
    let client = client(state, &printer);
    let storage = resolve_storage(&client, storage).await?;
    Ok(client.delete_file(&storage, &segments, opts.force).await?)
}

struct StagedDownloadGuard {
    hub: std::sync::Arc<crate::connect::ConnectHub>,
    printer: String,
    hash: String,
}

impl Drop for StagedDownloadGuard {
    fn drop(&mut self) {
        self.hub
            .cancel_download_if_matches(&self.printer, &self.hash);
    }
}

/// A file being uploaded: its exact length and a body that yields that many bytes.
///
/// HTTP handlers hand over the request body as a stream, so large files are
/// never held in memory.
pub struct UploadBody {
    pub length: u64,
    pub body: axum::body::Body,
}

impl UploadBody {
    /// For callers that already hold the whole file (MCP enforces its own,
    /// smaller `mcp_max_upload_bytes` first).
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self {
            length: bytes.len() as u64,
            body: axum::body::Body::from(bytes),
        }
    }
}

pub(crate) fn too_large_message(max: u64) -> String {
    if max < 1024 * 1024 {
        format!("upload is larger than the {max} bytes limit")
    } else {
        format!("upload is larger than the {} MB limit", max / (1024 * 1024))
    }
}

pub async fn upload_file(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    storage: &str,
    path: &str,
    upload: UploadBody,
    opts: UploadOptions,
) -> Result<(), ApiError> {
    caller.require(UPLOAD_FILE_ROLE)?;
    let max = state.config.max_upload_bytes;
    if upload.length > max {
        return Err(ApiError::PayloadTooLarge(too_large_message(max)));
    }
    let printer = find(state, printer).await?;
    let segments = file_segments(path)?;
    if state.store.is_connect(&printer.name).await? {
        if storage != "usb" {
            return Err(ApiError::NotFound(
                "Connect printers only support usb storage".to_owned(),
            ));
        }
        let _reservation = state
            .connect
            .try_reserve_upload(&printer.name)
            .ok_or_else(|| ApiError::Conflict("printer transfer already in progress".to_owned()))?;
        let remote = format!("/usb/{}", segments.join("/"));
        if remote.split('/').any(|part| part == "..") {
            return Err(ApiError::BadRequest(
                "the file name must not contain `..` as a path component".to_owned(),
            ));
        }
        let staged = state
            .library
            .staging_file()
            .map_err(|_| ApiError::Internal("cannot stage upload".to_owned()))?;
        let file = staged
            .reopen()
            .map_err(|_| ApiError::Internal("cannot stage upload".to_owned()))?;
        let mut file = tokio::fs::File::from_std(file);
        let mut stream = upload.body.into_data_stream();
        let mut size = 0u64;
        let deadline = tokio::time::Instant::now() + state.config.upload_timeout;
        loop {
            let Some(chunk) = tokio::time::timeout_at(deadline, stream.next())
                .await
                .map_err(|_| ApiError::GatewayTimeout("upload body timed out".to_owned()))?
            else {
                break;
            };
            let chunk = chunk.map_err(|_| ApiError::BadRequest("incomplete upload".to_owned()))?;
            size = size
                .checked_add(chunk.len() as u64)
                .ok_or_else(|| ApiError::PayloadTooLarge(too_large_message(max)))?;
            if size > upload.length || size > max {
                return Err(ApiError::PayloadTooLarge(too_large_message(max)));
            }
            file.write_all(&chunk)
                .await
                .map_err(|_| ApiError::Internal("cannot stage upload".to_owned()))?;
        }
        if size != upload.length {
            return Err(ApiError::BadRequest("incomplete upload".to_owned()));
        }
        file.flush()
            .await
            .map_err(|_| ApiError::Internal("cannot stage upload".to_owned()))?;
        drop(file);
        if state.connect.is_downloading(&printer.name) {
            return Err(ApiError::Conflict(
                "printer transfer already in progress".to_owned(),
            ));
        }
        if opts.overwrite {
            let result = state
                .connect
                .request(
                    &printer.name,
                    crate::connect::wire::Command::DeleteFile {
                        path: remote.clone(),
                    },
                )
                .await
                .map_err(|error| ApiError::Upstream(error.to_string()))?;
            match &result {
                crate::connect::CommandOutcome::Data(_)
                | crate::connect::CommandOutcome::Finished => {}
                crate::connect::CommandOutcome::Rejected(event)
                    if event
                        .reason
                        .as_deref()
                        .is_some_and(|r| r.eq_ignore_ascii_case("File not found")) => {}
                crate::connect::CommandOutcome::Rejected(event)
                | crate::connect::CommandOutcome::Failed(event) => {
                    return Err(ApiError::Conflict(
                        event
                            .reason
                            .clone()
                            .unwrap_or_else(|| "printer refused overwrite".to_owned()),
                    ));
                }
            }
        }
        let mut random = [0u8; 12];
        getrandom::fill(&mut random)
            .map_err(|_| ApiError::Internal("cannot create transfer id".to_owned()))?;
        let hash: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let _guard = StagedDownloadGuard {
            hub: state.connect.clone(),
            printer: printer.name.clone(),
            hash: hash.clone(),
        };
        let completion = state
            .connect
            .start_download(
                &printer.name,
                &remote,
                staged.path().to_owned(),
                hash,
                0,
                state.connect.limits().download_timeout,
            )
            .await
            .map_err(|error| ApiError::Upstream(error.to_string()))?;
        let result = tokio::time::timeout(state.config.upload_timeout, completion).await;
        match result {
            Ok(Ok(true)) => {}
            Ok(_) => return Err(ApiError::Upstream("printer transfer failed".to_owned())),
            Err(_) => {
                return Err(ApiError::GatewayTimeout(
                    "printer transfer timed out".to_owned(),
                ));
            }
        }
        if opts.print {
            return print_file(state, caller, &printer.name, storage, path).await;
        }
        return Ok(());
    }
    let client = client(state, &printer);
    let storage = resolve_storage(&client, storage).await?;
    Ok(client
        .upload(
            &storage,
            &segments,
            upload.length,
            reqwest::Body::wrap_stream(upload.body.into_data_stream()),
            opts.overwrite,
            opts.print,
        )
        .await?)
}
