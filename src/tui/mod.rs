mod browser;
mod launcher;
mod live;
mod path;
mod player;
mod reading;
mod theme;
mod waveform;

use std::{
    io::stdout,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use color_eyre::Result;
use crossterm::{
    event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind},
    execute,
};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout},
    text::{Line, Span},
    widgets::Paragraph,
};
use tsig::audio::{LoadError, Track};

use browser::Browser;
use launcher::Launcher;
use live::Live;
use player::Player;
use waveform::Envelope;

const FRAME: Duration = Duration::from_millis(16);
const IDLE: Duration = Duration::from_millis(500);
const SPINNER: [&str; 8] = ["⣾", "⣽", "⣻", "⢿", "⡿", "⣟", "⣯", "⣷"];
/// Seconds of audio across the waveform at each zoom step.
const ZOOM_LEVELS: [f32; 5] = [3.0, 5.0, 8.0, 12.0, 20.0];

pub enum Action {
    Open(PathBuf),
    Browse(PathBuf),
    Listen,
    Back,
    Quit,
}

/// What the interface shows first.
pub enum Start {
    Launcher,
    File(PathBuf),
    Listen,
}

enum Screen {
    Launcher(Launcher),
    Browser(Browser),
    Loading(Loading),
    Player(Box<Player>),
    Live(Box<Live>),
}

struct Loading {
    name: String,
    started: Instant,
    result: Receiver<Result<(Track, Envelope), LoadError>>,
}

impl Loading {
    fn start(path: PathBuf) -> Self {
        let (tx, result) = mpsc::channel();
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into());
        thread::spawn(move || {
            let loaded = Track::load(&path).map(|track| {
                let envelope = Envelope::new(&track.mono, track.sample_rate);
                (track, envelope)
            });
            let _ = tx.send(loaded);
        });
        Self { name, started: Instant::now(), result }
    }
}

struct App {
    screen: Screen,
    mute: bool,
    device: Option<String>,
    quit: bool,
}

pub fn run(start: Start, device: Option<String>, mute: bool) -> Result<()> {
    let mut terminal = ratatui::init();
    execute!(stdout(), EnableBracketedPaste)?;
    let mut app = App { screen: Screen::Launcher(Launcher::default()), mute, device, quit: false };
    match start {
        Start::Launcher => {}
        Start::File(path) => app.apply(Action::Open(path)),
        Start::Listen => app.apply(Action::Listen),
    }
    let result = app.run(&mut terminal);
    execute!(stdout(), DisableBracketedPaste)?;
    ratatui::restore();
    result
}

impl App {
    fn run(mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        while !self.quit {
            self.tick();
            terminal.draw(|frame| self.render(frame))?;
            let timeout = match self.screen {
                Screen::Loading(_) | Screen::Player(_) | Screen::Live(_) => FRAME,
                _ => IDLE,
            };
            if event::poll(timeout)? {
                let action = self.handle(event::read()?);
                if let Some(action) = action {
                    self.apply(action);
                }
            }
        }
        Ok(())
    }

    fn tick(&mut self) {
        match &mut self.screen {
            Screen::Player(player) => player.tick(),
            Screen::Live(live) => live.tick(),
            Screen::Loading(loading) => match loading.result.try_recv() {
                Ok(Ok((track, envelope))) => {
                    self.screen =
                        Screen::Player(Box::new(Player::new(&track, envelope, self.mute)));
                }
                Ok(Err(error)) => {
                    self.screen = Screen::Launcher(Launcher::with_error(error.to_string()))
                }
                Err(_) => {}
            },
            _ => {}
        }
    }

    fn handle(&mut self, event: Event) -> Option<Action> {
        match (event, &mut self.screen) {
            (Event::Paste(text), Screen::Launcher(launcher)) => launcher.paste(&text),
            (Event::Paste(text), Screen::Player(_) | Screen::Live(_) | Screen::Browser(_)) => {
                path::parse(&text).filter(|p| p.is_file()).map(Action::Open)
            }
            (Event::Key(key), screen) if key.kind == KeyEventKind::Press => match screen {
                Screen::Launcher(launcher) => launcher.key(key),
                Screen::Browser(browser) => browser.key(key),
                Screen::Player(player) => player.key(key),
                Screen::Live(live) => live.key(key),
                Screen::Loading(_) => {
                    matches!(key.code, event::KeyCode::Esc).then_some(Action::Back)
                }
            },
            _ => None,
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Open(path) => self.screen = Screen::Loading(Loading::start(path)),
            Action::Browse(dir) => self.screen = Screen::Browser(Browser::new(dir)),
            Action::Listen => {
                self.screen = match Live::open(self.device.as_deref()) {
                    Ok(live) => Screen::Live(Box::new(live)),
                    Err(error) => {
                        Screen::Launcher(Launcher::with_error(format!("cannot listen: {error}")))
                    }
                }
            }
            Action::Back => self.screen = Screen::Launcher(Launcher::default()),
            Action::Quit => self.quit = true,
        }
    }

    fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        match &mut self.screen {
            Screen::Launcher(launcher) => launcher.render(frame, area),
            Screen::Browser(browser) => browser.render(frame, area),
            Screen::Player(player) => player.render(frame, area),
            Screen::Live(live) => live.render(frame, area),
            Screen::Loading(loading) => {
                let [_, middle, _] = Layout::vertical([
                    Constraint::Fill(1),
                    Constraint::Length(1),
                    Constraint::Fill(1),
                ])
                .areas(area);
                let spin =
                    SPINNER[(loading.started.elapsed().as_millis() / 80) as usize % SPINNER.len()];
                let line = Line::from(vec![
                    Span::styled(spin, theme::accent()),
                    Span::styled("  decoding ", theme::dim()),
                    Span::styled(loading.name.as_str(), theme::text()),
                ]);
                frame.render_widget(Paragraph::new(line).centered(), middle);
            }
        }
    }
}
