use std::{
    fs,
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, BorderType, List, ListState, Paragraph},
};
use tsig::audio::is_audio;

use super::{Action, theme};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

/// Directory browser listing folders and playable audio files.
pub struct Browser {
    dir: PathBuf,
    entries: Vec<Entry>,
    state: ListState,
}

impl Browser {
    pub fn new(dir: PathBuf) -> Self {
        let dir = dir.canonicalize().unwrap_or(dir);
        let entries = list(&dir);
        let state = ListState::default().with_selected((!entries.is_empty()).then_some(0));
        Self { dir, entries, state }
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Action> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => Some(Action::Back),
            KeyCode::Up | KeyCode::Char('k') => {
                self.state.select_previous();
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.state.select_next();
                None
            }
            KeyCode::Home | KeyCode::Char('g') => {
                self.state.select_first();
                None
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.state.select_last();
                None
            }
            KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
                    let from = self.dir.clone();
                    *self = Self::new(parent);
                    let index = self.entries.iter().position(|e| e.path == from);
                    self.state.select(index.or(self.state.selected()));
                }
                None
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                let entry = self.state.selected().and_then(|i| self.entries.get(i))?.clone();
                if entry.is_dir {
                    *self = Self::new(entry.path);
                    None
                } else {
                    Some(Action::Open(entry.path))
                }
            }
            _ => None,
        }
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect) {
        let [list_area, keys] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)])
            .areas(area.inner(ratatui::layout::Margin::new(2, 1)));

        let items: Vec<Line> = self
            .entries
            .iter()
            .map(|e| {
                if e.is_dir {
                    Line::from(vec![
                        Span::styled("▸ ", theme::dim()),
                        Span::styled(format!("{}/", e.name), theme::accent()),
                    ])
                } else {
                    Line::from(vec![
                        Span::styled("♪ ", theme::dim()),
                        Span::styled(e.name.as_str(), theme::text()),
                    ])
                }
            })
            .collect();

        let title = Line::from(Span::styled(format!(" {} ", self.dir.display()), theme::title()));
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::dim())
            .title(title);

        if items.is_empty() {
            frame.render_widget(
                Paragraph::new("no folders or audio files here")
                    .style(theme::dim())
                    .centered()
                    .block(block),
                list_area,
            );
        } else {
            let list = List::new(items)
                .block(block)
                .highlight_style(
                    ratatui::style::Style::new().bg(theme::FAINT).add_modifier(Modifier::BOLD),
                )
                .highlight_symbol("› ");
            frame.render_stateful_widget(list, list_area, &mut self.state);
        }

        frame.render_widget(
            Paragraph::new(theme::hints(&[
                ("↑↓", "move"),
                ("enter", "open"),
                ("←", "up"),
                ("esc", "back"),
            ]))
            .centered(),
            keys,
        );
    }
}

fn list(dir: &Path) -> Vec<Entry> {
    let mut entries: Vec<Entry> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let is_dir = path.is_dir();
            (!name.starts_with('.') && (is_dir || is_audio(&path))).then_some(Entry {
                name,
                path,
                is_dir,
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsig-{name}-{}", std::process::id()));
        fs::create_dir_all(dir.join("Albums")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        for name in ["b.mp3", "A.flac", "notes.txt"] {
            fs::write(dir.join(name), b"").unwrap();
        }
        dir
    }

    #[test]
    fn lists_folders_first_then_audio() {
        let dir = scratch("list");
        let names: Vec<_> = list(&dir).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Albums", "A.flac", "b.mp3"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn navigates_and_opens() {
        let dir = scratch("nav");
        let mut browser = Browser::new(dir.clone());
        let press = |b: &mut Browser, code| b.key(KeyEvent::new(code, KeyModifiers::NONE));
        assert!(press(&mut browser, KeyCode::Enter).is_none());
        assert!(browser.dir.ends_with("Albums"));
        press(&mut browser, KeyCode::Left);
        assert_eq!(browser.state.selected(), Some(0));
        press(&mut browser, KeyCode::Down);
        assert!(
            matches!(press(&mut browser, KeyCode::Enter), Some(Action::Open(p)) if p.ends_with("A.flac"))
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
