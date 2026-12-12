//! The running print job.

use starstar_shared::{Job, JobFile, Role};

use super::{client, find};
use crate::AppState;
use crate::auth::Caller;
use crate::error::ApiError;

pub const CURRENT_JOB_ROLE: Role = Role::Viewer;
pub const STOP_JOB_ROLE: Role = Role::Operator;
pub const PAUSE_JOB_ROLE: Role = Role::Operator;
pub const RESUME_JOB_ROLE: Role = Role::Operator;
pub const CONTINUE_JOB_ROLE: Role = Role::Operator;

/// The running job, or `None` when the printer is idle.
pub async fn current_job(
    state: &AppState,
    caller: &Caller,
    printer: &str,
) -> Result<Option<Job>, ApiError> {
    caller.require(CURRENT_JOB_ROLE)?;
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
        let Some(job) = snapshot.job else {
            return match snapshot.state {
                Some(
                    crate::connect::wire::DeviceState::Idle
                    | crate::connect::wire::DeviceState::Ready,
                ) => Ok(None),
                _ => Err(ApiError::ServiceUnavailable(
                    "current job information not received".to_owned(),
                )),
            };
        };
        let info = snapshot.job_info.ok_or_else(|| {
            ApiError::ServiceUnavailable("job file information not received".to_owned())
        })?;
        let path = info
            .path
            .ok_or_else(|| ApiError::ServiceUnavailable("job path not received".to_owned()))?;
        let name = path.rsplit('/').next().unwrap_or_default().to_owned();
        let state = snapshot
            .state
            .map(super::telemetry::connect_state)
            .unwrap_or("UNKNOWN")
            .to_owned();
        let progress = job
            .progress
            .ok_or_else(|| ApiError::ServiceUnavailable("job progress not received".to_owned()))?;
        let time_printing = job
            .time_printing
            .and_then(|time| u64::try_from(time).ok())
            .ok_or_else(|| ApiError::ServiceUnavailable("job duration not received".to_owned()))?;
        return Ok(Some(Job {
            id: job.job_id.into(),
            state,
            progress: progress.into(),
            time_remaining: job.time_remaining.and_then(|time| u64::try_from(time).ok()),
            time_printing,
            inaccurate_estimates: None,
            serial_print: false,
            file: Some(JobFile {
                name,
                display_name: info.display_name,
                path,
                display_path: None,
                size: info.size,
                modified: info.m_timestamp,
                meta: None,
            }),
        }));
    }
    Ok(client(state, &printer).job().await?.map(Job::from))
}

pub async fn stop_job(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    id: u64,
) -> Result<(), ApiError> {
    caller.require(STOP_JOB_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        return control_connect(
            state,
            &printer.name,
            id,
            crate::connect::wire::Command::StopPrint,
        )
        .await;
    }
    Ok(client(state, &printer).stop_job(id).await?)
}

pub async fn pause_job(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    id: u64,
) -> Result<(), ApiError> {
    caller.require(PAUSE_JOB_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        return control_connect(
            state,
            &printer.name,
            id,
            crate::connect::wire::Command::PausePrint,
        )
        .await;
    }
    Ok(client(state, &printer).pause_job(id).await?)
}

pub async fn resume_job(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    id: u64,
) -> Result<(), ApiError> {
    caller.require(RESUME_JOB_ROLE)?;
    let printer = find(state, printer).await?;
    if state.store.is_connect(&printer.name).await? {
        return control_connect(
            state,
            &printer.name,
            id,
            crate::connect::wire::Command::ResumePrint,
        )
        .await;
    }
    Ok(client(state, &printer).resume_job(id).await?)
}

async fn control_connect(
    state: &AppState,
    printer: &str,
    id: u64,
    command: crate::connect::wire::Command,
) -> Result<(), ApiError> {
    if !state.connect.is_connected(printer) {
        return Err(ApiError::ServiceUnavailable(
            "printer is disconnected".to_owned(),
        ));
    }
    let snapshot = state
        .connect
        .snapshot(printer)
        .filter(|snapshot| snapshot.info.is_some() && snapshot.state.is_some())
        .ok_or_else(|| ApiError::ServiceUnavailable("printer telemetry not received".to_owned()))?;
    if snapshot.job.as_ref().map(|job| u64::from(job.job_id)) != Some(id) {
        return Err(ApiError::NotFound(format!("no current job with id {id}")));
    }
    match state.connect.request_for_job(printer, id, command).await {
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
        Err(crate::connect::CommandError::DialogUnavailable) => Err(ApiError::Conflict(
            "the current printer dialog no longer offers Continue".to_owned(),
        )),
        Err(crate::connect::CommandError::TargetChanged) => Err(ApiError::Conflict(
            "the requested job is no longer current".to_owned(),
        )),
        Err(error) => Err(ApiError::Upstream(error.to_string())),
    }
}

pub async fn continue_job(
    state: &AppState,
    caller: &Caller,
    printer: &str,
    id: u64,
) -> Result<(), ApiError> {
    caller.require(CONTINUE_JOB_ROLE)?;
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
        if snapshot.job.as_ref().map(|job| u64::from(job.job_id)) != Some(id) {
            return Err(ApiError::NotFound(format!("no current job with id {id}")));
        }
        let dialog_id = snapshot
            .dialog_id
            .filter(|_| {
                snapshot
                    .dialog_buttons
                    .as_ref()
                    .is_some_and(|buttons| buttons.iter().any(|button| button == "Continue"))
            })
            .ok_or_else(|| {
                ApiError::Conflict("the current printer dialog does not offer Continue".to_owned())
            })?;
        return control_connect(
            state,
            &printer.name,
            id,
            crate::connect::wire::Command::DialogAction {
                dialog_id,
                button: "Continue".to_owned(),
            },
        )
        .await;
    }
    Ok(client(state, &printer).continue_job(id).await?)
}
