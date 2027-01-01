//! One Wasm instance belongs to one AudioWorklet processor.

use hibari_eq::{
    BANDS, Equalizer, FREQUENCIES, MAX_CHANNELS, MAX_GAIN_DB, PRESETS, STEP_DB, Settings,
};
use std::{cell::RefCell, sync::LazyLock};

include!(concat!(env!("OUT_DIR"), "/craftguild.rs"));

const FRAMES: usize = 256;

struct Processor {
    equalizer: Equalizer,
    gains: [f32; BANDS],
    pcm: [[f32; FRAMES]; MAX_CHANNELS],
}

thread_local! {
    static PROCESSOR: RefCell<Option<Processor>> = const { RefCell::new(None) };
}

static METADATA: LazyLock<String> = LazyLock::new(|| {
    let presets: Vec<_> = PRESETS.iter().map(|preset| {
        serde_json::json!({"id": preset.id, "name": preset.name, "gains": preset.gains_db})
    }).collect();
    serde_json::json!({
        "frequencies": FREQUENCIES, "maxGain": MAX_GAIN_DB, "step": STEP_DB, "presets": presets
    })
    .to_string()
});

#[unsafe(no_mangle)]
pub extern "C" fn sbom() -> *const u8 {
    SBOM.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn metadata() -> *const u8 {
    METADATA.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn metadata_size() -> usize {
    METADATA.len()
}

#[unsafe(no_mangle)]
pub extern "C" fn initialize(rate: f64) -> bool {
    let protection = hibari_eq::Protection {
        headroom: false,
        limiter: false,
    };
    let Ok(equalizer) = Equalizer::with_protection(rate, protection) else {
        return false;
    };
    PROCESSOR.with_borrow_mut(|processor| {
        *processor = Some(Processor {
            equalizer,
            gains: [0.0; BANDS],
            pcm: [[0.0; FRAMES]; MAX_CHANNELS],
        });
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn gains() -> *mut f32 {
    PROCESSOR.with_borrow_mut(|processor| processor.as_mut().unwrap().gains.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn samples() -> *mut f32 {
    PROCESSOR.with_borrow_mut(|processor| processor.as_mut().unwrap().pcm.as_mut_ptr().cast())
}

#[unsafe(no_mangle)]
pub extern "C" fn block_size() -> usize {
    FRAMES
}

#[unsafe(no_mangle)]
pub extern "C" fn channel_limit() -> usize {
    MAX_CHANNELS
}

#[unsafe(no_mangle)]
pub extern "C" fn update(enabled: bool) -> bool {
    PROCESSOR.with_borrow_mut(|processor| {
        let processor = processor.as_mut().unwrap();
        processor
            .equalizer
            .update(Settings {
                enabled,
                gains_db: processor.gains,
            })
            .is_ok()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn reset() {
    PROCESSOR.with_borrow_mut(|processor| processor.as_mut().unwrap().equalizer.reset());
}

#[unsafe(no_mangle)]
pub extern "C" fn process(channels: usize, frames: usize) -> bool {
    if channels > MAX_CHANNELS || frames > FRAMES {
        return false;
    }
    PROCESSOR.with_borrow_mut(|processor| {
        let processor = processor.as_mut().unwrap();
        let mut planes = processor
            .pcm
            .each_mut()
            .map(|channel| &mut channel[..frames]);
        processor.equalizer.process(&mut planes[..channels]).is_ok()
    })
}
