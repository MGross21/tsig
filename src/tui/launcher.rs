use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};
use tui_big_text::{BigText, PixelSize};

use super::{Action, path, theme};

/// Start screen: drop a file onto the terminal, type a path, browse, or listen live.
#[derive(Default)]
pub struct Launcher {
    input: String,
    pub error: Option<String>,
}

impl Launcher {
    pub fn with_error(error: String) -> Self {
        Self { input: String::new(), error: Some(error) }
    }

    pub fn paste(&mut self, text: &str) -> Option<Action> {
        let path = path::parse(text)?;
        if path.is_file() {
            return Some(Action::Open(path));
        }
        self.input = path.display().to_string();
        None
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Action> {
        self.error = None;
        match key.code {
            KeyCode::Esc => Some(Action::Quit),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                Some(Action::Quit)
            }
            KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                Some(Action::Listen)
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.clear();
                None
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Tab => Some(Action::Browse(self.browse_root())),
            KeyCode::Backspace => {
                self.input.pop();
                None
            }
            KeyCode::Char(c) => {
                self.input.push(c);
                None
            }
            _ => None,
        }
    }

    fn submit(&mut self) -> Option<Action> {
        let path = path::parse(&self.input)?;
        if path.is_dir() { Some(Action::Browse(path)) } else { Some(Action::Open(path)) }
    }

    fn browse_root(&self) -> PathBuf {
        path::parse(&self.input)
            .map(|p| if p.is_dir() { p } else { p.parent().map(PathBuf::from).unwrap_or(p) })
            .filter(|p| p.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let [_, logo, tagline, _, field, status, _, keys, _] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(4),
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);

        let column = |r: Rect| r.centered_horizontally(Constraint::Max(64));

        let logo_text = BigText::builder()
            .pixel_size(PixelSize::Quadrant)
            .style(theme::accent())
            .lines(vec!["tsig".into()])
            .centered()
            .build();
        frame.render_widget(logo_text, logo);
        frame.render_widget(
            Paragraph::new("time signatures, by ear").style(theme::dim()).centered(),
            tagline,
        );

        let placeholder = self.input.is_empty();
        let content = if placeholder {
            Line::from(vec![
                Span::styled("▏", theme::accent()),
                Span::styled("drop an audio file here, or type a path", theme::dim()),
            ])
        } else {
            Line::from(vec![
                Span::styled(&self.input, theme::text()),
                Span::styled("▏", theme::accent()),
            ])
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(if placeholder { theme::dim() } else { theme::accent() });
        frame.render_widget(Paragraph::new(content).block(block), column(field));

        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(error.as_str())
                    .style(ratatui::style::Style::new().fg(theme::ERROR))
                    .centered(),
                column(status),
            );
        }

        frame.render_widget(
            Paragraph::new(theme::hints(&[
                ("enter", "open"),
                ("tab", "browse"),
                ("ctrl-l", "listen"),
                ("esc", "quit"),
            ]))
            .centered(),
            keys,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(launcher: &mut Launcher, code: KeyCode) -> Option<Action> {
        launcher.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn typing_then_enter_opens() {
        let mut launcher = Launcher::default();
        "/no/such.mp3"
            .chars()
            .for_each(|c| assert!(press(&mut launcher, KeyCode::Char(c)).is_none()));
        assert!(
            matches!(press(&mut launcher, KeyCode::Enter), Some(Action::Open(p)) if p.as_os_str() == "/no/such.mp3")
        );
    }

    #[test]
    fn dropping_an_existing_file_opens_it() {
        let mut launcher = Launcher::default();
        let file = std::env::current_exe().unwrap();
        let dropped = format!("'{}'", file.display());
        assert!(matches!(launcher.paste(&dropped), Some(Action::Open(p)) if p == file));
    }

    #[test]
    fn dropping_a_missing_file_fills_the_field() {
        let mut launcher = Launcher::default();
        assert!(launcher.paste("/missing/x.mp3").is_none());
        assert_eq!(launcher.input, "/missing/x.mp3");
    }

    #[test]
    fn ctrl_l_listens() {
        let mut launcher = Launcher::default();
        let key = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
        assert!(matches!(launcher.key(key), Some(Action::Listen)));
        assert!(launcher.input.is_empty());
    }

    #[test]
    fn directory_opens_browser() {
        let mut launcher =
            Launcher { input: std::env::temp_dir().display().to_string(), ..Default::default() };
        assert!(matches!(press(&mut launcher, KeyCode::Enter), Some(Action::Browse(_))));
    }
}
