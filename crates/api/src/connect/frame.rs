//! Message layout on the WebSocket.
//!
//! Server to printer: `type (1 byte) + id (8 hex digits) + payload`, where
//! `J` carries a JSON [`Command`], `G` carries G-code and `T` carries file
//! bytes for the transfer whose `file_id` is the id. Printer to server: one
//! JSON object per message, told apart by its keys.

use serde_json::Value;

use super::wire::{Command, Event, SegmentRequest, Telemetry};

/// Length of `type + id`.
pub const HEADER_LEN: usize = 9;
/// Largest payload of a `J` or `G` message. The printer holds one command in a
/// 512-byte buffer and rejects anything longer.
pub const MAX_COMMAND_PAYLOAD: usize = 512;
/// Largest payload of a `T` message; matches the `chunk` the printer asks for.
pub const MAX_FILE_CHUNK: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("{kind} payload is {len} bytes, the limit is {max}")]
    PayloadTooLarge { kind: char, len: usize, max: usize },
    #[error("message is shorter than the {HEADER_LEN}-byte header")]
    TooShort,
    #[error("unknown message type {0:?}")]
    UnknownType(char),
    #[error("message id is not 8 hex digits")]
    BadId,
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("message is not a JSON object")]
    NotAnObject,
    #[error("payload is not valid UTF-8")]
    NotUtf8,
}

/// A message from Starstar to the printer.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerMessage {
    /// `J`: a JSON command with the id the printer echoes in its reply.
    Command { id: u32, command: Command },
    /// `G`: G-code text.
    Gcode { id: u32, text: String },
    /// `T`: file bytes; `file_id` comes from the printer's [`SegmentRequest`].
    FileData { file_id: u32, bytes: Vec<u8> },
}

impl ServerMessage {
    /// Encodes the message, enforcing the size limits.
    pub fn encode(&self) -> Result<Vec<u8>, FrameError> {
        let (kind, id, payload): (char, u32, Vec<u8>) = match self {
            Self::Command { id, command } => ('J', *id, serde_json::to_vec(command)?),
            Self::Gcode { id, text } => ('G', *id, text.as_bytes().to_vec()),
            Self::FileData { file_id, bytes } => ('T', *file_id, bytes.clone()),
        };
        let max = if kind == 'T' {
            MAX_FILE_CHUNK
        } else {
            MAX_COMMAND_PAYLOAD
        };
        if payload.len() > max {
            return Err(FrameError::PayloadTooLarge {
                kind,
                len: payload.len(),
                max,
            });
        }
        let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
        out.push(kind as u8);
        out.extend_from_slice(format!("{id:08x}").as_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Decodes a message as the printer would see it. Used by tests and
    /// simulators; the same limits apply as for [`ServerMessage::encode`].
    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() < HEADER_LEN {
            return Err(FrameError::TooShort);
        }
        let kind = bytes[0] as char;
        let id = std::str::from_utf8(&bytes[1..HEADER_LEN])
            .ok()
            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .ok_or(FrameError::BadId)?;
        let payload = &bytes[HEADER_LEN..];
        let max = match kind {
            'J' | 'G' => MAX_COMMAND_PAYLOAD,
            'T' => MAX_FILE_CHUNK,
            other => return Err(FrameError::UnknownType(other)),
        };
        if payload.len() > max {
            return Err(FrameError::PayloadTooLarge {
                kind,
                len: payload.len(),
                max,
            });
        }
        Ok(match kind {
            'J' => Self::Command {
                id,
                command: serde_json::from_slice(payload)?,
            },
            'G' => Self::Gcode {
                id,
                text: String::from_utf8(payload.to_vec()).map_err(|_| FrameError::NotUtf8)?,
            },
            _ => Self::FileData {
                file_id: id,
                bytes: payload.to_vec(),
            },
        })
    }
}

/// A message from the printer.
///
/// The variants mirror the decoded JSON; boxing them would obscure the
/// protocol and buy nothing here, where one message is handled at a time.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum PrinterMessage {
    Event(Event),
    Segment(SegmentRequest),
    Telemetry(Telemetry),
}

