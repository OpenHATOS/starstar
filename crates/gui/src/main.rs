use std::{path::PathBuf, process::ExitCode};

use clap::Parser;

#[derive(Parser)]
#[command(
    version,
    about = "Open an STL or STEP model in the Starstar desktop preview"
)]
struct Args {
    /// Path to the model (.stl, .step, or .stp)
    model: PathBuf,
}

fn main() -> ExitCode {
    match starstar_gui::preview(&Args::parse().model) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
