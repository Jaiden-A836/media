use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

#[derive(Parser)]
#[command(
    name = "media",
    version,
    about = "Play audio and video in the terminal"
)]
struct Cli {
    /// Media files to queue
    files: Vec<PathBuf>,
}

fn main() -> ExitCode {
    // Resolve the palette to what this terminal can show (256 or 16 colors, or none).
    forge_ui::theme::init_default();
    let cli = Cli::parse();
    match media::run(cli.files) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("media: {err}");
            ExitCode::FAILURE
        }
    }
}
