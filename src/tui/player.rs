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
    analysis::{Analyzer, Snapshot, TimeSignature},
    audio::{Playback, Track},
};
use tui_big_text::{BigText, PixelSize};

use super::{
    Action, theme,
    waveform::{Envelope, Viewport, Waveform},
};

const SEEK_SECONDS: f32 = 5.0;
const ZOOM_LEVELS: [f32; 5] = [3.0, 5.0, 8.0, 12.0, 20.0];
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
        let viewport = Viewport { now, span: ZOOM_LEVELS[self.zoom], area: wave };

        self.render_header(frame, header, snapshot);
        self.render_meter(frame, meter, snapshot, now);
        frame.render_widget(
            Paragraph::new(Span::styled("▼", theme::text())),
            Rect { x: viewport.center(), width: 1, ..top },
        );
        frame.render_widget(Waveform { envelope: &self.envelope, viewport }, wave);
        render_ticks(frame, Viewport { area: ticks, ..viewport }, snapshot);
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

        let right = snapshot.map_or_else(Line::default, |s| {
            let mut spans = vec![
                Span::styled(format!("{:.0}", s.bpm), theme::text()),
                Span::styled(" bpm", theme::dim()),
            ];
            if let Some(key) = s.key {
                spans.push(Span::styled("   ", theme::dim()));
                spans.push(Span::styled(key.to_string(), theme::text()));
            }
            Line::from(spans)
        });
        frame.render_widget(Paragraph::new(right).right_aligned(), area);
    }

    fn render_meter(&self, frame: &mut Frame, area: Rect, snapshot: Option<&Snapshot>, now: f32) {
        let [glyph, _, details] = Layout::horizontal([
            Constraint::Length(18),
            Constraint::Length(4),
            Constraint::Length(34),
        ])
        .flex(ratatui::layout::Flex::Center)
        .areas(area);

        let Some(snapshot) = snapshot else {
            let dots = ".".repeat(1 + (now * 2.0) as usize % 3);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::default(),
                    Line::default(),
                    Line::default(),
                    Line::from(Span::styled(format!("listening{dots}"), theme::dim())),
                ])
                .centered(),
                area,
            );
            return;
        };

        let [numerator, denominator] =
            Layout::vertical([Constraint::Length(4), Constraint::Length(4)])
                .spacing(1)
                .areas(glyph);
        let big = |text: String, style: Style| {
            BigText::builder()
                .pixel_size(PixelSize::Quadrant)
                .style(style)
                .lines(vec![text.into()])
                .centered()
                .build()
        };
        frame.render_widget(big(snapshot.signature.beats.to_string(), theme::title()), numerator);
        frame.render_widget(big(snapshot.signature.unit.to_string(), theme::accent()), denominator);

        let (beat, _) = snapshot.bar_position(now);
        let mut lines = vec![Line::default(), beat_dots(snapshot.signature, beat), Line::default()];
        lines.extend(
            snapshot
                .ranking
                .iter()
                .take(3)
                .map(|&(sig, p)| ranking_bar(sig, p, sig == snapshot.signature)),
        );
        frame.render_widget(Paragraph::new(lines), details);
    }

    fn render_progress(&self, frame: &mut Frame, area: Rect, now: f32) {
        let total = self.playback.duration();
        let (elapsed, remaining) = (clock(now), clock(total));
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

fn beat_dots(signature: TimeSignature, beat: usize) -> Line<'static> {
    let mut spans = Vec::new();
    for i in 0..usize::from(signature.beats) {
        if i > 0 {
            let group = signature.is_compound() && i % 3 == 0;
            spans.push(Span::raw(if group { "   " } else { " " }));
        }
        let style = match (i == beat, i == 0) {
            (true, true) => Style::new().fg(theme::DOWNBEAT),
            (true, false) => theme::accent(),
            (false, _) => Style::new().fg(theme::FAINT),
        };
        spans.push(Span::styled(if i == beat { "●" } else { "○" }, style));
    }
    Line::from(spans)
}

fn ranking_bar(signature: TimeSignature, probability: f32, top: bool) -> Line<'static> {
    const WIDTH: usize = 20;
    let filled = (probability * WIDTH as f32).round() as usize;
    let label_style = if top { theme::text() } else { theme::dim() };
    Line::from(vec![
        Span::styled(format!("{:>5} ", signature.to_string()), label_style),
        Span::styled(
            "━".repeat(filled),
            if top { theme::accent() } else { Style::new().fg(theme::PLAYED) },
        ),
        Span::styled("─".repeat(WIDTH - filled.min(WIDTH)), Style::new().fg(theme::FAINT)),
        Span::styled(format!(" {:>3.0}%", probability * 100.0), label_style),
    ])
}

fn render_ticks(frame: &mut Frame, viewport: Viewport, snapshot: Option<&Snapshot>) {
    let area = viewport.area;
    let buf = frame.buffer_mut();
    if let Some(snapshot) = snapshot {
        let half = viewport.span / 2.0;
        for (time, downbeat) in snapshot.grid(viewport.now - half, viewport.now + half) {
            let Some(x) = viewport.column(time) else { continue };
            let (symbol, color) =
                if downbeat { ("┃", theme::DOWNBEAT) } else { ("╵", theme::DIM) };
            buf[(x, area.y)].set_symbol(symbol).set_fg(viewport.fade(x, color));
        }
    }
    buf[(viewport.center(), area.y)].set_symbol("▲").set_fg(theme::TEXT);
}

fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats_minutes() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(257.2), "4:17");
    }

    #[test]
    fn compound_dots_are_grouped() {
        let text: String = beat_dots(TimeSignature::SIX_EIGHT, 4)
            .spans
            .iter()
            .map(|s| s.content.clone())
            .collect();
        assert_eq!(text, "○ ○ ○   ○ ● ○");
    }
}
