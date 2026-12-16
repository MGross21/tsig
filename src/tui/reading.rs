use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
use tsig::analysis::{Snapshot, TimeSignature};
use tui_big_text::{BigText, PixelSize};

use super::{theme, waveform::Viewport};

/// Tempo and key of a reading, for a header.
pub fn summary(snapshot: Option<&Snapshot>, held: bool) -> Line<'static> {
    let Some(s) = snapshot else { return Line::default() };
    let value = if held { theme::dim() } else { theme::text() };
    let mut spans =
        vec![Span::styled(format!("{:.0}", s.bpm), value), Span::styled(" bpm", theme::dim())];
    if let Some(key) = s.key {
        spans.push(Span::styled("   ", theme::dim()));
        spans.push(Span::styled(key.to_string(), value));
    }
    Line::from(spans)
}

/// The big signature, the beat in the bar and the closest alternatives.
pub fn meter(frame: &mut Frame, area: Rect, snapshot: Option<&Snapshot>, now: f32, held: bool) {
    let [glyph, _, details] =
        Layout::horizontal([Constraint::Length(18), Constraint::Length(4), Constraint::Length(34)])
            .flex(Flex::Center)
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
        Layout::vertical([Constraint::Length(4), Constraint::Length(4)]).spacing(1).areas(glyph);
    let big = |text: String, style: Style| {
        BigText::builder()
            .pixel_size(PixelSize::Quadrant)
            .style(if held { theme::dim() } else { style })
            .lines(vec![text.into()])
            .centered()
            .build()
    };
    frame.render_widget(big(snapshot.signature.beats.to_string(), theme::title()), numerator);
    frame.render_widget(big(snapshot.signature.unit.to_string(), theme::accent()), denominator);

    let beat = (!held).then(|| snapshot.bar_position(now).0);
    let mut lines = vec![Line::default(), beat_dots(snapshot.signature, beat), Line::default()];
    lines.extend(
        snapshot
            .ranking
            .iter()
            .take(3)
            .map(|&(sig, p)| ranking_bar(sig, p, !held && sig == snapshot.signature)),
    );
    frame.render_widget(Paragraph::new(lines), details);
}

fn beat_dots(signature: TimeSignature, beat: Option<usize>) -> Line<'static> {
    let mut spans = Vec::new();
    for i in 0..usize::from(signature.beats) {
        if i > 0 {
            let group = signature.is_compound() && i % 3 == 0;
            spans.push(Span::raw(if group { "   " } else { " " }));
        }
        let current = beat == Some(i);
        let style = match (current, i == 0) {
            (true, true) => Style::new().fg(theme::DOWNBEAT),
            (true, false) => theme::accent(),
            (false, _) => Style::new().fg(theme::FAINT),
        };
        spans.push(Span::styled(if current { "●" } else { "○" }, style));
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

/// Beat and downbeat ticks under the waveform, with the playhead marker.
pub fn ticks(frame: &mut Frame, viewport: Viewport, snapshot: Option<&Snapshot>) {
    let area = viewport.area;
    let buf = frame.buffer_mut();
    if let Some(snapshot) = snapshot {
        let (from, to) = viewport.bounds();
        for (time, downbeat) in snapshot.grid(from, to) {
            let Some(x) = viewport.column(time) else { continue };
            let (symbol, color) =
                if downbeat { ("┃", theme::DOWNBEAT) } else { ("╵", theme::DIM) };
            buf[(x, area.y)].set_symbol(symbol).set_fg(viewport.fade(x, color));
        }
    }
    buf[(viewport.playhead(), area.y)].set_symbol("▲").set_fg(theme::TEXT);
}

pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(line: Line) -> String {
        line.spans.iter().map(|s| s.content.clone()).collect()
    }

    #[test]
    fn clock_formats_minutes() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(257.2), "4:17");
    }

    #[test]
    fn compound_dots_are_grouped() {
        assert_eq!(text(beat_dots(TimeSignature::SIX_EIGHT, Some(4))), "○ ○ ○   ○ ● ○");
    }

    #[test]
    fn held_reading_shows_no_beat() {
        assert_eq!(text(beat_dots(TimeSignature::new(3, 4), None)), "○ ○ ○");
    }
}
