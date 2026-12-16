use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    widgets::Widget,
};

use super::theme;

const BINS_PER_SECOND: f32 = 400.0;
/// Cells at each edge that fade out, so the scrolling wave enters and leaves softly.
const FADE_CELLS: u16 = 8;

/// Peak amplitude envelope of a track, normalised to `0..=1`.
pub struct Envelope {
    peaks: Vec<f32>,
}

impl Envelope {
    pub fn new(mono: &[f32], sample_rate: u32) -> Self {
        let bin = ((sample_rate as f32 / BINS_PER_SECOND) as usize).max(1);
        let mut peaks: Vec<f32> =
            mono.chunks(bin).map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs()))).collect();
        let mut sorted = peaks.clone();
        sorted.sort_by(f32::total_cmp);
        let reference = sorted.get(sorted.len() * 995 / 1000).copied().unwrap_or(1.0).max(1e-6);
        peaks.iter_mut().for_each(|p| *p = (*p / reference).min(1.0));
        Self { peaks }
    }

    fn peak(&self, from: f32, to: f32) -> Option<f32> {
        let lo = (from * BINS_PER_SECOND).floor();
        let hi = (to * BINS_PER_SECOND).ceil().max(lo + 1.0);
        if hi <= 0.0 || lo as usize >= self.peaks.len() {
            return None;
        }
        let range = lo.max(0.0) as usize..(hi as usize).min(self.peaks.len());
        Some(self.peaks[range].iter().copied().fold(0.0, f32::max))
    }
}

/// Maps time to columns of a window centred on the playhead.
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    pub now: f32,
    pub span: f32,
    pub area: Rect,
}

impl Viewport {
    pub fn column(&self, time: f32) -> Option<u16> {
        let fraction = (time - self.now) / self.span + 0.5;
        let x = (fraction * self.area.width as f32).floor();
        (0.0..self.area.width as f32).contains(&x).then(|| self.area.x + x as u16)
    }

    pub fn center(&self) -> u16 {
        self.area.x + self.area.width / 2
    }

    /// Start time of a braille dot column, snapped to a grid fixed in absolute time so the
    /// picture shifts rigidly between frames instead of being resampled.
    fn time_at(&self, dot_column: u32) -> f32 {
        let step = self.dot_step();
        let origin = (self.now / step).floor() - f32::from(self.area.width);
        (origin + dot_column as f32) * step
    }

    fn dot_step(&self) -> f32 {
        self.span / (f32::from(self.area.width) * 2.0)
    }

    /// Fades a colour towards the background near the left and right edges.
    pub fn fade(&self, x: u16, color: Color) -> Color {
        let edge = (x - self.area.x).min(self.area.right() - 1 - x);
        if edge >= FADE_CELLS {
            return color;
        }
        mix(theme::FAINT, color, (edge as f32 + 1.0) / (FADE_CELLS as f32 + 1.0))
    }
}

fn mix(from: Color, to: Color, t: f32) -> Color {
    match (from, to) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
            Color::Rgb(lerp(r1, r2), lerp(g1, g2), lerp(b1, b2))
        }
        _ => to,
    }
}

/// Mirrored braille waveform scrolling past a fixed centre playhead.
pub struct Waveform<'a> {
    pub envelope: &'a Envelope,
    pub viewport: Viewport,
}

const DOTS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

impl Widget for Waveform<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let view = Viewport { area, ..self.viewport };
        let rows = u32::from(area.height) * 4;
        let half = rows as f32 / 2.0;
        let step = view.dot_step();
        let center = view.center();

        for cell_x in 0..area.width {
            let x = area.x + cell_x;
            let mut bits = vec![0u8; area.height as usize];
            for sub in 0..2u32 {
                let dot_column = u32::from(cell_x) * 2 + sub;
                let t = view.time_at(dot_column);
                let Some(peak) = self.envelope.peak(t, t + step) else { continue };
                let reach = (peak * half).round().max(1.0) as u32;
                let top = (half as u32).saturating_sub(reach);
                for row in top..(half as u32 + reach).min(rows) {
                    bits[(row / 4) as usize] |= DOTS[(row % 4) as usize][sub as usize];
                }
            }

            let base = match x.cmp(&center) {
                std::cmp::Ordering::Less => theme::PLAYED,
                std::cmp::Ordering::Equal => theme::TEXT,
                std::cmp::Ordering::Greater => theme::ACCENT,
            };
            let style = Style::new().fg(view.fade(x, base));
            for (row, &b) in bits.iter().enumerate() {
                let y = area.y + row as u16;
                let symbol = match (b, x == center) {
                    (0, true) => '│',
                    (b, _) => char::from_u32(0x2800 + u32::from(b)).unwrap_or(' '),
                };
                if b != 0 || x == center {
                    buf[(x, y)].set_char(symbol).set_style(style);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_normalises_and_bounds() {
        let mono: Vec<f32> = (0..4000).map(|i| if i < 2000 { 0.1 } else { 0.5 }).collect();
        let env = Envelope::new(&mono, 4000);
        assert_eq!(env.peak(0.0, 0.4), Some(0.2));
        assert_eq!(env.peak(0.6, 0.9), Some(1.0));
        assert_eq!(env.peak(-2.0, -1.0), None);
        assert_eq!(env.peak(5.0, 6.0), None);
    }

    #[test]
    fn viewport_maps_playhead_to_centre() {
        let view = Viewport { now: 10.0, span: 8.0, area: Rect::new(0, 0, 80, 4) };
        assert_eq!(view.column(10.0), Some(40));
        assert_eq!(view.column(6.0), Some(0));
        assert_eq!(view.column(14.0), None);
    }

    #[test]
    fn draws_playhead_and_wave() {
        let mono = vec![0.5f32; 44_100 * 4];
        let env = Envelope::new(&mono, 44_100);
        let area = Rect::new(0, 0, 40, 4);
        let mut buf = Buffer::empty(area);
        let viewport = Viewport { now: 2.0, span: 4.0, area };
        Waveform { envelope: &env, viewport }.render(area, &mut buf);
        assert_eq!(buf[(20, 0)].symbol(), "⣿");
        assert_ne!(buf[(5, 2)].symbol(), " ");
    }
}
