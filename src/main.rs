mod report;
mod tui;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// Hear a song, read its time signature.
#[derive(Parser)]
#[command(version, about, args_conflicts_with_subcommands = true)]
struct Cli {
    /// Audio file to open straight away
    file: Option<PathBuf>,
    /// Keep time without opening an audio device
    #[arg(long)]
    mute: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Print the estimated time signature of each file without the interface
    Analyze {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Print every intermediate estimate as well
        #[arg(long)]
        timeline: bool,
    },
}

fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Analyze { files, timeline }) => report::run(&files, timeline),
        None => tui::run(cli.file, cli.mute),
    }
}
