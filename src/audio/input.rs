use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use rodio::cpal::{
    self, FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

/// Mono samples buffered between the device callback and the reader.
const BUFFER_SECONDS: u32 = 4;

#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("no input device available")]
    NoDevice,
    #[error("no input device matches \"{0}\"")]
    NotFound(String),
    #[error("cannot read {0} samples")]
    Format(SampleFormat),
    #[error(transparent)]
    Device(#[from] cpal::Error),
}

/// Live mono capture from an input device.
pub struct Input {
    name: String,
    sample_rate: u32,
    samples: rtrb::Consumer<f32>,
    failed: Arc<AtomicBool>,
    _stream: cpal::Stream,
}

/// An input device as listed for choosing one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}

/// The input devices that can capture, the default first.
pub fn devices() -> Result<Vec<Device>, InputError> {
    Ok(listed()?.into_iter().map(|(_, device)| device).collect())
}

fn listed() -> Result<Vec<(cpal::Device, Device)>, InputError> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let mut devices: Vec<_> = host
        .input_devices()?
        .filter_map(|device| {
            let description = device.description().ok()?;
            if description.driver() == Some("null") {
                return None;
            }
            let id = device.id().ok();
            let listed = Device {
                id: id.as_ref().map_or_else(String::new, ToString::to_string),
                name: description.name().to_owned(),
                default: id.is_some() && id == default,
            };
            Some((device, listed))
        })
        .collect();
    devices.sort_by_key(|(_, d)| !d.default);
    Ok(devices)
}

/// Index of the device whose id, with or without its host prefix, is `query`, or else the first
/// whose id or name contains it, ignoring case.
pub fn matching(devices: &[Device], query: &str) -> Option<usize> {
    let query = query.to_lowercase();
    let named = |d: &Device| {
        let id = d.id.to_lowercase();
        id == query || id.rsplit_once(':').is_some_and(|(_, name)| name == query)
    };
    devices.iter().position(named).or_else(|| {
        devices.iter().position(|d| {
            d.id.to_lowercase().contains(&query) || d.name.to_lowercase().contains(&query)
        })
    })
}

impl Input {
    /// Opens the device that `query` matches, or the default input.
    pub fn open(query: Option<&str>) -> Result<Self, InputError> {
        let (device, listed) = match query {
            None => {
                let device =
                    cpal::default_host().default_input_device().ok_or(InputError::NoDevice)?;
                let name = device.description().map(|d| d.name().to_owned());
                (device, name.unwrap_or_else(|_| "default input".into()))
            }
            Some(query) => {
                let mut devices = listed()?;
                let found: Vec<_> = devices.iter().map(|(_, d)| d.clone()).collect();
                let index =
                    matching(&found, query).ok_or_else(|| InputError::NotFound(query.into()))?;
                let (device, listed) = devices.swap_remove(index);
                (device, listed.name)
            }
        };
        let supported = device.default_input_config()?;
        let config = supported.config();
        let (producer, samples) =
            rtrb::RingBuffer::new((config.sample_rate * BUFFER_SECONDS) as usize);
        let failed = Arc::new(AtomicBool::new(false));
        let channels = usize::from(config.channels);

        macro_rules! build {
            ($($format:ident => $sample:ty),+) => {
                match supported.sample_format() {
                    $(SampleFormat::$format => capture::<$sample>(&device, config, channels, producer, failed.clone()),)+
                    other => return Err(InputError::Format(other)),
                }
            };
        }
        let stream = build!(F32 => f32, I16 => i16, U16 => u16, I32 => i32, U8 => u8, I8 => i8)?;
        stream.play()?;
        Ok(Self { name: listed, sample_rate: config.sample_rate, samples, failed, _stream: stream })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// Appends every sample captured since the last read.
    pub fn read(&mut self, out: &mut Vec<f32>) {
        let available = self.samples.slots();
        if let Ok(chunk) = self.samples.read_chunk(available) {
            out.extend(chunk);
        }
    }
}

fn capture<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    mut producer: rtrb::Producer<f32>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let scale = 1.0 / channels as f32;
    device.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _| {
            for frame in data.chunks_exact(channels) {
                let sum: f32 = frame.iter().map(|&s| s.to_sample::<f32>()).sum();
                let _ = producer.push(sum * scale);
            }
        },
        move |_| failed.store(true, Ordering::Relaxed),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_device_names_loosely() {
        let device =
            |id: &str, name: &str| Device { id: id.into(), name: name.into(), default: false };
        let devices = [
            device("alsa:default", "Default ALSA Output (currently PipeWire Media Server)"),
            device("alsa:pipewire", "PipeWire Sound Server"),
            device("alsa:hw:CARD=0,DEV=0", "USB Audio Interface"),
            device("alsa:plughw:CARD=0,DEV=0", "USB Audio Interface"),
        ];
        assert_eq!(matching(&devices, "usb"), Some(2));
        assert_eq!(matching(&devices, "PIPEWIRE"), Some(1));
        assert_eq!(matching(&devices, "sound server"), Some(1));
        assert_eq!(matching(&devices, "alsa:plughw:card=0,dev=0"), Some(3));
        assert_eq!(matching(&devices, "bluetooth"), None);
    }
}
