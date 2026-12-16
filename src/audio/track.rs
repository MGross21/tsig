use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

use rodio::{Decoder, Source, decoder::DecoderError};

pub const EXTENSIONS: &[&str] =
    &["mp3", "wav", "flac", "ogg", "oga", "m4a", "mp4", "aac", "aiff", "aif", "caf", "mkv", "webm"];

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("cannot open {path}: {source}")]
    Open { path: PathBuf, source: std::io::Error },
    #[error("cannot decode {path}: {source}")]
    Decode { path: PathBuf, source: DecoderError },
    #[error("{0} contains no audio")]
    Empty(PathBuf),
}

/// A fully decoded audio file.
#[derive(Clone)]
pub struct Track {
    pub path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved samples as decoded.
    pub samples: Arc<[f32]>,
    /// Channel average, one sample per frame.
    pub mono: Arc<[f32]>,
}

impl Track {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        let path = path.as_ref().to_path_buf();
        let file =
            File::open(&path).map_err(|source| LoadError::Open { path: path.clone(), source })?;
        let decoder = Decoder::try_from(file)
            .map_err(|source| LoadError::Decode { path: path.clone(), source })?;
        let sample_rate = decoder.sample_rate().get();
        let channels = decoder.channels().get();
        let samples: Arc<[f32]> = decoder.collect();
        if samples.is_empty() {
            return Err(LoadError::Empty(path));
        }
        Ok(Self::from_samples(path, sample_rate, channels, samples))
    }

    pub fn from_samples(
        path: PathBuf,
        sample_rate: u32,
        channels: u16,
        samples: Arc<[f32]>,
    ) -> Self {
        let mono = samples
            .chunks_exact(usize::from(channels))
            .map(|frame| frame.iter().sum::<f32>() / f32::from(channels))
            .collect();
        Self { path, sample_rate, channels, samples, mono }
    }

    pub fn name(&self) -> String {
        self.path
            .file_stem()
            .map_or_else(|| self.path.display().to_string(), |s| s.to_string_lossy().into_owned())
    }

    pub fn duration(&self) -> f32 {
        self.mono.len() as f32 / self.sample_rate as f32
    }
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_averages_channels() {
        let track = Track::from_samples("x.wav".into(), 10, 2, Arc::from([1.0, 0.0, 0.5, 0.5]));
        assert_eq!(&*track.mono, &[0.5, 0.5]);
        assert!((track.duration() - 0.2).abs() < 1e-6);
        assert_eq!(track.name(), "x");
    }

    #[test]
    fn recognises_audio_extensions() {
        assert!(is_audio(Path::new("a/Song.MP3")));
        assert!(!is_audio(Path::new("notes.txt")));
        assert!(!is_audio(Path::new("noext")));
    }

    #[test]
    fn missing_file_is_an_open_error() {
        assert!(matches!(Track::load("/nonexistent/x.mp3"), Err(LoadError::Open { .. })));
    }
}
