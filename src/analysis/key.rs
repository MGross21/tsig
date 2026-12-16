use std::fmt;

use super::stats::pearson;

/// Krumhansl–Kessler probe-tone ratings, tonic first.
const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

const MAJOR_NAMES: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
const MINOR_NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "G♯", "A", "B♭", "B"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Major,
    Minor,
}

/// A tonal centre: pitch class of the tonic (C = 0) and mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub tonic: u8,
    pub mode: Mode,
}

impl Key {
    pub const fn new(tonic: u8, mode: Mode) -> Self {
        Self { tonic: tonic % 12, mode }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        [Mode::Major, Mode::Minor]
            .into_iter()
            .flat_map(|mode| (0..12).map(move |tonic| Self::new(tonic, mode)))
    }

    fn profile(self) -> impl Iterator<Item = f32> {
        let base = match self.mode {
            Mode::Major => MAJOR,
            Mode::Minor => MINOR,
        };
        (0..12).map(move |pc| base[(pc + 12 - usize::from(self.tonic)) % 12])
    }

    pub fn relative(self) -> Self {
        match self.mode {
            Mode::Major => Self::new(self.tonic + 9, Mode::Minor),
            Mode::Minor => Self::new(self.tonic + 3, Mode::Major),
        }
    }

    /// MIREX key score: 1 exact, 0.5 fifth, 0.3 relative, 0.2 parallel, else 0.
    pub fn mirex_score(self, reference: Self) -> f32 {
        let interval = (self.tonic + 12 - reference.tonic) % 12;
        match (self.mode == reference.mode, interval) {
            (true, 0) => 1.0,
            (true, 5 | 7) => 0.5,
            _ if self == reference.relative() => 0.3,
            (false, 0) => 0.2,
            _ => 0.0,
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.mode {
            Mode::Major => write!(f, "{} major", MAJOR_NAMES[usize::from(self.tonic)]),
            Mode::Minor => write!(f, "{} minor", MINOR_NAMES[usize::from(self.tonic)]),
        }
    }
}

impl std::str::FromStr for Key {
    type Err = String;

    /// Parses `C`, `F#:min`, `Bb:maj`, `Eb minor` and similar.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let (note, mode) = s.split_once([':', ' ']).unwrap_or((s, "maj"));
        let mode = match mode.trim().to_ascii_lowercase().as_str() {
            "maj" | "major" => Mode::Major,
            "min" | "minor" => Mode::Minor,
            other => return Err(format!("unknown mode {other:?}")),
        };
        let mut chars = note.chars();
        let letter = chars.next().ok_or("empty key")?;
        let natural = match letter.to_ascii_uppercase() {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            other => return Err(format!("unknown note {other:?}")),
        };
        let shift: i32 = chars
            .map(|c| match c {
                '#' | '♯' => Ok(1),
                'b' | '♭' => Ok(-1),
                other => Err(format!("unknown accidental {other:?}")),
            })
            .sum::<Result<_, _>>()?;
        Ok(Self::new((natural + shift).rem_euclid(12) as u8, mode))
    }
}

/// Best-correlating key for a pitch-class profile, with its correlation.
pub fn estimate(chroma: &[f32; 12]) -> Option<(Key, f32)> {
    if chroma.iter().all(|&x| x <= 0.0) {
        return None;
    }
    Key::all()
        .map(|key| (key, pearson(chroma.iter().copied(), key.profile())))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_scales() {
        let mut c_major = [0.0f32; 12];
        [0, 2, 4, 5, 7, 9, 11].iter().for_each(|&pc| c_major[pc] = 1.0);
        [0, 4, 7].iter().for_each(|&pc| c_major[pc] += 1.0);
        assert_eq!(estimate(&c_major).unwrap().0, Key::new(0, Mode::Major));

        let mut a_minor = [0.0f32; 12];
        [9, 11, 0, 2, 4, 5, 7].iter().for_each(|&pc| a_minor[pc] = 1.0);
        [9, 0, 4].iter().for_each(|&pc| a_minor[pc] += 1.0);
        assert_eq!(estimate(&a_minor).unwrap().0, Key::new(9, Mode::Minor));
    }

    #[test]
    fn parses_and_names() {
        assert_eq!("F#:min".parse::<Key>().unwrap(), Key::new(6, Mode::Minor));
        assert_eq!("Bb".parse::<Key>().unwrap(), Key::new(10, Mode::Major));
        assert_eq!("Eb minor".parse::<Key>().unwrap().to_string(), "E♭ minor");
        assert!("H:maj".parse::<Key>().is_err());
    }

    #[test]
    fn mirex_relations() {
        let c = Key::new(0, Mode::Major);
        assert_eq!(c.mirex_score(c), 1.0);
        assert_eq!(Key::new(7, Mode::Major).mirex_score(c), 0.5);
        assert_eq!(Key::new(9, Mode::Minor).mirex_score(c), 0.3);
        assert_eq!(Key::new(0, Mode::Minor).mirex_score(c), 0.2);
        assert_eq!(Key::new(1, Mode::Major).mirex_score(c), 0.0);
    }

    #[test]
    fn silence_has_no_key() {
        assert_eq!(estimate(&[0.0; 12]), None);
    }
}
