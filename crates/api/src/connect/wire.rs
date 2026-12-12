//! Serde types for the messages of the printer-initiated protocol.
//!
//! They mirror `docs/printer-connect/openapi.yaml` and stay separate from the
//! `starstar_shared` types the rest of the API uses. Unknown keys are kept in
//! `extra` maps so a newer firmware does not lose data and fixtures
//! round-trip exactly.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A string that never appears in `Debug` output.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Distinguishes a missing key (`None`) from an explicit `null` (`Some(None)`).
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn deserialize<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
    where
        T: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Option::<T>::deserialize(d).map(Some)
    }

    pub fn serialize<T, S>(value: &Option<Option<T>>, s: S) -> Result<S::Ok, S::Error>
    where
        T: Serialize,
        S: Serializer,
    {
        match value {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }
}

/// Device state, as reported in telemetry and events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeviceState {
    Idle,
    Printing,
    Paused,
    Finished,
    Stopped,
    Ready,
    Error,
    Busy,
    Attention,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MachineReason {
    TransferInProgress,
    FileExists,
    StorageFailure,
    NotReady,
    NetworkFailure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FileType {
    PrintFile,
    Firmware,
    File,
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolType {
    FffPrintHead,
    FffFeederSlot,
}

// ---------------------------------------------------------------------------
// Printer -> server
// ---------------------------------------------------------------------------

/// Body of `POST /p/register`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct RegisterRequest {
    pub sn: String,
    pub fingerprint: String,
    pub printer_type: String,
    pub firmware: String,
}

/// Telemetry. Full telemetry adds temperatures, speed, flow, axes and
/// `tools`; reduced telemetry carries only the transfer, job, command and
/// dialog groups and `state`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Telemetry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_transferred: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_time_remaining: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_progress: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_printing: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_remaining: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filament_change_in: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_bed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_bed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_z: Option<f64>,
    /// Keyed by tool id; `null` means the tool is disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<BTreeMap<String, Option<TelemetryTool>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog_id: Option<u32>,
    pub state: DeviceState,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct TelemetryTool {
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToolType>,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_temp: Option<f64>,
    /// `Some(None)` is an explicit `null`: the target is 0.
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub nozzle_target_temp: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heatbreak_fan_rpm: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_fan_rpm: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feeder: Option<TelemetryFeeder>,
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub consumed_weight: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub odometer_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub odometer_e: Option<i64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct TelemetryFeeder {
    pub mmu_progress_code: i64,
    /// Absent when the MMU is idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmu_command_in_progress: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventKind {
    Info,
    Accepted,
    Rejected,
    JobInfo,
    FileInfo,
    TransferInfo,
    Finished,
    Failed,
    TransferStopped,
    TransferAborted,
    TransferFinished,
    FileChanged,
    CancelableChanged,
    StateChanged,
    /// An event type this version does not know.
    #[serde(other)]
    Unknown,
}

/// An event. Keys appear only when the printer sets them.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Event {
    pub event: EventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_reason: Option<MachineReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<DeviceState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_id: Option<u32>,
}

impl Event {
    /// The `data` of an `INFO` event, parsed. `None` for any other event.
    pub fn info(&self) -> Option<Result<InfoData, serde_json::Error>> {
        if self.event != EventKind::Info {
            return None;
        }
        let data = self.data.clone().unwrap_or(Value::Null);
        Some(serde_json::from_value(data))
    }

    /// The `data` of a `JOB_INFO` event, parsed. `None` for any other event.
    pub fn job_info(&self) -> Option<Result<JobInfo, serde_json::Error>> {
        if self.event != EventKind::JobInfo {
            return None;
        }
        let data = self.data.clone().unwrap_or(Value::Null);
        Some(serde_json::from_value(data))
    }
}

/// The `data` of a `JOB_INFO` event: the file of the current job.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct JobInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m_timestamp: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_cmd_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct InfoData {
    pub firmware: String,
    pub printer_type: String,
    pub sn: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appendix: Option<bool>,
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_paused: Option<bool>,
    /// The printer's PrusaLink password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    pub storages: Vec<Storage>,
    pub network_info: NetworkInfo,
    /// Merge semantics: `null` removes a tool, a missing key keeps it.
    pub tools: BTreeMap<String, Option<InfoTool>>,
    pub tool_count: u32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Storage {
    pub mountpoint: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_space: Option<u64>,
    #[serde(default)]
    pub is_sfn: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct NetworkInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_mac: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_ipv4: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_ssid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_mac: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_ipv4: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct InfoTool {
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToolType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features: Option<ToolFeatures>,
    /// `Some(None)` is an explicit `null`: the feeder reported earlier is gone.
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub feeder: Option<Option<Value>>,
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub material_package_instance: Option<Option<Value>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct ToolFeatures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_hardened: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_high_flow: Option<bool>,
}

/// The printer asking for the next slice of a file being downloaded.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct SegmentRequest {
    pub transfer: String,
    /// Present only on the first request of a download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_id: Option<u32>,
    pub chunk: u32,
    pub file_id: u32,
    /// Inclusive byte offsets.
    pub start: u64,
    pub end: u64,
}

// ---------------------------------------------------------------------------
// Server -> printer
// ---------------------------------------------------------------------------

/// A `J` command. Serializes as `{"command":"X","kwargs":{...}}`; commands
/// without arguments have no `kwargs`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(
    tag = "command",
    content = "kwargs",
    rename_all = "SCREAMING_SNAKE_CASE"
)]
pub enum Command {
    SendInfo,
    SendJobInfo {
        job_id: u32,
    },
    SendFileInfo {
        path: String,
    },
    SendTransferInfo,
    SendStateInfo,
    PausePrint,
    ResumePrint,
    StopPrint,
    StartPrint {
        path: String,
    },
    SetPrinterReady,
    CancelPrinterReady,
    SetIdle,
    DeleteFile {
        path: String,
    },
    DeleteFolder {
        path: String,
    },
    CreateFolder {
        path: String,
    },
    #[serde(alias = "START_CONNECT_DOWNLOAD")]
    StartInlineDownload {
        path: String,
        orig_size: u64,
        team_id: u64,
        hash: String,
    },
    StopTransfer,
    SetToken {
        token: String,
    },
    DialogAction {
        dialog_id: u32,
        button: String,
    },
    SetValue(SetValue),
    CancelObject {
        id: u32,
    },
    UncancelObject {
        id: u32,
    },
    #[serde(alias = "RESET")]
    ResetPrinter,
}

