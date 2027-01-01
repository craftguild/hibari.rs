use crate::BANDS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub gains_db: [f32; BANDS],
}

const fn preset(id: &'static str, name: &'static str, gains: [i8; BANDS]) -> Preset {
    let mut gains_db = [0.0; BANDS];
    let mut index = 0;
    while index < BANDS {
        gains_db[index] = gains[index] as f32;
        index += 1;
    }
    Preset { id, name, gains_db }
}

pub const PRESETS: [Preset; 11] = [
    preset("flat", "Flat", [0; BANDS]),
    preset("bass-boost", "Bass Boost", [5, 5, 4, 2, 0, 0, 0, 0, 0, 0]),
    preset(
        "treble-boost",
        "Treble Boost",
        [0, 0, 0, 0, 0, 0, 1, 3, 4, 4],
    ),
    preset("vocal", "Vocal", [-3, -2, -1, 0, 1, 2, 3, 2, 0, -1]),
    preset("speech", "Speech", [-6, -5, -3, -1, 0, 2, 4, 3, 0, -3]),
    preset("warm", "Warm", [2, 3, 3, 2, 1, 0, 0, -1, -2, -2]),
    preset("rock", "Rock", [4, 3, 2, 0, -1, 0, 2, 3, 3, 2]),
    preset("pop", "Pop", [-1, 0, 1, 2, 3, 3, 2, 1, 0, -1]),
    preset("jazz", "Jazz", [2, 2, 1, 0, 0, 1, 2, 2, 1, 0]),
    preset("classical", "Classical", [2, 1, 0, 0, 0, 0, 1, 2, 2, 1]),
    preset("electronic", "Electronic", [4, 4, 2, 0, -1, -1, 0, 2, 3, 3]),
];
