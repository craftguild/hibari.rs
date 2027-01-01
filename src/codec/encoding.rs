use crate::{catalog::Item, config::Profile};
use mp3lame_encoder::{Bitrate, Quality};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    Original,
    Mp3Fixed(u16),
    Mp3Variable(u8),
    Opus { kbps: u16, variable: bool },
}

const MP3_RATES: &[(u16, Bitrate)] = &[
    (64, Bitrate::Kbps64),
    (80, Bitrate::Kbps80),
    (96, Bitrate::Kbps96),
    (112, Bitrate::Kbps112),
    (128, Bitrate::Kbps128),
    (160, Bitrate::Kbps160),
    (192, Bitrate::Kbps192),
    (224, Bitrate::Kbps224),
    (256, Bitrate::Kbps256),
    (320, Bitrate::Kbps320),
];

// The estimates guide pass-through and prefetch, while LAME controls the actual rate.
const MP3_QUALITY: &[(u16, Quality)] = &[
    (240, Quality::Best),
    (220, Quality::SecondBest),
    (190, Quality::NearBest),
    (170, Quality::VeryNice),
    (160, Quality::Nice),
    (130, Quality::Good),
    (120, Quality::Decent),
];

impl From<Profile> for Encoding {
    fn from(profile: Profile) -> Self {
        match profile {
            Profile::Original => Self::Original,
            Profile::Mp3 => Self::Mp3Fixed(192),
            Profile::Opus => Self::Opus {
                kbps: 128,
                variable: true,
            },
        }
    }
}

impl Encoding {
    pub fn new(profile: Profile, variable: bool, value: i32) -> Option<Self> {
        let value = u16::try_from(value).ok()?;
        match profile {
            Profile::Mp3 if variable && usize::from(value) < MP3_QUALITY.len() => {
                Some(Self::Mp3Variable(value as u8))
            }
            Profile::Mp3 if !variable && MP3_RATES.iter().any(|&(rate, _)| rate == value) => {
                Some(Self::Mp3Fixed(value))
            }
            Profile::Opus if (32..=256).contains(&value) && value.is_multiple_of(16) => {
                Some(Self::Opus {
                    kbps: value,
                    variable,
                })
            }
            _ => None,
        }
    }

    pub fn profile(self) -> Profile {
        match self {
            Self::Original => Profile::Original,
            Self::Mp3Fixed(_) | Self::Mp3Variable(_) => Profile::Mp3,
            Self::Opus { .. } => Profile::Opus,
        }
    }

    pub fn target_bitrate(self) -> Option<u32> {
        let kbps = match self {
            Self::Original => return None,
            Self::Mp3Fixed(kbps) | Self::Opus { kbps, .. } => kbps,
            Self::Mp3Variable(level) => MP3_QUALITY[usize::from(level)].0,
        };
        Some(u32::from(kbps) * 1000)
    }

    pub fn browser_output(self, item: &Item) -> Self {
        if !item.video.is_empty() {
            return Self::Original;
        }
        let matching = match self.profile() {
            Profile::Mp3 => item.audio == "MP3" && item.mime == "audio/mpeg",
            Profile::Opus => item.audio == "Opus" && item.mime == "audio/ogg",
            Profile::Original => return self,
        };
        if matching
            && item.duration_ms > 0
            && item.bytes > 0
            && i128::from(item.bytes) * 8000
                <= i128::from(item.duration_ms) * i128::from(self.target_bitrate().unwrap())
        {
            Self::Original
        } else {
            self
        }
    }

    pub(super) fn mp3_bitrate(kbps: u16) -> Option<Bitrate> {
        MP3_RATES
            .iter()
            .find(|&&(rate, _)| rate == kbps)
            .map(|&(_, value)| value)
    }

    pub(super) fn mp3_quality(level: u8) -> Quality {
        MP3_QUALITY[usize::from(level)].1
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original => out.write_str("original"),
            Self::Mp3Fixed(192) => out.write_str("mp3"),
            Self::Opus {
                kbps: 128,
                variable: true,
            } => out.write_str("opus"),
            Self::Mp3Fixed(kbps) => write!(out, "mp3-cbr-{kbps}"),
            Self::Mp3Variable(level) => write!(out, "mp3-vbr-{level}"),
            Self::Opus { kbps, variable } => {
                write!(out, "opus-{}-{kbps}", if *variable { "vbr" } else { "cbr" })
            }
        }
    }
}

impl FromStr for Encoding {
    type Err = ();
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let encoding = match value {
            "original" => Self::Original,
            "mp3" => Profile::Mp3.into(),
            "opus" => Profile::Opus.into(),
            _ => {
                let (name, value) = value.rsplit_once('-').ok_or(())?;
                let (profile, variable) = match name {
                    "mp3-cbr" => (Profile::Mp3, false),
                    "mp3-vbr" => (Profile::Mp3, true),
                    "opus-cbr" => (Profile::Opus, false),
                    "opus-vbr" => (Profile::Opus, true),
                    _ => return Err(()),
                };
                Self::new(profile, variable, value.parse().map_err(|_| ())?).ok_or(())?
            }
        };
        Ok(encoding)
    }
}
