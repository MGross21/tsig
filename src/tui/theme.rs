use ratatui::style::{Color, Modifier, Style};

pub const ACCENT: Color = Color::Rgb(129, 162, 190);
pub const DOWNBEAT: Color = Color::Rgb(222, 147, 95);
pub const PLAYED: Color = Color::Rgb(90, 104, 120);
pub const TEXT: Color = Color::Rgb(197, 200, 198);
pub const DIM: Color = Color::Rgb(112, 120, 128);
pub const FAINT: Color = Color::Rgb(55, 59, 65);
pub const ERROR: Color = Color::Rgb(204, 102, 102);

pub fn text() -> Style {
    Style::new().fg(TEXT)
}

pub fn dim() -> Style {
    Style::new().fg(DIM)
}

pub fn accent() -> Style {
    Style::new().fg(ACCENT)
}

pub fn title() -> Style {
    Style::new().fg(TEXT).add_modifier(Modifier::BOLD)
}

/// Renders key hints as `key action · key action`.
pub fn hints<'a>(pairs: &[(&'a str, &'a str)]) -> ratatui::text::Line<'a> {
    let mut spans = Vec::with_capacity(pairs.len() * 4);
    for (i, (key, action)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(ratatui::text::Span::styled(" · ", Style::new().fg(FAINT)));
        }
        spans.push(ratatui::text::Span::styled(*key, accent()));
        spans.push(ratatui::text::Span::styled(format!(" {action}"), dim()));
    }
    ratatui::text::Line::from(spans)
}
