use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{CommandFactory, Parser, error::ErrorKind};

#[derive(Parser)]
#[command(
    version,
    about = "Open an STL or STEP model in the Starstar desktop preview",
    after_help = "Pass a model path to open the preview. Run starstar-gui --skill for agent instructions."
)]
struct Args {
    /// Path to the model (.stl, .step, or .stp)
    #[arg(required_unless_present = "skill")]
    model: Option<PathBuf>,

    /// Print the Markdown skill with usage instructions for agents
    #[arg(long, exclusive = true)]
    skill: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    if args.skill {
        return match io::stdout().lock().write_all(include_bytes!("skill.md")) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Could not print the preview skill: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let Some(model) = args.model else {
        Args::command()
            .error(
                ErrorKind::MissingRequiredArgument,
                "A model path is required.",
            )
            .exit();
    };
    match starstar_gui::preview(&model) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