impl Command {
    /// The event that completes this command, if it has a reply. `FINISHED` is
    /// handled separately: every command that replies may also finish.
    pub fn reply_kind(&self) -> Option<EventKind> {
        match self {
            Self::SendInfo => Some(EventKind::Info),
            Self::SendJobInfo { .. } | Self::StartPrint { .. } => Some(EventKind::JobInfo),
            Self::SendFileInfo { .. } => Some(EventKind::FileInfo),
            Self::SendTransferInfo | Self::StartInlineDownload { .. } => {
                Some(EventKind::TransferInfo)
            }
            Self::SendStateInfo | Self::SetPrinterReady => Some(EventKind::StateChanged),
            Self::DeleteFile { .. } | Self::DeleteFolder { .. } | Self::CreateFolder { .. } => {
                Some(EventKind::FileChanged)
            }
            Self::CancelObject { .. } | Self::UncancelObject { .. } => {
                Some(EventKind::CancelableChanged)
            }
            Self::PausePrint
            | Self::ResumePrint
            | Self::StopPrint
            | Self::CancelPrinterReady
            | Self::SetIdle
            | Self::StopTransfer
            | Self::SetToken { .. }
            | Self::DialogAction { .. }
            | Self::SetValue(_) => Some(EventKind::Finished),
            // No reply at all.
            Self::ResetPrinter => None,
        }
    }
}

/// Arguments of `SET_VALUE`: exactly one key is set per command.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct SetValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(
        default,
        rename = "tools.0.high_flow",
        skip_serializing_if = "Option::is_none"
    )]
    pub high_flow: Option<bool>,
    #[serde(
        default,
        rename = "tools.0.hardened",
        skip_serializing_if = "Option::is_none"
    )]
    pub hardened: Option<bool>,
    #[serde(
        default,
        rename = "tools.0.nozzle_diameter",
        skip_serializing_if = "Option::is_none"
    )]
    pub nozzle_diameter: Option<f64>,
}
