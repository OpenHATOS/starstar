mod support;

use std::path::Path;

use serde_json::json;
use support::*;

fn summary(id: i64, name: &str) -> serde_json::Value {
    json!({"id":id,"name":name,"latest_model_revision":1,"setups":1,"slices":1,"preview_file_id":null,"updated_at":1})
}

fn tree() -> serde_json::Value {
    json!({"id":7,"name":"widget","notes":null,"default_setup_id":null,"created_by":"test","created_at":1,"preview_file_id":null,"model_revisions":[{"id":11,"number":1,"note":null,"created_by":"test","created_at":1,"files":[]}],"setups":[{"id":12,"name":"default","default_profile":null,"behind_model":null,"revisions":[{"id":13,"number":1,"model_revision_id":11,"model_revision_number":1,"note":null,"created_by":"test","created_at":1,"project":null,"slices":[]}]}],"other_files":[]})
}

fn uploaded_file() -> serde_json::Value {
    json!({"id":42,"part_id":7,"model_revision_id":11,"setup_revision_id":null,"role":"slice","name":"out.bgcode","sha256":"abc","size":3,"meta":null,"parsed":false,"has_preview":false,"target":null,"superseded_by":null,"note":null,"uploaded_by":"test","uploaded_at":1})
}

/// A PrusaSlicer stand-in: answers the profile query, saves preset defaults,
/// and copies the repository cube's slice to the requested output.
fn fake_slicer(dir: &Path, fixture: &Path) -> std::path::PathBuf {
    let path = dir.join("prusa-slicer");
    let script = format!(
        r#"#!/bin/sh
query=""
save=""
out=""
prev=""
for arg in "$@"; do
  case "$arg" in
    --help) echo "PrusaSlicer fake"; exit 0 ;;
    --query-print-filament-profiles) query=1 ;;
    --save) save=1 ;;
    --output) out=1 ;;
  esac
  if [ "$prev" = "--save" ]; then saved="$arg"; fi
  if [ "$prev" = "--output" ]; then output="$arg"; fi
  prev="$arg"
done
if [ -n "$query" ]; then
  printf '%s' '{{"printer_profile":"Original Prusa MK4 Input Shaper 0.4 nozzle","print_profiles":[{{"name":"0.20mm SPEED @MK4IS 0.4","filament_profiles":["Prusament PLA @PGIS"]}}]}}'
  exit 0
fi
if [ -n "$save" ]; then
  printf 'default_print_profile = 0.20mm SPEED @MK4IS 0.4\ndefault_filament_profile = Prusament PLA @PGIS\n' > "$saved"
  exit 0
fi
if [ -n "$out" ]; then
  cp '{}' "$output"
  exit 0
fi
exit 0
"#,
        fixture.display()
    );
    std::fs::write(&path, script).expect("fake slicer");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("set permissions");
    }
    path
}

/// Counts the thumbnail blocks of the first binary G-code file in `data`.
fn thumbnail_blocks(data: &[u8]) -> usize {
    let Some(start) = data.windows(4).position(|w| w == b"GCDE") else {
        return 0;
    };
    let data = &data[start..];
    let checksums = u16::from_le_bytes([data[8], data[9]]) == 1;
    let mut pos = 10;
    let mut count = 0;
    while pos + 8 <= data.len() {
        let kind = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let compression = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
        let uncompressed = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap());
        pos += 8;
        let size = if compression == 0 {
            uncompressed as usize
        } else {
            let size = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
            pos += 4;
            size
        };
        pos += if kind == 5 { 6 } else { 2 } + size;
        if checksums {
            pos += 4;
        }
        if kind == 5 {
            count += 1;
        }
    }
    count
}

#[test]
fn slice_upload_calls_part_upload() {
    let f = FakeApi::start();
    let h = tempfile::tempdir().unwrap();
    f.set(
        "GET",
        "/api/parts?q=widget",
        Canned::json(200, vec![summary(7, "widget")]),
    );
    f.set("GET", "/api/parts/7", Canned::json(200, tree()));
    f.set(
        "POST",
        "/api/parts/7/files?name=out.bgcode&role=slice&setup=12",
        Canned::json(201, uploaded_file()),
    );
    // A PrusaSlicer profiles directory so the run needs no external setups.
    std::fs::create_dir_all(h.path().join("config/PrusaSlicer")).unwrap();

    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture = repo.join("prints/cube-12mm/cube-12mm.MK4S.bgcode");
    let slicer = fake_slicer(h.path(), &fixture);
    let model = repo.join("prints/cube-12mm/cube-12mm.stl");
    let output = h.path().join("out.bgcode");

    let mut c = cli(&f, h.path());
    c.env("STARSTAR_TOKEN", TOKEN)
        .arg("slice")
        .arg(&model)
        .args(["--printer", "mk4"])
        .args(["--upload", "widget"])
        .args(["--setup", "default"])
        .arg("--prusaslicer")
        .arg(&slicer)
        .arg("-o")
        .arg(&output);
    let o = run(&mut c);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout.contains("uploaded out.bgcode (ID 42)"),
        "{}",
        o.stdout
    );

    let requests = f.find(
        "POST",
        "/api/parts/7/files?name=out.bgcode&role=slice&setup=12",
    );
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].body.windows(4).any(|w| w == b"GCDE"),
        "uploaded body has no binary G-code"
    );
    assert!(
        thumbnail_blocks(&requests[0].body) > 0,
        "uploaded body has no thumbnail blocks"
    );
}

#[test]
fn slice_upload_needs_setup() {
    let f = FakeApi::start();
    let h = tempfile::tempdir().unwrap();
    let mut c = cli(&f, h.path());
    c.env("STARSTAR_TOKEN", TOKEN).args([
        "slice",
        "missing.stl",
        "--printer",
        "mk4",
        "--upload",
        "widget",
    ]);
    let o = run(&mut c);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("--upload needs --setup"), "{}", o.stderr);
    assert!(f.requests().is_empty());

    let mut c = cli(&f, h.path());
    c.env("STARSTAR_TOKEN", TOKEN).args([
        "slice",
        "missing.stl",
        "--printer",
        "mk4",
        "--setup",
        "default",
    ]);
    let o = run(&mut c);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("need --upload"), "{}", o.stderr);
    assert!(f.requests().is_empty());
}

#[test]
fn slice_profiles_rejects_upload_flags() {
    let f = FakeApi::start();
    let h = tempfile::tempdir().unwrap();
    let mut c = cli(&f, h.path());
    c.env("STARSTAR_TOKEN", TOKEN).args([
        "slice",
        "--upload",
        "widget",
        "--setup",
        "default",
        "profiles",
        "--printer",
        "mk4",
    ]);
    let o = run(&mut c);
    assert_eq!(o.code, 2);
    assert!(
        o.stderr.contains("cannot be used with `slice profiles`"),
        "{}",
        o.stderr
    );
    assert!(f.requests().is_empty());
}
