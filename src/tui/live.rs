use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Margin, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use tsig::{
    analysis::{Analyzer, Snapshot},
    audio::{Input, InputError},
};

use super::{
    Action, ZOOM_LEVELS, reading, theme,
    waveform::{Envelope, Viewport, Waveform},
};

/// Share of the waveform behind the playhead; the rest shows predicted beats.
const ANCHOR: f32 = 0.8;
/// Input below this level, in dBFS, counts as silence.
const SILENCE_DB: f32 = -50.0;
/// Seconds of silence before the reading is held.
const HOLD_SECONDS: f32 = 3.0;
const LEVEL_FLOOR_DB: f32 = -60.0;
const LEVEL_FALL_DB_PER_SECOND: f32 = 30.0;

/// Follows an input device and reads the meter of whatever it hears.
pub struct Live {
    input: Input,
    envelope: Envelope,
    snapshots: Vec<Snapshot>,
    worker: Worker,
    buffer: Vec<f32>,
    /// Samples heard since the session started or was reset.
    heard: usize,
    paused: bool,
    zoom: usize,
    level: f32,
    silent: f32,
    /// Time the current silence began, once it has lasted long enough to hold the reading.
    held_at: Option<f32>,
}

struct Worker {
    audio: Sender<Vec<f32>>,
    snapshots: Receiver<Snapshot>,
}

impl Worker {
    fn spawn(sample_rate: u32) -> Self {
        let (audio, chunks) = mpsc::channel::<Vec<f32>>();
        let (tx, snapshots) = mpsc::channel();
        thread::spawn(move || {
            let mut analyzer = Analyzer::new(sample_rate);
            for chunk in chunks {
                for snapshot in analyzer.push(&chunk) {
                    if tx.send(snapshot).is_err() {
                        return;
                    }
                }
            }
        });
        Self { audio, snapshots }
    }
}

impl Live {
    pub fn open(device: Option<&str>) -> Result<Self, InputError> {
        let input = Input::open(device)?;
        let rate = input.sample_rate();
        Ok(Self {
            input,
            envelope: Envelope::live(rate),
            snapshots: Vec::new(),
            worker: Worker::spawn(rate),
            buffer: Vec::new(),
            heard: 0,
            paused: false,
            zoom: 2,
            level: LEVEL_FLOOR_DB,
            silent: 0.0,
            held_at: None,
        })
    }

    fn now(&self) -> f32 {
        self.heard as f32 / self.input.sample_rate() as f32
    }

    fn reset(&mut self) {
        let rate = self.input.sample_rate();
        self.worker = Worker::spawn(rate);
        self.envelope = Envelope::live(rate);
        self.snapshots.clear();
        self.heard = 0;
        self.silent = 0.0;
        self.held_at = None;
    }

    pub fn tick(&mut self) {
        self.buffer.clear();
        self.input.read(&mut self.buffer);
        if !self.paused && !self.buffer.is_empty() {
            let seconds = self.buffer.len() as f32 / self.input.sample_rate() as f32;
            let db = decibels(&self.buffer);
            self.level = db.max(self.level - LEVEL_FALL_DB_PER_SECOND * seconds);
            self.envelope.push(&self.buffer);
            self.heard += self.buffer.len();
            self.silent = if db < SILENCE_DB { self.silent + seconds } else { 0.0 };
            if self.silent == 0.0 {
                self.held_at = None;
            } else if self.held_at.is_none() && self.silent >= HOLD_SECONDS {
                self.held_at = Some(self.now() - self.silent);
            }
            let _ = self.worker.audio.send(self.buffer.clone());
        }
        self.snapshots.extend(self.worker.snapshots.try_iter());
    }

