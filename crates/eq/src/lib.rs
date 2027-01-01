//! Ten-band, planar PCM equalization independent of the player and codec.

#![forbid(unsafe_code)]

mod filter;
mod presets;

use filter::{Bank, Curve};
pub use presets::{PRESETS, Preset};

pub const BANDS: usize = 10;
pub const FREQUENCIES: [f64; BANDS] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
pub const MAX_CHANNELS: usize = 32;
pub const MAX_GAIN_DB: f32 = 12.0;
pub const STEP_DB: f32 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub gains_db: [f32; BANDS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    SampleRate,
    Gain,
    ChannelLayout,
}

#[derive(Clone, Copy, Debug)]
pub struct Protection {
    pub headroom: bool,
    pub limiter: bool,
}

impl Default for Protection {
    fn default() -> Self {
        Self {
            headroom: true,
            limiter: true,
        }
    }
}

pub struct Equalizer {
    protection: Protection,
    rate: f64,
    settings: Settings,
    current: Bank,
    previous: Bank,
    pending: Option<Curve>,
    fade_frames: usize,
    remaining: usize,
}

impl Equalizer {
    /// Create a bypassed processor at the output device's sample rate.
    pub fn new(rate: f64) -> Result<Self, Error> {
        Self::with_protection(rate, Protection::default())
    }

    /// Select the gain protections for this processor's lifetime.
    pub fn with_protection(rate: f64, protection: Protection) -> Result<Self, Error> {
        if !(8000.0..=384000.0).contains(&rate) {
            return Err(Error::SampleRate);
        }
        let settings = Settings::default();
        let curve = Curve::new(rate, settings, protection);
        Ok(Self {
            protection,
            rate,
            settings,
            current: Bank::new(rate, curve),
            previous: Bank::new(rate, curve),
            pending: None,
            fade_frames: (rate * 0.020).round() as usize,
            remaining: 0,
        })
    }

    /// Coalesce rapid edits while the previous change is fading out.
    pub fn update(&mut self, settings: Settings) -> Result<(), Error> {
        if settings
            .gains_db
            .iter()
            .any(|gain| !(-MAX_GAIN_DB..=MAX_GAIN_DB).contains(gain) || gain % STEP_DB != 0.0)
        {
            return Err(Error::Gain);
        }
        if settings != self.settings {
            self.settings = settings;
            self.pending = Some(Curve::new(self.rate, settings, self.protection));
        }
        Ok(())
    }

    /// Clear filter and limiter history at a discontinuity, retaining the latest settings.
    pub fn reset(&mut self) {
        if let Some(curve) = self.pending.take() {
            self.current.curve = curve;
        }
        self.current.reset();
        self.previous.reset();
        self.remaining = 0;
    }

    /// Process equally sized planar channels in place without allocating.
    pub fn process(&mut self, channels: &mut [&mut [f32]]) -> Result<(), Error> {
        let frames = channels.first().ok_or(Error::ChannelLayout)?.len();
        if channels.len() > MAX_CHANNELS || channels.iter().any(|channel| channel.len() != frames) {
            return Err(Error::ChannelLayout);
        }
        let mut samples = [0.0; MAX_CHANNELS];
        for index in 0..frames {
            if self.remaining == 0
                && let Some(curve) = self.pending.take()
            {
                std::mem::swap(&mut self.previous, &mut self.current);
                self.current.curve = curve;
                self.current.reset();
                self.remaining = self.fade_frames;
            }
            let frame = &mut samples[..channels.len()];
            for (sample, channel) in frame.iter_mut().zip(channels.iter()) {
                *sample = channel[index];
            }
            if self.remaining > 0 {
                let mut old = [0.0; MAX_CHANNELS];
                let old = &mut old[..frame.len()];
                old.copy_from_slice(frame);
                self.previous.process(old);
                self.current.process(frame);
                self.remaining -= 1;
                let weight = self.remaining as f32 / self.fade_frames as f32;
                for (sample, previous) in frame.iter_mut().zip(old) {
                    *sample += (*previous - *sample) * weight;
                }
            } else {
                self.current.process(frame);
            }
            for (channel, sample) in channels.iter_mut().zip(samples) {
                channel[index] = sample;
            }
        }
        Ok(())
    }
}
