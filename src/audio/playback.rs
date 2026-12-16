use std::{
    num::NonZero,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Instant,
};

use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};

use super::Track;

#[derive(Default)]
struct Shared {
    frame: AtomicUsize,
    paused: AtomicBool,
    stopped: AtomicBool,
}

/// Plays a [`Track`] on the default output, or keeps time silently when there is none.
pub struct Playback {
    shared: Arc<Shared>,
    sample_rate: u32,
    frames: usize,
    clock: Clock,
}

enum Clock {
    Device(#[allow(dead_code)] MixerDeviceSink),
    Silent { since: Option<Instant>, base: usize },
}

impl Playback {
    pub fn new(track: &Track, mute: bool) -> Self {
        let shared = Arc::new(Shared::default());
        let device = (!mute)
            .then(|| {
                DeviceSinkBuilder::from_default_device()
                    .ok()?
                    .with_error_callback(|_| {})
                    .open_stream()
                    .ok()
            })
            .flatten();
        let clock = match device {
            Some(mut sink) => {
                sink.log_on_drop(false);
                sink.mixer().add(Stream {
                    samples: track.samples.clone(),
                    channels: NonZero::new(track.channels).expect("decoded audio has channels"),
                    sample_rate: NonZero::new(track.sample_rate).expect("decoded audio has a rate"),
                    shared: shared.clone(),
                    frame: None,
                    sub: 0,
                });
                Clock::Device(sink)
            }
            None => Clock::Silent { since: Some(Instant::now()), base: 0 },
        };
        Self { shared, sample_rate: track.sample_rate, frames: track.mono.len(), clock }
    }

    pub fn has_output(&self) -> bool {
        matches!(self.clock, Clock::Device(_))
    }

    fn frame(&self) -> usize {
        match &self.clock {
            Clock::Device(_) => self.shared.frame.load(Ordering::Relaxed),
            Clock::Silent { since, base } => {
                base + since.map_or(0, |t| {
                    (t.elapsed().as_secs_f64() * f64::from(self.sample_rate)) as usize
                })
            }
        }
        .min(self.frames)
    }

    pub fn position(&self) -> f32 {
        self.frame() as f32 / self.sample_rate as f32
    }

    pub fn duration(&self) -> f32 {
        self.frames as f32 / self.sample_rate as f32
    }

    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.frame() >= self.frames
    }

    pub fn toggle(&mut self) {
        let pause = !self.is_paused();
        if let Clock::Silent { .. } = self.clock {
            let frame = self.frame();
            self.clock = Clock::Silent { since: (!pause).then(Instant::now), base: frame };
        }
        self.shared.paused.store(pause, Ordering::Relaxed);
    }

    pub fn seek(&mut self, seconds: f32) {
        let frame = ((seconds.max(0.0) * self.sample_rate as f32) as usize).min(self.frames);
        match &mut self.clock {
            Clock::Device(_) => self.shared.frame.store(frame, Ordering::Relaxed),
            Clock::Silent { since, base } => {
                *base = frame;
                *since = since.map(|_| Instant::now());
            }
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
    }
}

struct Stream {
    samples: Arc<[f32]>,
    channels: ChannelCount,
    sample_rate: SampleRate,
    shared: Arc<Shared>,
    frame: Option<usize>,
    sub: usize,
}

impl Iterator for Stream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.shared.stopped.load(Ordering::Relaxed) {
            return None;
        }
        let channels = usize::from(self.channels.get());
        if self.sub == 0 {
            self.frame = (!self.shared.paused.load(Ordering::Relaxed))
                .then(|| self.shared.frame.load(Ordering::Relaxed));
        }
        let sample = self
            .frame
            .and_then(|f| self.samples.get(f * channels + self.sub))
            .copied()
            .unwrap_or(0.0);
        self.sub += 1;
        if self.sub == channels {
            self.sub = 0;
            if let Some(frame) = self.frame.filter(|f| f * channels < self.samples.len()) {
                let _ = self.shared.frame.compare_exchange(
                    frame,
                    frame + 1,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
            }
        }
        Some(sample)
    }
}

impl Source for Stream {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(shared: Arc<Shared>) -> Stream {
        Stream {
            samples: Arc::from([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
            channels: NonZero::new(2).unwrap(),
            sample_rate: NonZero::new(10).unwrap(),
            shared,
            frame: None,
            sub: 0,
        }
    }

    #[test]
    fn plays_then_pads_with_silence() {
        let shared = Arc::new(Shared::default());
        let out: Vec<f32> = stream(shared.clone()).take(8).collect();
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.0, 0.0]);
        assert_eq!(shared.frame.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn pause_holds_position_and_seek_jumps() {
        let shared = Arc::new(Shared::default());
        let mut s = stream(shared.clone());
        assert_eq!(s.next(), Some(1.0));
        assert_eq!(s.next(), Some(2.0));
        shared.paused.store(true, Ordering::Relaxed);
        assert_eq!(s.next(), Some(0.0));
        assert_eq!(s.next(), Some(0.0));
        assert_eq!(shared.frame.load(Ordering::Relaxed), 1);
        shared.paused.store(false, Ordering::Relaxed);
        shared.frame.store(2, Ordering::Relaxed);
        assert_eq!(s.next(), Some(5.0));
        shared.stopped.store(true, Ordering::Relaxed);
        assert_eq!(s.next(), None);
    }

    #[test]
    fn silent_clock_pauses_and_seeks() {
        let track = Track::from_samples("t.wav".into(), 100, 1, Arc::from(vec![0.0; 1000]));
        let mut playback = Playback::new(&track, true);
        assert!(!playback.has_output());
        playback.toggle();
        playback.seek(4.0);
        assert!((playback.position() - 4.0).abs() < 1e-6);
        playback.seek(99.0);
        assert!(playback.is_finished());
    }
}
