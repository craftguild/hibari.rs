use super::{MetadataRevision, StandardTag, TrackType, reader};
use anyhow::Result;
use std::{fs::File, path::Path};

#[derive(Default)]
pub(crate) struct Information {
    pub available: bool,
    pub album_artist: Option<String>,
    pub year: Option<String>,
    pub genre: Option<String>,
    pub track_number: Option<String>,
    pub disc_number: Option<String>,
    pub sample_rate: Option<i32>,
    pub bit_depth: Option<i32>,
    pub channels: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

fn tags(revision: &MetadataRevision) -> impl Iterator<Item = &StandardTag> {
    revision
        .media
        .tags
        .iter()
        .chain(
            revision
                .per_track
                .iter()
                .flat_map(|track| &track.metadata.tags),
        )
        .filter_map(|tag| tag.std.as_ref())
}

#[derive(Default)]
pub(super) struct Numbers {
    pub disc: Option<i64>,
    pub track: Option<i64>,
}

pub(super) fn numbers(revision: &MetadataRevision) -> Numbers {
    let mut result = Numbers::default();
    for tag in tags(revision) {
        // Symphonia already separates the leading number from the total in tags such as 2/12.
        let (field, value) = match tag {
            StandardTag::DiscNumber(value) => (&mut result.disc, *value),
            StandardTag::TrackNumber(value) => (&mut result.track, *value),
            _ => continue,
        };
        if let Ok(value) = i64::try_from(value)
            && value > 0
        {
            *field = Some(value);
        }
    }
    result
}

pub(crate) fn information(file: File, path: &Path) -> Result<Information> {
    let mut format = reader(file, path)?;
    let mut info = Information {
        available: true,
        ..Default::default()
    };
    if let Some(params) = format
        .default_track(TrackType::Audio)
        .and_then(|track| track.codec_params.as_ref()?.audio())
    {
        info.sample_rate = params.sample_rate.and_then(|value| value.try_into().ok());
        info.bit_depth = params
            .bits_per_sample
            .and_then(|value| value.try_into().ok());
        info.channels = params
            .channels
            .as_ref()
            .and_then(|channels| channels.count().try_into().ok());
    }
    if let Some(params) = format
        .default_track(TrackType::Video)
        .and_then(|track| track.codec_params.as_ref()?.video())
    {
        info.width = params.width.map(i32::from);
        info.height = params.height.map(i32::from);
    }
    if let Some(revision) = format.metadata().skip_to_latest() {
        let numbers = numbers(revision);
        info.track_number = numbers.track.map(|number| number.to_string());
        info.disc_number = numbers.disc.map(|number| number.to_string());
        for tag in tags(revision) {
            match tag {
                StandardTag::AlbumArtist(value) => info.album_artist = Some(value.to_string()),
                StandardTag::Genre(value) => info.genre = Some(value.to_string()),
                StandardTag::ReleaseYear(year) | StandardTag::RecordingYear(year) => {
                    info.year = Some(year.to_string());
                }
                StandardTag::ReleaseDate(date) | StandardTag::RecordingDate(date)
                    if info.year.is_none() =>
                {
                    info.year = date
                        .get(..4)
                        .filter(|year| year.bytes().all(|byte| byte.is_ascii_digit()))
                        .map(str::to_owned);
                }
                _ => {}
            }
        }
    }
    Ok(info)
}
