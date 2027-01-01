use hibari_eq::{BANDS, Equalizer, Error, FREQUENCIES, PRESETS, Settings};
use std::{collections::HashSet, f64::consts::TAU};

fn tone(rate: f64, frequency: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|index| (0.5 * (TAU * frequency * index as f64 / rate).sin()) as f32)
        .collect()
}

fn level(rate: f64, frequency: f64, settings: Settings) -> f64 {
    let mut eq = Equalizer::new(rate).unwrap();
    eq.update(settings).unwrap();
    eq.reset();
    let mut samples = tone(rate, frequency, rate as usize);
    let power = |data: &[f32]| {
        data.iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum::<f64>()
    };
    let start = samples.len() / 2;
    let input = power(&samples[start..]);
    for block in samples.chunks_mut(127) {
        eq.process(&mut [block]).unwrap();
    }
    10.0 * (power(&samples[start..]) / input).log10()
}

#[test]
fn centers_and_headroom_match_at_multiple_rates() {
    for rate in [44100.0, 48000.0, 96000.0] {
        for (index, frequency) in FREQUENCIES.iter().enumerate() {
            let mut settings = Settings {
                enabled: true,
                ..Default::default()
            };
            settings.gains_db[index] = -6.0;
            let cut = level(rate, *frequency, settings);
            assert!((cut + 6.0).abs() < 0.02, "{rate} {frequency} {cut}");
            settings.gains_db[index] = 6.0;
            let peak = level(rate, *frequency, settings);
            let baseline = level(rate, 5.0, settings);
            assert!(peak.abs() < 0.02, "{rate} {frequency} {peak}");
            assert!(
                (peak - baseline - 6.0).abs() < 0.25,
                "{rate} {frequency} {baseline}"
            );
        }
    }
}

#[test]
fn bypass_and_flat_are_bit_exact_and_unsupported_bands_are_skipped() {
    for (rate, settings) in [
        (
            48000.0,
            Settings {
                enabled: false,
                gains_db: [12.0; BANDS],
            },
        ),
        (
            48000.0,
            Settings {
                enabled: true,
                gains_db: [0.0; BANDS],
            },
        ),
        (
            32000.0,
            Settings {
                enabled: true,
                gains_db: [0., 0., 0., 0., 0., 0., 0., 0., 0., 12.],
            },
        ),
    ] {
        let mut eq = Equalizer::new(rate).unwrap();
        eq.update(settings).unwrap();
        eq.reset();
        let mut samples = tone(rate, 80.0, 1024);
        let expected = samples.clone();
        eq.process(&mut [&mut samples]).unwrap();
        assert_eq!(samples, expected);
    }
}

#[test]
fn invalid_settings_and_layouts_are_rejected_without_changing_the_curve() {
    assert!(matches!(Equalizer::new(f64::NAN), Err(Error::SampleRate)));
    let mut eq = Equalizer::new(48000.0).unwrap();
    for gain in [f32::NAN, f32::INFINITY, 12.5, -12.5, 0.2] {
        assert_eq!(
            eq.update(Settings {
                enabled: true,
                gains_db: [gain; BANDS]
            }),
            Err(Error::Gain)
        );
    }
    assert_eq!(eq.process(&mut []), Err(Error::ChannelLayout));
    assert_eq!(
        eq.process(&mut [&mut [0.; 2], &mut [0.; 3]]),
        Err(Error::ChannelLayout)
    );
    let mut samples = [0.25; 256];
    eq.process(&mut [&mut samples]).unwrap();
    assert_eq!(samples, [0.25; 256]);
}

#[test]
fn presets_have_unique_ids_and_do_not_leak_between_channels() {
    let mut ids = HashSet::new();
    let mut eq = Equalizer::new(48000.0).unwrap();
    for preset in PRESETS {
        assert!(ids.insert(preset.id));
        eq.update(Settings {
            enabled: true,
            gains_db: preset.gains_db,
        })
        .unwrap();
        eq.reset();
        let mut left = tone(48000.0, 500.0, 1024);
        let mut right = [0.0; 1024];
        eq.process(&mut [&mut left, &mut right]).unwrap();
        assert_eq!(right, [0.0; 1024]);
        assert!(
            left.iter()
                .all(|sample| sample.is_finite() && sample.abs() <= 1.0)
        );
        eq.reset();
        left.fill(0.0);
        eq.process(&mut [&mut left, &mut right]).unwrap();
        assert_eq!(left, [0.0; 1024]);
    }
}

#[test]
fn rapid_edits_converge_and_switching_off_returns_to_dry_pcm() {
    let mut eq = Equalizer::new(48000.0).unwrap();
    let mut input = [0.5; 128];
    let mut last = input[0];
    for index in 0..30 {
        eq.update(Settings {
            enabled: true,
            gains_db: [if index % 2 == 0 { 12.0 } else { -12.0 }; BANDS],
        })
        .unwrap();
        input.fill(0.5);
        eq.process(&mut [&mut input]).unwrap();
        assert!((input[0] - last).abs() < 0.01);
        assert!(
            input
                .windows(2)
                .all(|pair| (pair[0] - pair[1]).abs() < 0.01)
        );
        last = input[127];
    }
    eq.update(Settings::default()).unwrap();
    let mut samples = [0.5; 1920];
    eq.process(&mut [&mut samples]).unwrap();
    assert_eq!(samples[1919], 0.5);
    let mut dry = tone(48000.0, 3500.0, 128);
    let expected = dry.clone();
    eq.process(&mut [&mut dry]).unwrap();
    assert_eq!(dry, expected);
}

#[test]
fn linked_limiter_bounds_transients_and_preserves_the_channel_ratio() {
    let mut eq = Equalizer::new(48000.0).unwrap();
    let mut settings = Settings {
        enabled: true,
        ..Default::default()
    };
    settings.gains_db[7] = -12.0;
    eq.update(settings).unwrap();
    eq.reset();
    let mut left = vec![1.0; 2048];
    left[1024..].fill(-1.0);
    let mut right: Vec<_> = left.iter().map(|s| *s * 0.25).collect();
    eq.process(&mut [&mut left, &mut right]).unwrap();
    assert!(left.iter().all(|s| s.abs() <= 1.0));
    assert!(left.iter().any(|s| s.abs() == 1.0));
    for (l, r) in left.iter().zip(right) {
        assert!((*l * 0.25 - r).abs() < 1e-6);
    }
}

#[test]
fn gain_protections_are_independent() {
    use hibari_eq::Protection;
    let rate = 48000.0;
    let mut settings = Settings {
        enabled: true,
        ..Default::default()
    };
    settings.gains_db[5] = 12.0;
    let peak = |headroom, limiter, amplitude: f32| {
        let mut eq = Equalizer::with_protection(rate, Protection { headroom, limiter }).unwrap();
        eq.update(settings).unwrap();
        eq.reset();
        let mut samples = tone(rate, 1000.0, 4800);
        samples
            .iter_mut()
            .for_each(|sample| *sample *= amplitude * 2.0);
        eq.process(&mut [&mut samples]).unwrap();
        samples[2400..].iter().map(|v| v.abs()).fold(0.0, f32::max)
    };
    let boosted = 10.0_f32.powf(12.0 / 20.0);
    assert!((peak(false, false, 0.1) - 0.1 * boosted).abs() < 0.001);
    assert!((peak(false, false, 0.5) - 0.5 * boosted).abs() < 0.001);
    assert!((peak(true, false, 0.5) - 0.5).abs() < 0.001);
    assert!((peak(false, true, 0.5) - 1.0).abs() < 0.001);
}
