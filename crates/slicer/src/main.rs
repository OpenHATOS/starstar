#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args = match starstar_slicer::cli::parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    if let Err(e) = starstar_slicer::pipeline::run(&args) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }

    ExitCode::SUCCESS
}
