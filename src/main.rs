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
    let cli = Cli::parse();
    match media::run(cli.files) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("media: {err}");
            ExitCode::FAILURE
        }
    }
}
