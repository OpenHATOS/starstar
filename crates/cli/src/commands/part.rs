//! Parts library commands.
use std::path::Path;

use super::Ctx;
use crate::{
    args::PartCommand,
    confirm::confirm_here,
    endpoints::Endpoint,
    error::{CliError, CliResult},
    output::duration,
};
use reqwest::Method;
use serde_json::json;
use starstar_shared::{FileRole, ModelRevision, Part, PartFile, PartSummary, Setup, SetupRevision};

fn ep(method: Method, segments: &[&str]) -> Endpoint {
    Endpoint {
        method,
        segments: std::iter::once("api".to_owned())
            .chain(segments.iter().map(|s| (*s).to_owned()))
            .collect(),
        query: vec![],
    }
}
fn resolve(ctx: &Ctx, part: &str) -> CliResult<i64> {
    if let Some(id) = part.strip_prefix("id:") {
        return id
            .parse::<i64>()
            .map_err(|_| CliError::Usage(format!("invalid part ID {id:?}")));
    }
    let explicit_name = part.strip_prefix("name:");
    let name = explicit_name.unwrap_or(part);
    let numeric_id = if explicit_name.is_none()
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_digit())
    {
        Some(
            name.parse::<i64>()
                .map_err(|_| CliError::Usage(format!("invalid part ID {name:?}")))?,
        )
    } else {
        None
    };
    let mut e = ep(Method::GET, &["parts"]);
    e.query.push(("q", name.to_owned()));
    let matches: Vec<PartSummary> = ctx.client()?.get_json(&e)?;
    let matches: Vec<_> = matches
        .iter()
        .filter(|p| p.name.to_lowercase() == name.to_lowercase())
        .collect();
    if let Some(id) = numeric_id {
        if matches.iter().any(|p| p.id != id) {
            return Err(CliError::Usage(format!(
                "ambiguous part {part}: use id:{part} or name:{part}"
            )));
        }
        return Ok(id);
    }
    match matches.as_slice() {
        [p] => Ok(p.id),
        [] => Err(CliError::Usage(format!("part {name:?} not found"))),
        _ => Err(CliError::Usage(format!("part name {name:?} is ambiguous"))),
    }
}
fn tree(ctx: &Ctx, id: i64) -> CliResult<Part> {
    ctx.client()?
        .get_json(&ep(Method::GET, &["parts", &id.to_string()]))
}
fn role_name(role: FileRole) -> &'static str {
    match role {
        FileRole::Source => "source",
        FileRole::Render => "render",
        FileRole::Project3mf => "project_3mf",
        FileRole::Slice => "slice",
        FileRole::Other => "other",
    }
}
fn render_tree(p: &Part) -> String {
    let mut lines = vec![format!("{} (ID {})", p.name, p.id)];
    if let Some(notes) = &p.notes {
        lines.push(format!("notes: {notes}"));
    }
    for rev in &p.model_revisions {
        lines.push(format!("model revision {} (ID {})", rev.number, rev.id));
        for f in &rev.files {
            lines.push(format!("  {} {} ({})", f.id, f.name, role_name(f.role)));
        }
    }
    for setup in &p.setups {
        lines.push(format!(
            "setup {} (ID {}){}{}",
            setup.name,
            setup.id,
            if p.default_setup_id == Some(setup.id) {
                " [default]"
            } else {
                ""
            },
            setup
                .behind_model
                .as_ref()
                .map(|x| format!(" [behind: {x}]"))
                .unwrap_or_default()
        ));
        let newest = setup.revisions.iter().map(|r| r.number).max();
        for rev in &setup.revisions {
            lines.push(format!(
                "  revision {} (ID {}, model rev {})",
                rev.number, rev.id, rev.model_revision_number
            ));
            if let Some(f) = &rev.project {
                lines.push(format!("    project {} {}", f.id, f.name));
            }
            lines.push("    ID FAMILY NOZZLE PROFILE FILAMENT TIME".into());
            for f in &rev.slices {
                let t = f.target.as_ref();
                let family = t
                    .and_then(|x| x.family)
                    .map(|x| format!("{x:?}"))
                    .unwrap_or_else(|| "-".into());
                let nozzle = t
                    .and_then(|x| x.nozzle)
                    .map(|x| x.to_string())
                    .unwrap_or_else(|| "-".into());
                let profile = t.and_then(|x| x.profile.as_deref()).unwrap_or("-");
                let filament = f
                    .meta
                    .as_ref()
                    .and_then(|x| x.filament_type.as_deref())
                    .unwrap_or("-");
                let time = f
                    .meta
                    .as_ref()
                    .and_then(|x| x.estimated_print_time)
                    .map_or_else(|| "-".into(), duration);
                lines.push(format!(
                    "    {} {family} {nozzle} {profile} {filament} {time}{}{}",
                    f.id,
                    if Some(rev.number) != newest {
                        format!(" [from r{}]", rev.number)
                    } else {
                        String::new()
                    },
                    if f.superseded_by.is_some() {
                        " [replaced]"
                    } else {
                        ""
                    }
                ));
            }
        }
    }
    for f in &p.other_files {
        lines.push(format!("file {} {} ({})", f.id, f.name, role_name(f.role)));
    }
    lines.join("\n")
}
/// Options for attaching a file to a part.
pub(crate) struct UploadOpts {
    pub role: Option<String>,
    pub setup: Option<String>,
    pub setup_rev: Option<i32>,
    pub model_rev: Option<i32>,
    pub profile: Option<String>,
    pub replace: bool,
    pub name: Option<String>,
}

