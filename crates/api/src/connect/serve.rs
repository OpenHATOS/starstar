//! Serving an inline file download: the printer asks for byte ranges over the
//! WebSocket and Starstar answers with `T` messages.
//!
//! The bytes come from a local file that the caller staged. One download runs
//! per printer at a time; the printer's own `file_id` identifies the transfer
//! in every `T` message. An empty payload tells the printer the transfer failed.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use axum::extract::ws::{Message, WebSocket};
use futures_util::SinkExt;
use futures_util::stream::SplitSink;

use super::ConnectHub;
use super::frame::{MAX_FILE_CHUNK, ServerMessage};
use super::wire::SegmentRequest;

/// Largest range the printer may ask for in one request.
pub const MAX_SEGMENT: u64 = 262_144;

/// A file being handed to one printer.
#[derive(Debug)]
pub struct Download {
    /// Path the printer writes the file to. Always under `/usb/`.
    pub printer_path: String,
    /// Local file the bytes come from.
    pub local: PathBuf,
    pub size: u64,
    /// Opaque, at most 28 characters, echoed in the first segment request.
    pub hash: String,
    pub team_id: u64,
    /// Learned from the first segment request.
    pub file_id: Option<u32>,
    /// The printer's transfer id, from the `TRANSFER_INFO` reply.
    pub transfer_id: Option<u32>,
    pub completion: Option<tokio::sync::oneshot::Sender<bool>>,
}

/// What a segment request resolved to.
pub(crate) struct DownloadMatch {
    pub local: PathBuf,
    pub size: u64,
}

/// Answers one segment request. Returns `false` when the socket is gone.
pub(super) async fn serve_segment(
    hub: &ConnectHub,
    printer: &str,
    tx: &mut SplitSink<WebSocket, Message>,
    request: &SegmentRequest,
) -> bool {
    let file_id = request.file_id;
    // A request that matches no active download, or one for the wrong printer,
    // fails the transfer the way the firmware expects: an empty `T` payload.
    let Some(matched) = hub.download_segment(printer, request) else {
        return send(tx, file_id, Vec::new()).await;
    };
    if request.end < request.start || request.end >= matched.size {
        return send(tx, file_id, Vec::new()).await;
    }
    let length = request.end - request.start + 1;
    if length > MAX_SEGMENT {
        return send(tx, file_id, Vec::new()).await;
    }
    let local = matched.local.clone();
    let start = request.start;
    let bytes = match tokio::task::spawn_blocking(move || read_range(&local, start, length)).await {
        Ok(Ok(bytes)) => bytes,
        _ => return send(tx, file_id, Vec::new()).await,
    };
    if bytes.len() as u64 != length {
        return send(tx, file_id, Vec::new()).await;
    }
    // The printer asks for 4096-byte messages; never send more in one frame.
    let chunk = (request.chunk as usize).clamp(1, MAX_FILE_CHUNK);
    for part in bytes.chunks(chunk) {
        if !send(tx, file_id, part.to_vec()).await {
            return false;
        }
    }
    true
}

async fn send(tx: &mut SplitSink<WebSocket, Message>, file_id: u32, bytes: Vec<u8>) -> bool {
    let message = ServerMessage::FileData { file_id, bytes };
    let Ok(encoded) = message.encode() else {
        // The only failure is an oversized chunk, which cannot happen here.
        return true;
    };
    tx.send(Message::Binary(encoded.into())).await.is_ok()
}

/// Reads `length` bytes at `start`. A short read is an error for the caller,
/// which then fails the transfer instead of writing a truncated file.
fn read_range(path: &Path, start: u64, length: u64) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = vec![0u8; length as usize];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}
