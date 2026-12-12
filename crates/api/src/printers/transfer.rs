//! The file transfer to the printer that is in progress.

use starstar_shared::{Role, Transfer};

use super::{client, find};
use crate::AppState;
use crate::auth::Caller;
use crate::error::ApiError;

pub const CURRENT_TRANSFER_ROLE: Role = Role::Viewer;
pub const CANCEL_TRANSFER_ROLE: Role = Role::Operator;

/// The running transfer, or `None`. PrusaLink often omits the transfer's id,
/// so it is then taken from the status endpoint (the only extra call).
pub async fn current_transfer(
    state: &AppState,
    caller: &Caller,
    printer: &str,
) -> Result<Option<Transfer>, ApiError> {
    caller.require(CURRENT_TRANSFER_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        if !state.connect.is_connected(&printer.name) {
            return Err(ApiError::ServiceUnavailable(
                "printer is disconnected".to_owned(),
            ));
        }
        let outcome = state
            .connect
            .request(
                &printer.name,
                crate::connect::wire::Command::SendTransferInfo,
            )
            .await
            .map_err(|error| ApiError::Upstream(error.to_string()))?;
        let crate::connect::CommandOutcome::Data(event) = outcome else {
            return Err(ApiError::Upstream(
                "printer did not return transfer information".to_owned(),
            ));
        };
        let data = event.data.ok_or_else(|| {
            ApiError::Upstream("printer returned incomplete transfer information".to_owned())
        })?;
        let missing =
            || ApiError::Upstream("printer returned incomplete transfer information".to_owned());
        let kind = data
            .get("type")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(missing)?;
        if kind == "NO_TRANSFER" {
            return Ok(None);
        }
        let path = data
            .get("path")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(missing)?;
        let progress = data
            .get("progress")
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(missing)?;
        let transferred = data
            .get("transferred")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(missing)?;
        let time_transferring = data
            .get("time_transferring")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(missing)?;
        return Ok(Some(Transfer {
            id: event.transfer_id.map(u64::from),
            kind: kind.to_owned(),
            display_name: path.rsplit('/').next().unwrap_or_default().to_owned(),
            path: path.to_owned(),
            url: None,
            size: data.get("size").and_then(serde_json::Value::as_u64),
            progress,
            transferred,
            time_remaining: data
                .get("time_remaining")
                .and_then(serde_json::Value::as_u64),
            time_transferring,
            to_print: None,
        }));
    }
    let client = client(state, &printer);
    let Some(wire) = client.transfer().await? else {
        return Ok(None);
    };
    let mut transfer = Transfer::from(wire);
    if transfer.id.is_none() {
        transfer.id = client.status().await?.transfer.and_then(|t| t.id);
    }
    Ok(Some(transfer))
}

pub async fn cancel_transfer(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    id: u64,
) -> Result<(), ApiError> {
    caller.require(CANCEL_TRANSFER_ROLE)?;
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
            .filter(|snapshot| snapshot.info.is_some() && snapshot.state.is_some())
            .ok_or_else(|| {
                ApiError::ServiceUnavailable("printer telemetry not received".to_owned())
            })?;
        if snapshot
            .transfer
            .as_ref()
            .map(|transfer| u64::from(transfer.transfer_id))
            != Some(id)
        {
            return Err(ApiError::NotFound(format!(
                "no current transfer with id {id}"
            )));
        }
        return match state
            .connect
            .request_for_transfer(
                &printer.name,
                id,
                crate::connect::wire::Command::StopTransfer,
            )
            .await
        {
            Ok(crate::connect::CommandOutcome::Finished) => Ok(()),
            Ok(
                crate::connect::CommandOutcome::Rejected(event)
                | crate::connect::CommandOutcome::Failed(event),
            ) => {
                Err(ApiError::Conflict(event.reason.unwrap_or_else(|| {
                    "printer refused the command".to_owned()
                })))
            }
            Ok(crate::connect::CommandOutcome::Data(_)) => {
                Err(ApiError::Upstream("unexpected printer reply".to_owned()))
            }
            Err(crate::connect::CommandError::Timeout) => {
                Err(ApiError::GatewayTimeout("printer did not reply".to_owned()))
            }
            Err(crate::connect::CommandError::TargetChanged) => Err(ApiError::Conflict(
                "the requested transfer is no longer current".to_owned(),
            )),
            Err(error) => Err(ApiError::Upstream(error.to_string())),
        };
    }
    Ok(client(state, &printer).cancel_transfer(id).await?)
}
