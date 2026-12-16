use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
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
    audio::{Playback, Track},
};

use super::{
    Action, ZOOM_LEVELS, reading, theme,
    waveform::{Envelope, Viewport, Waveform},
};

const SEEK_SECONDS: f32 = 5.0;
const CHUNK_SECONDS: f32 = 0.25;
const LEAD_SECONDS: f32 = 10.0;
const PACE: Duration = Duration::from_millis(20);

pub struct Player {
    name: String,
    envelope: Envelope,
    playback: Playback,
    snapshots: Vec<Snapshot>,
    analysis: Receiver<Snapshot>,
    /// Playhead in seconds (`f32` bits), shared so analysis stays only a little ahead of it.
    heard: Arc<AtomicU32>,
    zoom: usize,
}

impl Player {
    pub fn new(track: &Track, envelope: Envelope, mute: bool) -> Self {
        let (tx, analysis) = mpsc::channel();
        let heard = Arc::new(AtomicU32::new(0));
        let (mono, rate, playhead) = (track.mono.clone(), track.sample_rate, heard.clone());
        thread::spawn(move || {
            let mut analyzer = Analyzer::new(rate);
            let chunk = (rate as f32 * CHUNK_SECONDS) as usize;
            for (index, samples) in mono.chunks(chunk).enumerate() {
                let start = index as f32 * CHUNK_SECONDS;
                while start > f32::from_bits(playhead.load(Ordering::Relaxed)) + LEAD_SECONDS {
                    if Arc::strong_count(&playhead) == 1 {
                        return;
                    }
                    thread::sleep(PACE);
                }
                for snapshot in analyzer.push(samples) {
                    if tx.send(snapshot).is_err() {
                        return;
                    }
                }
            }
        });
        Self {
            name: track.name(),
            envelope,
            playback: Playback::new(track, mute),
            snapshots: Vec::new(),
            analysis,
            heard,
            zoom: 2,
        }
    }

    pub fn tick(&mut self) {
        self.heard.store(self.playback.position().to_bits(), Ordering::Relaxed);
        self.snapshots.extend(self.analysis.try_iter());
    }

    /// The latest estimate made from audio up to the playhead.
    fn current(&self) -> Option<&Snapshot> {
        let now = self.playback.position();
        let heard = self.snapshots.partition_point(|s| s.time <= now);
        heard.checked_sub(1).map(|i| &self.snapshots[i])
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Action> {
        let now = self.playback.position();
        match key.code {
            KeyCode::Char('q') => return Some(Action::Quit),
            KeyCode::Esc | KeyCode::Char('o') => return Some(Action::Back),
            KeyCode::Char(' ') => {
                if self.playback.is_finished() {
                    self.playback.seek(0.0);
                }
                self.playback.toggle();
            }
            KeyCode::Left | KeyCode::Char('h') => self.playback.seek(now - SEEK_SECONDS),
            KeyCode::Right | KeyCode::Char('l') => self.playback.seek(now + SEEK_SECONDS),
            KeyCode::Home | KeyCode::Char('0') => self.playback.seek(0.0),
            KeyCode::Char('+' | '=') => self.zoom = self.zoom.saturating_sub(1),
            KeyCode::Char('-' | '_') => self.zoom = (self.zoom + 1).min(ZOOM_LEVELS.len() - 1),
            _ => {}
        }
        None
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let area = area.inner(Margin::new(3, 1));
        let [header, _, meter, _, top, wave, ticks, _, progress, _, keys] = Layout::vertical([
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

        let now = self.playback.position();
        let snapshot = self.current();
        let viewport = Viewport { now, span: ZOOM_LEVELS[self.zoom], area: wave, anchor: 0.5 };

        self.render_header(frame, header, snapshot);
        reading::meter(frame, meter, snapshot, now, false);
        frame.render_widget(
            Paragraph::new(Span::styled("▼", theme::text())),
            Rect { x: viewport.playhead(), width: 1, ..top },
        );
        frame.render_widget(
            Waveform { envelope: &self.envelope, viewport, past: theme::PLAYED },
            wave,
        );
        reading::ticks(frame, Viewport { area: ticks, ..viewport }, snapshot);
        self.render_progress(frame, progress, now);
        frame.render_widget(
            Paragraph::new(theme::hints(&[
                ("space", if self.playback.is_paused() { "play" } else { "pause" }),
                ("←→", "seek"),
                ("+-", "zoom"),
                ("o", "open"),
                ("q", "quit"),
            ]))
            .centered(),
            keys,
        );
    }

    fn render_header(&self, frame: &mut Frame, area: Rect, snapshot: Option<&Snapshot>) {
        let mut left = vec![
            Span::styled("tsig", theme::accent().add_modifier(Modifier::BOLD)),
            Span::styled("  ", theme::dim()),
            Span::styled(self.name.as_str(), theme::title()),
        ];
        if self.playback.is_paused() {
            left.push(Span::styled("  paused", theme::dim()));
        }
        if !self.playback.has_output() {
            left.push(Span::styled("  muted", theme::dim()));
        }
        frame.render_widget(Paragraph::new(Line::from(left)), area);
        frame
            .render_widget(Paragraph::new(reading::summary(snapshot, false)).right_aligned(), area);
    }

    fn render_progress(&self, frame: &mut Frame, area: Rect, now: f32) {
        let total = self.playback.duration();
        let (elapsed, remaining) = (reading::clock(now), reading::clock(total));
        let width =
            area.width.saturating_sub(elapsed.len() as u16 + remaining.len() as u16 + 4) as usize;
        let played = ((now / total.max(1e-6)) * width as f32).round() as usize;
        let played = played.min(width.saturating_sub(1));
        let line = Line::from(vec![
            Span::styled(elapsed, theme::text()),
            Span::raw("  "),
            Span::styled("━".repeat(played), theme::accent()),
            Span::styled("●", theme::text()),
            Span::styled(
                "─".repeat(width.saturating_sub(played + 1)),
                Style::new().fg(theme::FAINT),
            ),
            Span::raw("  "),
            Span::styled(remaining, theme::dim()),
        ]);
        frame.render_widget(Paragraph::new(line), area);
    }
}
