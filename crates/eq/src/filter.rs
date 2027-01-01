use crate::{BANDS, FREQUENCIES, MAX_CHANNELS, Protection, Settings};
use std::f64::consts::{LN_2, TAU};

#[derive(Clone, Copy)]
struct Peak {
    b0: f64,
    b1: f64,
    b2: f64,
    a2: f64,
}

impl Peak {
    // A one-octave peaking section with the digital bandwidth correction.
    // https://www.w3.org/TR/audio-eq-cookbook/
    fn new(rate: f64, frequency: f64, gain: f32) -> Option<Self> {
        if gain == 0.0 || frequency >= rate / 2.0 {
            return None;
        }
        let omega = TAU * frequency / rate;
        let (sin, cos) = omega.sin_cos();
        // Near Nyquist the upper edge of the octave cannot be represented.
        let alpha = (sin * (LN_2 * 0.5 * omega / sin).sinh()).min(2.0);
        let amplitude = 10.0_f64.powf(f64::from(gain) / 40.0);
        let scale = 1.0 / (1.0 + alpha / amplitude);
        Some(Self {
            b0: (1.0 + alpha * amplitude) * scale,
            b1: -2.0 * cos * scale,
            b2: (1.0 - alpha * amplitude) * scale,
            a2: (1.0 - alpha / amplitude) * scale,
        })
    }

    fn power(self, sin: f64, cos: f64) -> f64 {
        let magnitude = |first: f64, last: f64| {
            ((first + last) * cos + self.b1).powi(2) + ((first - last) * sin).powi(2)
        };
        magnitude(self.b0, self.b2) / magnitude(1.0, self.a2)
    }
}

#[derive(Clone, Copy, Default)]
struct Delay {
    first: f64,
    second: f64,
}

impl Delay {
    fn process(&mut self, peak: Peak, input: f64) -> f64 {
        let output = peak.b0 * input + self.first;
        self.first = peak.b1 * (input - output) + self.second;
        self.second = peak.b2 * input - peak.a2 * output;
        output
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Curve {
    peaks: [Option<Peak>; BANDS],
    input_gain: f64,
    limiter: bool,
    bypass: bool,
}

impl Curve {
    pub(crate) fn new(rate: f64, settings: Settings, protection: Protection) -> Self {
        let peaks = std::array::from_fn(|i| {
            if settings.enabled {
                Peak::new(rate, FREQUENCIES[i], settings.gains_db[i])
            } else {
                None
            }
        });
        let mut curve = Self {
            peaks,
            input_gain: 1.0,
            limiter: protection.limiter,
            bypass: peaks.iter().all(Option::is_none),
        };
        if protection.headroom && !curve.bypass && settings.gains_db.iter().any(|gain| *gain > 0.0)
        {
            // Include the band centers and sample the combined response at 48 points per octave.
            let mut maximum = 1.0_f64;
            let mut frequency = FREQUENCIES[0] / 2.0;
            let step = 2.0_f64.powf(1.0 / 48.0);
            while frequency < rate / 2.0 {
                let (sin, cos) = (TAU * frequency / rate).sin_cos();
                let power = peaks
                    .iter()
                    .flatten()
                    .map(|peak| peak.power(sin, cos))
                    .product();
                maximum = maximum.max(power);
                frequency *= step;
            }
            curve.input_gain = maximum.sqrt().recip();
        }
        curve
    }
}

pub(crate) struct Bank {
    pub(crate) curve: Curve,
    delays: [[Delay; BANDS]; MAX_CHANNELS],
    limiter_gain: f64,
    release: f64,
}

impl Bank {
    pub(crate) fn new(rate: f64, curve: Curve) -> Self {
        Self {
            curve,
            delays: Default::default(),
            limiter_gain: 1.0,
            release: 1.0 - (-1.0 / (rate * 0.1)).exp(),
        }
    }

    pub(crate) fn reset(&mut self) {
        self.delays = Default::default();
        self.limiter_gain = 1.0;
    }

    pub(crate) fn process(&mut self, frame: &mut [f32]) {
        if self.curve.bypass {
            return;
        }
        let mut maximum = 1.0_f64;
        for (sample, delays) in frame.iter_mut().zip(&mut self.delays) {
            let mut output = f64::from(*sample) * self.curve.input_gain;
            for (peak, delay) in self.curve.peaks.iter().zip(delays) {
                if let Some(peak) = peak {
                    output = delay.process(*peak, output);
                }
            }
            if self.curve.limiter {
                maximum = maximum.max(output.abs());
            }
            *sample = output as f32;
        }
        if !self.curve.limiter {
            return;
        }
        // Apply the same gain to every channel and release over 100 ms.
        self.limiter_gain += (1.0 - self.limiter_gain) * self.release;
        self.limiter_gain = self.limiter_gain.min(maximum.recip());
        for sample in frame {
            *sample = (f64::from(*sample) * self.limiter_gain) as f32;
        }
    }
}