/// Uploads `local` to `part`, resolving roles and setup names first.
pub(crate) fn upload(
    ctx: &Ctx,
    part: &str,
    local: &Path,
    opts: UploadOpts,
) -> CliResult<(PartFile, bool)> {
    if !local.is_file() {
        return Err(CliError::Usage(format!(
            "{} is not a file",
            local.display()
        )));
    }
    let name = opts
        .name
        .or_else(|| {
            local
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
        })
        .ok_or_else(|| CliError::Usage("file has no usable name".into()))?;
    let role = match opts.role.as_deref() {
        Some("source") => Some(FileRole::Source),
        Some("render") => Some(FileRole::Render),
        Some("project_3mf") => Some(FileRole::Project3mf),
        Some("slice") => Some(FileRole::Slice),
        Some("other") => Some(FileRole::Other),
        Some(_) => None,
        None => FileRole::infer(&name),
    }
    .ok_or_else(|| CliError::Usage("file role required; use --role".into()))?;
    if matches!(role, FileRole::Project3mf | FileRole::Slice) && opts.setup.is_none() {
        return Err(CliError::Usage(".3mf and slices need --setup".into()));
    }
    if opts.setup_rev.is_some() && opts.setup.is_none() {
        return Err(CliError::Usage("--setup-rev needs --setup".into()));
    }
    let id = resolve(ctx, part)?;
    let mut e = ep(Method::POST, &["parts", &id.to_string(), "files"]);
    e.query.push(("name", name.clone()));
    e.query.push(("role", role_name(role).into()));
    if opts.setup.is_some() || opts.model_rev.is_some() {
        let p = tree(ctx, id)?;
        if let Some(n) = opts.model_rev {
            let r = p
                .model_revisions
                .iter()
                .find(|r| r.number == n)
                .ok_or_else(|| CliError::Usage(format!("model revision {n} not found")))?;
            e.query.push(("model_revision", r.id.to_string()));
        }
        if let Some(name) = opts.setup {
            let s = p
                .setups
                .iter()
                .find(|s| s.name.to_lowercase() == name.to_lowercase())
                .ok_or_else(|| CliError::Usage(format!("setup {name:?} not found")))?;
            if let Some(n) = opts.setup_rev {
                let r = s
                    .revisions
                    .iter()
                    .find(|r| r.number == n)
                    .ok_or_else(|| CliError::Usage("setup revision not found".into()))?;
                e.query.push(("setup_revision", r.id.to_string()));
            } else {
                e.query.push(("setup", s.id.to_string()));
            }
        }
    }
    if let Some(p) = opts.profile {
        e.query.push(("profile", p));
    }
    if opts.replace {
        e.query.push(("replace", "true".into()));
    }
    ctx.client()?.upload_json(&e, local)
}

/// Uploads `local` to `part` and reports the result on standard output.
pub(crate) fn upload_file(ctx: &Ctx, part: &str, local: &Path, opts: UploadOpts) -> CliResult<()> {
    let (file, created) = upload(ctx, part, local, opts)?;
    ctx.out
        .emit_value(&json!({"file":file,"created":created}), || {
            format!(
                "{} {} (ID {})",
                if created { "uploaded" } else { "existing" },
                file.name,
                file.id
            )
        });
    Ok(())
}

