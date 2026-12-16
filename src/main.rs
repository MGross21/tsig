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
    /// Listen to an input device instead of a file
    #[arg(long, conflicts_with = "file")]
    listen: bool,
    /// Input device to listen to: its id or any part of its name, as `tsig devices` lists them
    #[arg(long, value_name = "NAME")]
    device: Option<String>,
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
    /// List the input devices that can be listened to
    Devices,
}

fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Analyze { files, timeline }) => report::run(&files, timeline),
        Some(Command::Devices) => {
            let devices = tsig::audio::devices()?;
            let width = devices.iter().map(|d| d.id.len()).max().unwrap_or(0);
            for device in devices {
                let mark = if device.default { '*' } else { ' ' };
                println!("{mark} {:width$}  {}", device.id, device.name);
            }
            Ok(())
        }
        None => {
            let start = match (cli.file, cli.listen) {
                (Some(file), _) => tui::Start::File(file),
                (None, true) => tui::Start::Listen,
                (None, false) => tui::Start::Launcher,
            };
            tui::run(start, cli.device, cli.mute)
        }
    }
}
