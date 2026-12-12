//! The latest known state of a pushed printer, built by merging messages.
//!
//! Merge rules:
//! * `INFO` replaces the identity fields (firmware, storages, network, ...).
//!   In `INFO.tools` a `null` removes a tool and a missing key keeps the
//!   stored value; inside a tool, only the keys present are updated.
//! * Telemetry always replaces the transfer, job, command and dialog groups:
//!   the printer sends them in full and reduced telemetry alike, and their
//!   absence means "none". Temperatures, speed, flow, axes and `tools` are
//!   sent only in full telemetry and are kept when absent, so reduced
//!   telemetry never clears them.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde_json::Value;

use super::wire::{
    DeviceState, Event, EventKind, InfoData, InfoTool, JobInfo, NetworkInfo, Secret, Storage,
    Telemetry, TelemetryTool, ToolFeatures, ToolType,
};

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    pub firmware: String,
    pub printer_type: String,
    pub sn: String,
    pub fingerprint: String,
    pub transfer_paused: bool,
    /// The printer's PrusaLink password, when it has one.
    pub api_key: Option<Secret>,
    pub storages: Vec<Storage>,
    pub network: NetworkInfo,
    pub tool_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolState {
    pub kind: Option<ToolType>,
    pub features: ToolFeatures,
    pub feeder: Option<Value>,
    pub material_package_instance: Option<Value>,
    pub active: Option<bool>,
    pub nozzle_temp: Option<f64>,
    /// 0 when the printer reports no target.
    pub nozzle_target_temp: Option<i64>,
    pub heatbreak_fan_rpm: Option<i64>,
    pub print_fan_rpm: Option<i64>,
    pub odometer_id: Option<i64>,
    pub odometer_e: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobState {
    pub job_id: u32,
    pub time_printing: Option<i64>,
    pub time_remaining: Option<i64>,
    pub filament_change_in: Option<i64>,
    pub progress: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransferState {
    pub transfer_id: u32,
    pub transferred: Option<u64>,
    pub time_remaining: Option<i64>,
    pub progress: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub info: Option<DeviceInfo>,
    pub state: Option<DeviceState>,
    pub tools: BTreeMap<String, ToolState>,
    pub job: Option<JobState>,
    /// The file of the current job, from `JOB_INFO`.
    pub job_info: Option<JobInfo>,
    pub transfer: Option<TransferState>,
    pub temp_bed: Option<f64>,
    pub target_bed: Option<f64>,
    pub speed: Option<i64>,
    pub flow: Option<i64>,
    pub axis_x: Option<f64>,
    pub axis_y: Option<f64>,
    pub axis_z: Option<f64>,
    /// Id of the background command that is running, if any.
    pub command_id: Option<u32>,
    pub dialog_id: Option<u32>,
    /// Buttons from the most recent state event for the current dialog.
    pub dialog_buttons: Option<Vec<String>>,
    pub last_seen: Option<SystemTime>,
}

impl Snapshot {
    /// Merges an `INFO` event's data.
    pub fn apply_info(&mut self, info: InfoData) {
        for (id, tool) in info.tools {
            match tool {
                None => {
                    self.tools.remove(&id);
                }
                Some(tool) => merge_info_tool(self.tools.entry(id).or_default(), tool),
            }
        }
        self.info = Some(DeviceInfo {
            firmware: info.firmware,
            printer_type: info.printer_type,
            sn: info.sn,
            fingerprint: info.fingerprint,
            transfer_paused: info.transfer_paused.unwrap_or(false),
            api_key: info.api_key,
            storages: info.storages,
            network: info.network_info,
            tool_count: info.tool_count,
        });
    }

    /// Merges a telemetry message.
    pub fn apply_telemetry(&mut self, t: Telemetry) {
        self.state = Some(t.state);
        self.transfer = t.transfer_id.map(|transfer_id| TransferState {
            transfer_id,
            transferred: t.transfer_transferred,
            time_remaining: t.transfer_time_remaining,
            progress: t.transfer_progress,
        });
        if self
            .job
            .as_ref()
            .is_some_and(|old| Some(old.job_id) != t.job_id)
        {
            self.job_info = None;
        }
        self.job = t.job_id.map(|job_id| JobState {
            job_id,
            time_printing: t.time_printing,
            time_remaining: t.time_remaining,
            filament_change_in: t.filament_change_in,
            progress: t.progress,
        });
        if self.job.is_none() {
            self.job_info = None;
        }
        self.command_id = t.command_id;
        if self.dialog_id != t.dialog_id {
            self.dialog_buttons = None;
        }
        self.dialog_id = t.dialog_id;

        keep(&mut self.temp_bed, t.temp_bed);
        keep(&mut self.target_bed, t.target_bed);
        keep(&mut self.speed, t.speed);
        keep(&mut self.flow, t.flow);
        keep(&mut self.axis_x, t.axis_x);
        keep(&mut self.axis_y, t.axis_y);
        keep(&mut self.axis_z, t.axis_z);

        for (id, tool) in t.tools.into_iter().flatten() {
            match tool {
                None => {
                    self.tools.remove(&id);
                }
                Some(tool) => merge_telemetry_tool(self.tools.entry(id).or_default(), tool),
            }
        }
    }

    /// Merges what any other event says about the device state, the job file
    /// and the transfer.
    pub fn apply_event(&mut self, event: &Event) {
        if let Some(state) = event.state {
            self.state = Some(state);
        }
        match event.event {
            EventKind::JobInfo => {
                if let Some(Ok(info)) = event.job_info() {
                    self.job_info = Some(info);
                }
            }
            EventKind::TransferInfo => {
                if let Some(transfer_id) = event.transfer_id {
                    let data = event.data.as_ref();
                    let field = |name: &str| data.and_then(|d| d.get(name));
                    self.transfer = Some(TransferState {
                        transfer_id,
                        transferred: field("transferred").and_then(serde_json::Value::as_u64),
                        time_remaining: field("time_remaining").and_then(serde_json::Value::as_i64),
                        progress: field("progress").and_then(serde_json::Value::as_f64),
                    });
                }
            }
            EventKind::StateChanged => {
                self.dialog_id = event.dialog_id;
                self.dialog_buttons = event.dialog_id.and_then(|_| {
                    event
                        .data
                        .as_ref()?
                        .get("buttons")?
                        .as_array()?
                        .iter()
                        .map(|button| button.as_str().map(str::to_owned))
                        .collect()
                });
            }
            EventKind::TransferFinished
            | EventKind::TransferStopped
            | EventKind::TransferAborted => {
                self.transfer = None;
            }
            _ => {}
        }
    }
}

fn keep<T>(slot: &mut Option<T>, new: Option<T>) {
    if new.is_some() {
        *slot = new;
    }
}

fn merge_info_tool(slot: &mut ToolState, tool: InfoTool) {
    keep(&mut slot.kind, tool.kind);
    if let Some(f) = tool.features {
        keep(&mut slot.features.nozzle_diameter, f.nozzle_diameter);
        keep(&mut slot.features.nozzle_hardened, f.nozzle_hardened);
        keep(&mut slot.features.nozzle_high_flow, f.nozzle_high_flow);
    }
    if let Some(feeder) = tool.feeder {
        slot.feeder = feeder;
    }
    if let Some(material) = tool.material_package_instance {
        slot.material_package_instance = material;
    }
}

fn merge_telemetry_tool(slot: &mut ToolState, tool: TelemetryTool) {
    keep(&mut slot.kind, tool.kind);
    slot.active = Some(tool.active);
    keep(&mut slot.nozzle_temp, tool.nozzle_temp);
    if let Some(target) = tool.nozzle_target_temp {
        slot.nozzle_target_temp = Some(target.unwrap_or(0));
    }
    keep(&mut slot.heatbreak_fan_rpm, tool.heatbreak_fan_rpm);
    keep(&mut slot.print_fan_rpm, tool.print_fan_rpm);
    keep(&mut slot.odometer_id, tool.odometer_id);
    keep(&mut slot.odometer_e, tool.odometer_e);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::wire::EventKind;

    fn info(json: &str) -> InfoData {
        serde_json::from_str(json).unwrap()
    }

    fn telemetry(json: &str) -> Telemetry {
        serde_json::from_str(json).unwrap()
    }

    const INFO_ONE_TOOL: &str = r#"{"firmware":"8.0.3+17111","printer_type":"1.4.0","sn":"CZPX1",
        "fingerprint":"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQR","api_key":"secret",
        "storages":[{"mountpoint":"/usb","type":"USB","read_only":false,"free_space":10,"is_sfn":true}],
        "network_info":{"lan_ipv4":"192.168.1.20","hostname":"mk4"},
        "tools":{"0":{"type":"FFF_PRINT_HEAD","features":{"nozzle_diameter":0.4,"nozzle_hardened":false,"nozzle_high_flow":false}}},
        "tool_count":1}"#;

    #[test]
    fn info_sets_identity_and_tools() {
        let mut s = Snapshot::default();
        s.apply_info(info(INFO_ONE_TOOL));
        let i = s.info.as_ref().unwrap();
        assert_eq!(i.sn, "CZPX1");
        assert_eq!(i.storages[0].free_space, Some(10));
        assert_eq!(i.api_key, Some(Secret("secret".into())));
        assert_eq!(s.tools["0"].features.nozzle_diameter, Some(0.4));
    }

    #[test]
    fn info_null_removes_a_tool() {
        let mut s = Snapshot::default();
        s.apply_info(info(INFO_ONE_TOOL));
        s.apply_info(info(
            r#"{"firmware":"x","printer_type":"1.4.0","sn":"CZPX1","fingerprint":"f","storages":[],
                "network_info":{},"tools":{"0":null},"tool_count":0}"#,
        ));
        assert!(s.tools.is_empty());
    }

    #[test]
    fn info_missing_key_keeps_the_tool_and_its_fields() {
        let mut s = Snapshot::default();
        s.apply_info(info(INFO_ONE_TOOL));
        // No "0" key at all, and a second tool with only a partial feature set.
        s.apply_info(info(
            r#"{"firmware":"x","printer_type":"1.4.0","sn":"CZPX1","fingerprint":"f","storages":[],
                "network_info":{},"tools":{"0.0":{"type":"FFF_FEEDER_SLOT"}},"tool_count":2}"#,
        ));
        assert_eq!(s.tools["0"].features.nozzle_diameter, Some(0.4));
        assert_eq!(s.tools["0.0"].kind, Some(ToolType::FffFeederSlot));
        // Within a tool, a missing feature keeps its value.
        s.apply_info(info(
            r#"{"firmware":"x","printer_type":"1.4.0","sn":"CZPX1","fingerprint":"f","storages":[],
                "network_info":{},"tools":{"0":{"features":{"nozzle_hardened":true}}},"tool_count":2}"#,
        ));
        assert_eq!(s.tools["0"].features.nozzle_diameter, Some(0.4));
        assert_eq!(s.tools["0"].features.nozzle_hardened, Some(true));
        assert_eq!(s.tools["0"].kind, Some(ToolType::FffPrintHead));
    }

    #[test]
    fn info_null_feeder_clears_only_the_feeder() {
        let mut s = Snapshot::default();
        s.apply_info(info(
            r#"{"firmware":"x","printer_type":"1.4.0","sn":"s","fingerprint":"f","storages":[],
                "network_info":{},"tool_count":1,
                "tools":{"0":{"type":"FFF_PRINT_HEAD","feeder":{"type":"MMU","slot_count":5}}}}"#,
        ));
        assert!(s.tools["0"].feeder.is_some());
        s.apply_info(info(
            r#"{"firmware":"x","printer_type":"1.4.0","sn":"s","fingerprint":"f","storages":[],
                "network_info":{},"tool_count":1,"tools":{"0":{"feeder":null}}}"#,
        ));
        assert!(s.tools["0"].feeder.is_none());
        assert_eq!(s.tools["0"].kind, Some(ToolType::FffPrintHead));
    }

    const FULL: &str = r#"{"job_id":12,"time_printing":340,"time_remaining":1800,"progress":15,
        "temp_bed":60.0,"target_bed":60.0,"speed":100,"flow":100,"axis_z":1.2,
        "tools":{"0":{"type":"FFF_PRINT_HEAD","active":true,"nozzle_temp":215.1,
        "nozzle_target_temp":215,"heatbreak_fan_rpm":5400,"print_fan_rpm":3200}},
        "state":"PRINTING"}"#;

    #[test]
    fn full_telemetry_sets_everything() {
        let mut s = Snapshot::default();
        s.apply_telemetry(telemetry(FULL));
        assert_eq!(s.state, Some(DeviceState::Printing));
        assert_eq!(s.temp_bed, Some(60.0));
        assert_eq!(s.job.as_ref().unwrap().progress, Some(15));
        let head = &s.tools["0"];
        assert_eq!(head.nozzle_temp, Some(215.1));
        assert_eq!(head.nozzle_target_temp, Some(215));
        assert_eq!(head.active, Some(true));
    }

    #[test]
    fn reduced_telemetry_keeps_temperatures_and_tools() {
        let mut s = Snapshot::default();
        s.apply_telemetry(telemetry(FULL));
        s.apply_telemetry(telemetry(
            r#"{"job_id":12,"time_printing":345,"progress":16,"state":"PRINTING"}"#,
        ));
        assert_eq!(s.temp_bed, Some(60.0));
        assert_eq!(s.target_bed, Some(60.0));
        assert_eq!(s.speed, Some(100));
        assert_eq!(s.axis_z, Some(1.2));
        assert_eq!(s.tools["0"].nozzle_temp, Some(215.1));
        // The job group is replaced.
        let job = s.job.as_ref().unwrap();
        assert_eq!(job.time_printing, Some(345));
        assert_eq!(job.time_remaining, None);
    }

    #[test]
    fn telemetry_without_job_ends_the_job() {
        let mut s = Snapshot::default();
        s.apply_telemetry(telemetry(FULL));
        s.apply_telemetry(telemetry(r#"{"state":"FINISHED"}"#));
        assert_eq!(s.job, None);
        assert_eq!(s.state, Some(DeviceState::Finished));
        assert_eq!(s.temp_bed, Some(60.0));
    }

    #[test]
    fn null_target_means_zero_and_missing_target_keeps_it() {
        let mut s = Snapshot::default();
        s.apply_telemetry(telemetry(FULL));
        s.apply_telemetry(telemetry(
            r#"{"tools":{"0":{"active":true,"nozzle_temp":150.0}},"state":"PRINTING"}"#,
        ));
        assert_eq!(s.tools["0"].nozzle_target_temp, Some(215));
        s.apply_telemetry(telemetry(
            r#"{"tools":{"0":{"active":true,"nozzle_temp":140.0,"nozzle_target_temp":null}},"state":"IDLE"}"#,
        ));
        assert_eq!(s.tools["0"].nozzle_target_temp, Some(0));
    }

    #[test]
    fn telemetry_null_tool_removes_it() {
        let mut s = Snapshot::default();
        s.apply_info(info(INFO_ONE_TOOL));
        s.apply_telemetry(telemetry(r#"{"tools":{"0":null},"state":"IDLE"}"#));
        assert!(s.tools.is_empty());
    }

    #[test]
    fn telemetry_keeps_info_features() {
        let mut s = Snapshot::default();
        s.apply_info(info(INFO_ONE_TOOL));
        s.apply_telemetry(telemetry(FULL));
        assert_eq!(s.tools["0"].features.nozzle_diameter, Some(0.4));
        assert_eq!(s.tools["0"].nozzle_temp, Some(215.1));
    }

    #[test]
    fn command_and_dialog_ids_follow_the_latest_telemetry() {
        let mut s = Snapshot::default();
        s.apply_telemetry(telemetry(
            r#"{"command_id":9,"dialog_id":3,"state":"ATTENTION"}"#,
        ));
        assert_eq!((s.command_id, s.dialog_id), (Some(9), Some(3)));
        s.apply_telemetry(telemetry(r#"{"state":"IDLE"}"#));
        assert_eq!((s.command_id, s.dialog_id), (None, None));
    }

    #[test]
    fn dialog_buttons_are_not_reused_for_a_different_dialog() {
        let mut snapshot = Snapshot::default();
        let event: Event = serde_json::from_str(
            r#"{"event":"STATE_CHANGED","dialog_id":3,"state":"ATTENTION","data":{"buttons":["Continue","Stop"]}}"#,
        ).unwrap();
        snapshot.apply_event(&event);
        assert_eq!(
            snapshot.dialog_buttons.as_deref(),
            Some(["Continue".to_owned(), "Stop".to_owned()].as_slice())
        );
        snapshot.apply_telemetry(telemetry(r#"{"dialog_id":3,"state":"ATTENTION"}"#));
        assert!(snapshot.dialog_buttons.is_some());
        snapshot.apply_telemetry(telemetry(r#"{"dialog_id":4,"state":"ATTENTION"}"#));
        assert!(snapshot.dialog_buttons.is_none());
    }

    #[test]
    fn event_state_updates_the_device_state() {
        let mut s = Snapshot::default();
        s.apply_event(&Event {
            event: EventKind::StateChanged,
            job_id: None,
            reason: None,
            machine_reason: None,
            data: None,
            dialog_id: None,
            state: Some(DeviceState::Busy),
            command_id: None,
            transfer_id: None,
        });
        assert_eq!(s.state, Some(DeviceState::Busy));
    }
}