fn thumbnails(ctx: &Ctx, file_id: Option<i64>, part: Option<&str>, all: bool) -> CliResult<()> {
    let targets: Vec<(i64, Option<String>)> = match (file_id, part) {
        (Some(id), None) => vec![(id, None)],
        (None, Some(part)) if all => {
            let p = tree(ctx, resolve(ctx, part)?)?;
            p.setups
                .iter()
                .flat_map(|s| s.revisions.iter())
                .flat_map(|r| r.slices.iter())
                .filter(|f| f.superseded_by.is_none() && !f.has_preview)
                .map(|f| (f.id, Some(f.name.clone())))
                .collect()
        }
        (None, Some(_)) => return Err(CliError::Usage("--part needs --all".into())),
        _ => {
            return Err(CliError::Usage(
                "give a FILE_ID or --part with --all".into(),
            ));
        }
    };
    let mut results = Vec::new();
    for (id, name) in targets {
        let endpoint = ep(Method::POST, &["files", &id.to_string(), "thumbnails"]);
        match ctx
            .client()?
            .send_json::<_, PartFile>(&endpoint, &json!({}))
        {
            Ok(f) => {
                results.push(json!({"id":id,"name":f.name,"added":true}));
            }
            Err(CliError::Api {
                status: 409,
                message,
            }) => {
                results.push(json!({"id":id,"name":name,"added":false,"reason":message}));
            }
            Err(e) => return Err(e),
        }
    }
    ctx.out.emit_value(&results, || {
        if results.is_empty() {
            return "no slices need thumbnails".to_owned();
        }
        results
            .iter()
            .map(|r| {
                let id = r["id"].as_i64().unwrap_or_default();
                let name = r["name"].as_str().unwrap_or("");
                let label = if name.is_empty() {
                    format!("ID {id}")
                } else {
                    format!("{name} (ID {id})")
                };
                if r["added"].as_bool() == Some(true) {
                    format!("added thumbnails to {label}")
                } else {
                    format!(
                        "skipped {label}: {}",
                        r["reason"].as_str().unwrap_or("unknown reason")
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(())
}

pub fn run(ctx: &Ctx, command: PartCommand) -> CliResult<()> {
    match command {
        PartCommand::Ls { search, sort } => {
            let mut e = ep(Method::GET, &["parts"]);
            if let Some(q) = search {
                e.query.push(("q", q));
            }
            if let Some(s) = sort {
                e.query.push(("sort", s));
            }
            let parts: Vec<PartSummary> = ctx.client()?.get_json(&e)?;
            ctx.out.emit_value(&parts, || {
                let mut lines = vec![format!(
                    "{:<8} {:<30} {:<10} {:<8} {}",
                    "ID", "NAME", "MODEL REV", "SETUPS", "SLICES"
                )];
                for p in &parts {
                    lines.push(format!(
                        "{:<8} {:<30} {:<10} {:<8} {}",
                        p.id, p.name, p.latest_model_revision, p.setups, p.slices
                    ));
                }
                lines.join("\n")
            });
        }
        PartCommand::New { name, notes } => {
            let p: Part = ctx.client()?.send_json(
                &ep(Method::POST, &["parts"]),
                &json!({"name":name,"notes":notes}),
            )?;
            ctx.out.emit_value(&p, || render_tree(&p));
        }
        PartCommand::Info { part, all } => {
            let mut p = tree(ctx, resolve(ctx, &part)?)?;
            if !all {
                for setup in &mut p.setups {
                    for rev in &mut setup.revisions {
                        rev.slices.retain(|file| file.superseded_by.is_none());
                    }
                }
            }
            ctx.out.emit_value(&p, || render_tree(&p));
        }
        PartCommand::Rm { part, confirm } => {
            confirm_here(&format!("delete part {part}"), confirm.yes)?;
            let id = resolve(ctx, &part)?;
            ctx.client()?
                .send_empty(&ep(Method::DELETE, &["parts", &id.to_string()]), None)?;
            ctx.out.emit_value(&json!({"id":id,"action":"delete"}), || {
                format!("deleted part {id}")
            });
        }
        PartCommand::Rev { part, note, carry } => {
            let id = resolve(ctx, &part)?;
            let r: ModelRevision = ctx.client()?.send_json(
                &ep(Method::POST, &["parts", &id.to_string(), "revisions"]),
                &json!({"note":note,"carry":carry}),
            )?;
            ctx.out.emit_value(&r, || {
                format!("created model revision {} (ID {})", r.number, r.id)
            });
        }
        PartCommand::Setup { part, name } => {
            let id = resolve(ctx, &part)?;
            let s: Setup = ctx.client()?.send_json(
                &ep(Method::POST, &["parts", &id.to_string(), "setups"]),
                &json!({"name":name}),
            )?;
            ctx.out
                .emit_value(&s, || format!("created setup {} (ID {})", s.name, s.id));
        }
        PartCommand::SetupRev {
            part,
            setup,
            model_rev,
            note,
        } => {
            let p = tree(ctx, resolve(ctx, &part)?)?;
            let s = p
                .setups
                .iter()
                .find(|s| s.name.to_lowercase() == setup.to_lowercase())
                .ok_or_else(|| CliError::Usage(format!("setup {setup:?} not found")))?;
            let model = model_rev
                .map(|n| {
                    p.model_revisions
                        .iter()
                        .find(|r| r.number == n)
                        .map(|r| r.id)
                        .ok_or_else(|| CliError::Usage(format!("model revision {n} not found")))
                })
                .transpose()?;
            let r: SetupRevision = ctx.client()?.send_json(
                &ep(Method::POST, &["setups", &s.id.to_string(), "revisions"]),
                &json!({"model_revision":model,"note":note}),
            )?;
            ctx.out.emit_value(&r, || {
                format!("created setup revision {} (ID {})", r.number, r.id)
            });
        }
        PartCommand::Edit { part, name, notes } => {
            let id = resolve(ctx, &part)?;
            let mut body = serde_json::Map::new();
            if let Some(name) = name {
                body.insert("name".into(), json!(name));
            }
            if let Some(notes) = notes {
                body.insert("notes".into(), json!(notes));
            }
            let p: Part = ctx
                .client()?
                .send_json(&ep(Method::PATCH, &["parts", &id.to_string()]), &body)?;
            ctx.out.emit_value(&p, || render_tree(&p));
        }
        PartCommand::Label { file_id, profile } => {
            let f: PartFile = ctx.client()?.send_json(
                &ep(Method::PATCH, &["files", &file_id.to_string()]),
                &json!({"profile":if profile.is_empty() { None } else { Some(profile) }}),
            )?;
            ctx.out.emit_value(&f, || format!("updated file {}", f.id));
        }
        PartCommand::Thumbnails { file_id, part, all } => {
            thumbnails(ctx, file_id, part.as_deref(), all)?
        }
        PartCommand::Upload {
            part,
            local,
            role,
            setup,
            setup_rev,
            model_rev,
            profile,
            replace,
            name,
        } => upload_file(
            ctx,
            &part,
            &local,
            UploadOpts {
                role,
                setup,
                setup_rev,
                model_rev,
                profile,
                replace,
                name,
            },
        )?,
        PartCommand::Download { id, output, force } => {
            let client = ctx.client()?;
            let file: PartFile = client.get_json(&ep(Method::GET, &["files", &id.to_string()]))?;
            let path = match output {
                Some(p) => p,
                None => {
                    let p = std::path::Path::new(&file.name);
                    if p.components().count() != 1 || p.file_name().is_none() {
                        return Err(CliError::Usage(
                            "file name is not a safe local file name; use --output".into(),
                        ));
                    }
                    p.to_path_buf()
                }
            };
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::Path::new("."));
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            let bytes = client.download_to(
                &ep(Method::GET, &["files", &id.to_string(), "download"]),
                &mut temp,
            )?;
            if bytes != file.size {
                return Err(CliError::Other(format!(
                    "download size mismatch: expected {} bytes, received {bytes}",
                    file.size
                )));
            }
            if force {
                temp.persist(&path).map_err(|e| e.error)?;
            } else {
                temp.persist_noclobber(&path).map_err(|e| e.error)?;
            }
            ctx.out.emit_value(&json!({"id":id,"path":path}), || {
                format!("downloaded to {}", path.display())
            });
        }
    }
    Ok(())
}
