//! Read-only printer telemetry: identity, status and storage.

use starstar_shared::{PrinterInfo, PrinterStatus, Role, StorageDevice};

use super::{client, find};
use crate::AppState;
use crate::auth::Caller;
use crate::error::ApiError;

pub const PRINTER_INFO_ROLE: Role = Role::Viewer;
pub const PRINTER_STATUS_ROLE: Role = Role::Viewer;
pub const PRINTER_STORAGE_ROLE: Role = Role::Viewer;

pub async fn printer_info(
    state: &AppState,
    caller: &Caller,
    printer: &str,
) -> Result<PrinterInfo, ApiError> {
    caller.require(PRINTER_INFO_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        if !state.connect.is_connected(&printer.name) {
            return Err(ApiError::ServiceUnavailable(
                "printer is disconnected".to_owned(),
            ));
        }
        let snapshot = state.connect.snapshot(&printer.name).ok_or_else(|| {
            ApiError::ServiceUnavailable("printer information not received".to_owned())
        })?;
        let info = snapshot.info.ok_or_else(|| {
            ApiError::ServiceUnavailable("printer information not received".to_owned())
        })?;
        let head = snapshot.tools.get("0");
        return Ok(PrinterInfo {
            name: printer.name,
            kind: printer.kind,
            firmware: info.firmware,
            api_version: None,
            hostname: info.network.hostname,
            serial: Some(info.sn),
            nozzle_diameter: head.and_then(|tool| tool.features.nozzle_diameter),
            mmu: head.and_then(|tool| tool.feeder.as_ref()).map(|_| true),
        });
    }
    let client = client(state, &printer);
    let (version, info) = tokio::try_join!(client.version(), client.info())?;

    Ok(PrinterInfo {
        name: printer.name,
        kind: printer.kind,
        firmware: version.firmware,
        api_version: Some(version.api),
        hostname: info.hostname,
        serial: info.serial,
        nozzle_diameter: info.nozzle_diameter,
        mmu: info.mmu,
    })
}

pub async fn printer_status(
    state: &AppState,
    caller: &Caller,
    printer: &str,
) -> Result<PrinterStatus, ApiError> {
    caller.require(PRINTER_STATUS_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        if !state.connect.is_connected(&printer.name) {
            return Err(ApiError::ServiceUnavailable(
                "printer is disconnected".to_owned(),
            ));
        }
        let snapshot = state
            .connect
            .snapshot(&printer.name)
            .filter(|snapshot| snapshot.info.is_some())
            .ok_or_else(|| {
                ApiError::ServiceUnavailable("printer information not received".to_owned())
            })?;
        let printer_state = snapshot.state.ok_or_else(|| {
            ApiError::ServiceUnavailable("printer telemetry not received".to_owned())
        })?;
        let head = snapshot.tools.get("0");
        return Ok(PrinterStatus {
            name: printer.name,
            state: connect_state(printer_state).to_owned(),
            nozzle_temp: head.and_then(|tool| tool.nozzle_temp),
            nozzle_target: head
                .and_then(|tool| tool.nozzle_target_temp)
                .map(|value| value as f64),
            bed_temp: snapshot.temp_bed,
            bed_target: snapshot.target_bed,
        });
    }
    let status = client(state, &printer).status().await?.printer;

    Ok(PrinterStatus {
        name: printer.name,
        state: status.state,
        nozzle_temp: status.temp_nozzle,
        nozzle_target: status.target_nozzle,
        bed_temp: status.temp_bed,
        bed_target: status.target_bed,
    })
}

pub(super) fn connect_state(state: crate::connect::wire::DeviceState) -> &'static str {
    use crate::connect::wire::DeviceState;
    match state {
        DeviceState::Idle => "IDLE",
        DeviceState::Printing => "PRINTING",
        DeviceState::Paused => "PAUSED",
        DeviceState::Finished => "FINISHED",
        DeviceState::Stopped => "STOPPED",
        DeviceState::Ready => "READY",
        DeviceState::Error => "ERROR",
        DeviceState::Busy => "BUSY",
        DeviceState::Attention => "ATTENTION",
        DeviceState::Unknown => "UNKNOWN",
    }
}

pub async fn printer_storage(
    state: &AppState,
    caller: &Caller,
    printer: &str,
) -> Result<Vec<StorageDevice>, ApiError> {
    caller.require(PRINTER_STORAGE_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        if !state.connect.is_connected(&printer.name) {
            return Err(ApiError::ServiceUnavailable(
                "printer is disconnected".to_owned(),
            ));
        }
        let info = state
            .connect
            .snapshot(&printer.name)
            .and_then(|snapshot| snapshot.info)
            .ok_or_else(|| {
                ApiError::ServiceUnavailable("printer information not received".to_owned())
            })?;
        return Ok(info
            .storages
            .into_iter()
            .map(|storage| StorageDevice {
                name: None,
                kind: storage.kind,
                path: storage.mountpoint,
                available: true,
                read_only: storage.read_only,
                free_space: storage.free_space,
                total_space: None,
            })
            .collect());
    }
    let list = client(state, &printer).storage().await?;

    Ok(list
        .storage_list
        .into_iter()
        .map(|s| StorageDevice {
            name: s.name,
            kind: s.kind,
            path: s.path,
            available: s.available,
            read_only: s.read_only,
            free_space: s.free_space,
            total_space: s.total_space,
        })
        .collect())
}