    /// The latest reading, frozen at the start of a long silence.
    fn current(&self) -> Option<&Snapshot> {
        let until = self.held_at.unwrap_or_else(|| self.now());
        let made = self.snapshots.partition_point(|s| s.time <= until);
        made.checked_sub(1).map(|i| &self.snapshots[i])
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Action> {
        match key.code {
            KeyCode::Char('q') => return Some(Action::Quit),
            KeyCode::Esc | KeyCode::Char('o') => return Some(Action::Back),
            KeyCode::Char(' ') => self.paused = !self.paused,
            KeyCode::Char('r') => self.reset(),
            KeyCode::Char('+' | '=') => self.zoom = self.zoom.saturating_sub(1),
            KeyCode::Char('-' | '_') => self.zoom = (self.zoom + 1).min(ZOOM_LEVELS.len() - 1),
            _ => {}
        }
        None
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let area = area.inner(Margin::new(3, 1));
        let [header, _, meter, _, top, wave, ticks, _, level, _, keys] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(9),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Fill(3),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);

        let now = self.now();
        let snapshot = self.current();
        let held = self.held_at.is_some();
        let viewport = Viewport { now, span: ZOOM_LEVELS[self.zoom], area: wave, anchor: ANCHOR };

        self.render_header(frame, header, snapshot, held);
        reading::meter(frame, meter, snapshot, now, held);
        frame.render_widget(
            Paragraph::new(Span::styled("▼", theme::text())),
            Rect { x: viewport.playhead(), width: 1, ..top },
        );
        frame.render_widget(
            Waveform { envelope: &self.envelope, viewport, past: theme::ACCENT },
            wave,
        );
        reading::ticks(
            frame,
            Viewport { area: ticks, ..viewport },
            snapshot.filter(|_| !held && !self.paused),
        );
        self.render_level(frame, level, now);
        frame.render_widget(
            Paragraph::new(theme::hints(&[
                ("space", if self.paused { "resume" } else { "pause" }),
                ("r", "reset"),
                ("+-", "zoom"),
                ("o", "open"),
                ("q", "quit"),
            ]))
            .centered(),
            keys,
        );
    }

    fn render_header(
        &self,
        frame: &mut Frame,
        area: Rect,
        snapshot: Option<&Snapshot>,
        held: bool,
    ) {
        let mut left = vec![
            Span::styled("tsig", theme::accent().add_modifier(Modifier::BOLD)),
            Span::styled("  ● ", Style::new().fg(theme::DOWNBEAT)),
            Span::styled(self.input.name(), theme::title()),
        ];
        let status = if self.input.has_failed() {
            Some(Span::styled("  input lost", Style::new().fg(theme::ERROR)))
        } else if self.paused {
            Some(Span::styled("  paused", theme::dim()))
        } else {
            held.then(|| Span::styled("  quiet", theme::dim()))
        };
        left.extend(status);
        frame.render_widget(Paragraph::new(Line::from(left)), area);
        frame.render_widget(Paragraph::new(reading::summary(snapshot, held)).right_aligned(), area);
    }

    fn render_level(&self, frame: &mut Frame, area: Rect, now: f32) {
        let elapsed = reading::clock(now);
        let label = format!("{:>3.0} dB", self.level);
        let width =
            area.width.saturating_sub(elapsed.len() as u16 + label.len() as u16 + 4) as usize;
        let filled = (level_fraction(self.level) * width as f32).round() as usize;
        let color = if self.level < SILENCE_DB { theme::PLAYED } else { theme::ACCENT };
        let line = Line::from(vec![
            Span::styled(elapsed, theme::text()),
            Span::raw("  "),
            Span::styled("━".repeat(filled), Style::new().fg(color)),
            Span::styled("─".repeat(width.saturating_sub(filled)), Style::new().fg(theme::FAINT)),
            Span::raw("  "),
            Span::styled(label, theme::dim()),
        ]);
        frame.render_widget(Paragraph::new(line), area);
    }
}

/// RMS level in dBFS, floored.
fn decibels(samples: &[f32]) -> f32 {
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    (10.0 * power.max(1e-12).log10()).max(LEVEL_FLOOR_DB)
}

fn level_fraction(db: f32) -> f32 {
    ((db - LEVEL_FLOOR_DB) / -LEVEL_FLOOR_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_level() {
        assert!((decibels(&[0.5, -0.5, 0.5, -0.5]) - -6.02).abs() < 0.01);
        assert_eq!(decibels(&[0.0; 64]), LEVEL_FLOOR_DB);
        assert_eq!(level_fraction(-30.0), 0.5);
        assert_eq!(level_fraction(3.0), 1.0);
    }

    #[test]
    fn streaming_matches_batch_analysis() {
        let rate = 22_050;
        let clicks: Vec<f32> = (0..rate * 16)
            .map(|i| {
                let beat = i % (rate / 2);
                let gain = if i % (rate * 2) < rate / 2 { 1.0 } else { 0.5 };
                if beat < 200 { gain * (beat as f32 * 0.3).sin() } else { 0.0 }
            })
            .collect();
        let worker = Worker::spawn(rate as u32);
        for chunk in clicks.chunks(rate / 60) {
            worker.audio.send(chunk.to_vec()).unwrap();
        }
        drop(worker.audio);
        let streamed: Vec<(f32, f32)> = worker.snapshots.iter().map(|s| (s.time, s.bpm)).collect();
        let batch: Vec<(f32, f32)> =
            tsig::analysis::analyze(&clicks, rate as u32).iter().map(|s| (s.time, s.bpm)).collect();
        assert!(!streamed.is_empty());
        assert_eq!(streamed, batch);
    }
}