impl PrinterMessage {
    /// Decodes one complete (reassembled) text message. An `event` key makes it
    /// an event, a `transfer` key a segment request, anything else telemetry.
    pub fn decode(text: &str) -> Result<Self, FrameError> {
        let value: Value = serde_json::from_str(text)?;
        let Value::Object(map) = &value else {
            return Err(FrameError::NotAnObject);
        };
        Ok(if map.contains_key("event") {
            Self::Event(serde_json::from_value(value)?)
        } else if map.contains_key("transfer") {
            Self::Segment(serde_json::from_value(value)?)
        } else {
            Self::Telemetry(serde_json::from_value(value)?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(id: u32, command: Command) -> ServerMessage {
        ServerMessage::Command { id, command }
    }

    #[test]
    fn json_command_layout() {
        let bytes = cmd(0x2a, Command::SendInfo).encode().unwrap();
        assert_eq!(bytes, br#"J0000002a{"command":"SEND_INFO"}"#);
    }

    #[test]
    fn command_with_arguments_layout() {
        let bytes = cmd(
            1,
            Command::StartPrint {
                path: "/usb/cube.bgcode".into(),
            },
        )
        .encode()
        .unwrap();
        assert_eq!(
            bytes,
            br#"J00000001{"command":"START_PRINT","kwargs":{"path":"/usb/cube.bgcode"}}"#
        );
    }

    #[test]
    fn gcode_layout() {
        let msg = ServerMessage::Gcode {
            id: 0xabcdef12,
            text: "M117 Hello".into(),
        };
        assert_eq!(msg.encode().unwrap(), b"Gabcdef12M117 Hello");
    }

    #[test]
    fn file_data_layout_uses_the_file_id() {
        let msg = ServerMessage::FileData {
            file_id: 0xabcd0001,
            bytes: vec![0, 1, 2, 255],
        };
        let mut want = b"Tabcd0001".to_vec();
        want.extend_from_slice(&[0, 1, 2, 255]);
        assert_eq!(msg.encode().unwrap(), want);
    }

    #[test]
    fn command_and_gcode_limit_is_512_bytes() {
        let ok = ServerMessage::Gcode {
            id: 1,
            text: "a".repeat(MAX_COMMAND_PAYLOAD),
        };
        assert_eq!(ok.encode().unwrap().len(), HEADER_LEN + 512);
        let too_big = ServerMessage::Gcode {
            id: 1,
            text: "a".repeat(MAX_COMMAND_PAYLOAD + 1),
        };
        assert!(matches!(
            too_big.encode(),
            Err(FrameError::PayloadTooLarge {
                kind: 'G',
                len: 513,
                max: 512
            })
        ));
        let long_path = cmd(
            1,
            Command::DeleteFile {
                path: format!("/usb/{}", "x".repeat(600)),
            },
        );
        assert!(matches!(
            long_path.encode(),
            Err(FrameError::PayloadTooLarge { kind: 'J', .. })
        ));
    }

    #[test]
    fn file_chunk_limit_is_4096_bytes() {
        let ok = ServerMessage::FileData {
            file_id: 1,
            bytes: vec![7; MAX_FILE_CHUNK],
        };
        assert_eq!(ok.encode().unwrap().len(), HEADER_LEN + 4096);
        let too_big = ServerMessage::FileData {
            file_id: 1,
            bytes: vec![7; MAX_FILE_CHUNK + 1],
        };
        assert!(matches!(
            too_big.encode(),
            Err(FrameError::PayloadTooLarge { kind: 'T', .. })
        ));
    }

    #[test]
    fn server_messages_round_trip() {
        for msg in [
            cmd(9, Command::PausePrint),
            cmd(
                10,
                Command::StartInlineDownload {
                    path: "/usb/a.bgcode".into(),
                    orig_size: 84213,
                    team_id: 1,
                    hash: "abc123".into(),
                },
            ),
            ServerMessage::Gcode {
                id: 11,
                text: "G28".into(),
            },
            ServerMessage::FileData {
                file_id: 0xffff_ffff,
                bytes: b"payload".to_vec(),
            },
        ] {
            assert_eq!(ServerMessage::decode(&msg.encode().unwrap()).unwrap(), msg);
        }
    }

    #[test]
    fn decode_rejects_bad_headers() {
        assert!(matches!(
            ServerMessage::decode(b"J0000"),
            Err(FrameError::TooShort)
        ));
        assert!(matches!(
            ServerMessage::decode(b"J0000000x{}"),
            Err(FrameError::BadId)
        ));
        assert!(matches!(
            ServerMessage::decode(b"X00000001{}"),
            Err(FrameError::UnknownType('X'))
        ));
    }

    #[test]
    fn printer_messages_are_told_apart_by_key() {
        let event = PrinterMessage::decode(r#"{"event":"ACCEPTED","command_id":5}"#).unwrap();
        assert!(matches!(event, PrinterMessage::Event(_)));
        let seg = PrinterMessage::decode(
            r#"{"transfer":"inline","chunk":4096,"file_id":7,"start":0,"end":9}"#,
        )
        .unwrap();
        assert!(matches!(seg, PrinterMessage::Segment(_)));
        let tel = PrinterMessage::decode(r#"{"state":"IDLE"}"#).unwrap();
        assert!(matches!(tel, PrinterMessage::Telemetry(_)));
    }

    #[test]
    fn printer_message_must_be_an_object() {
        assert!(matches!(
            PrinterMessage::decode("[1]"),
            Err(FrameError::NotAnObject)
        ));
        assert!(matches!(
            PrinterMessage::decode("{"),
            Err(FrameError::Json(_))
        ));
        // Telemetry without `state` is not valid.
        assert!(PrinterMessage::decode(r#"{"temp_bed":60.0}"#).is_err());
    }

    #[test]
    fn unknown_event_type_is_kept_as_unknown() {
        let msg = PrinterMessage::decode(r#"{"event":"SOMETHING_NEW"}"#).unwrap();
        let PrinterMessage::Event(e) = msg else {
            panic!("not an event")
        };
        assert_eq!(e.event, super::super::wire::EventKind::Unknown);
    }
}
