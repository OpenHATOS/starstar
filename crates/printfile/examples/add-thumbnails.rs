//! Renders and inserts G-code thumbnails from a model.
//!
//! Usage: `cargo run -p starstar-printfile --example add-thumbnails -- <model> <print file>`

use std::error::Error;
use std::fs;
use std::path::Path;

use starstar_printfile::{
    PrintFileKind, ascii, bgcode, detect, load_path, make_thumbnails, parse_color, parse_specs,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let model = args
        .next()
        .ok_or("usage: add-thumbnails <model> <print file>")?;
    let print_file = args
        .next()
        .ok_or("usage: add-thumbnails <model> <print file>")?;
    if args.next().is_some() {
        return Err("usage: add-thumbnails <model> <print file>".into());
    }

    let file = fs::read(&print_file)?;
    let kind = detect(&file).ok_or("not a .bgcode or ASCII .gcode file")?;
    let config = |key: &str| match kind {
        PrintFileKind::Bgcode => bgcode::config_value(&file, key),
        PrintFileKind::Gcode => ascii::config_value(&file, key),
    };
    let specs =
        parse_specs(&config("thumbnails").ok_or("the print file has no thumbnails setting")?)?;
    let color = config("filament_colour")
        .as_deref()
        .and_then(parse_color)
        .unwrap_or([237, 107, 33]);

    let mesh = load_path(Path::new(&model))?;
    let thumbnails = make_thumbnails(&mesh, &specs, color)?;
    let output = match kind {
        PrintFileKind::Bgcode => bgcode::insert_thumbnails(&file, &thumbnails)?,
        PrintFileKind::Gcode => ascii::insert_thumbnails(&file, &thumbnails)?,
    };
    fs::write(&print_file, output)?;
    println!(
        "{}: {} thumbnails",
        Path::new(&print_file).display(),
        thumbnails.len()
    );
    Ok(())
}
