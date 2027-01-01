use crate::config::Profile;
use anyhow::{Context, Result, ensure};
use std::{fs::File, io::Write, path::Path};
use symphonia::core::{
    codecs::{
        audio::{AudioDecoderOptions, well_known::*},
        video::well_known::*,
    },
    common::Limit,
    formats::{FormatReader, TrackType, probe::Hint},
    io::{MediaSource, MediaSourceStream},
    meta::{MetadataOptions, MetadataRevision, StandardTag, StandardVisualKey, Visual},
};

mod encode;
mod encoding;
mod information;
pub use encoding::Encoding;
pub(crate) use information::{Information, information};

const COVER_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub struct Details {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub disc_number: Option<i64>,
    pub track_number: Option<i64>,
    pub duration_ms: i64,
    pub audio: String,
    pub video: String,
    pub convertible: bool,
    pub has_cover: bool,
}

pub fn mime(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "flac" => "audio/flac",
        "mp1" | "mp2" | "mp3" => "audio/mpeg",
        "wav" | "wave" => "audio/wav",
        "aiff" | "aif" => "audio/aiff",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "mka" => "audio/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "ts" | "m2ts" => "video/mp2t",
        _ => return None,
    })
}

fn reader(file: impl MediaSource + 'static, path: &Path) -> Result<Box<dyn FormatReader>> {
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let metadata = MetadataOptions::default().limit_visual_bytes(Limit::Maximum(COVER_LIMIT));
    let input = MediaSourceStream::new(Box::new(file), Default::default());
    Ok(symphonia::default::get_probe().probe(&hint, input, Default::default(), metadata)?)
}

fn artwork(revision: &MetadataRevision) -> Option<(&'static str, &Visual)> {
    let visuals = revision.media.visuals.iter().chain(
        revision
            .per_track
            .iter()
            .flat_map(|track| &track.metadata.visuals),
    );
    visuals
        .filter_map(|visual| {
            if visual.data.len() > COVER_LIMIT {
                return None;
            }
            let mime = match visual.data.as_ref() {
                [0xff, 0xd8, 0xff, ..] => "image/jpeg",
                [137, 80, 78, 71, 13, 10, 26, 10, ..] => "image/png",
                [
                    b'R',
                    b'I',
                    b'F',
                    b'F',
                    _,
                    _,
                    _,
                    _,
                    b'W',
                    b'E',
                    b'B',
                    b'P',
                    ..,
                ] => "image/webp",
                _ => return None,
            };
            Some((mime, visual))
        })
        .min_by_key(|(_, visual)| visual.usage != Some(StandardVisualKey::FrontCover))
}

pub fn cover(file: File, path: &Path) -> Result<Option<(&'static str, bytes::Bytes)>> {
    let mut format = reader(file, path)?;
    Ok(format
        .metadata()
        .skip_to_latest()
        .and_then(artwork)
        .map(|(mime, visual)| (mime, bytes::Bytes::copy_from_slice(&visual.data))))
}

pub fn inspect(file: File, path: &Path) -> Result<Details> {
    let mut format = reader(file, path)?;
    let mut details = Details::default();
    if let Some(track) = format.default_track(TrackType::Audio)
        && let Some(params) = track.codec_params.as_ref().and_then(|p| p.audio())
    {
        details.audio = match params.codec {
            CODEC_ID_FLAC => "FLAC",
            CODEC_ID_MP3 => "MP3",
            CODEC_ID_MP2 => "MP2",
            CODEC_ID_MP1 => "MP1",
            CODEC_ID_AAC => "AAC",
            CODEC_ID_ALAC => "ALAC",
            CODEC_ID_VORBIS => "Vorbis",
            CODEC_ID_OPUS => "Opus",
            _ if (CODEC_ID_PCM_S32LE..=CODEC_ID_PCM_MULAW).contains(&params.codec) => "PCM",
            _ => "Other",
        }
        .into();
        details.convertible = if params.codec == CODEC_ID_OPUS {
            params.channels.as_ref().is_some_and(|c| c.count() <= 2)
        } else {
            symphonia::default::get_codecs()
                .make_audio_decoder(params, &Default::default())
                .is_ok()
        };
    }
    if let Some(track) = format.default_track(TrackType::Video)
        && let Some(params) = track.codec_params.as_ref().and_then(|p| p.video())
    {
        details.video = match params.codec {
            CODEC_ID_H264 => "H.264",
            CODEC_ID_HEVC => "HEVC",
            CODEC_ID_VP9 => "VP9",
            CODEC_ID_VP8 => "VP8",
            CODEC_ID_AV1 => "AV1",
            _ => "Other",
        }
        .into();
    }
    details.duration_ms = format
        .tracks()
        .iter()
        .filter_map(|t| {
            let time = t.time_base?.calc_duration(t.duration?)?;
            i64::try_from(time.as_millis()).ok()
        })
        .max()
        .unwrap_or_default()
        .max(0);
    if let Some(revision) = format.metadata().skip_to_latest() {
        details.has_cover = artwork(revision).is_some();
        let numbers = information::numbers(revision);
        details.disc_number = numbers.disc;
        details.track_number = numbers.track;
        for tag in &revision.media.tags {
            match tag.std.as_ref() {
                Some(StandardTag::TrackTitle(value)) => details.title = value.to_string(),
                Some(StandardTag::Artist(value)) => details.artist = value.to_string(),
                Some(StandardTag::Album(value)) => details.album = value.to_string(),
                _ => {}
            }
        }
    }
    ensure!(
        !details.audio.is_empty() || !details.video.is_empty(),
        "no media tracks"
    );
    Ok(details)
}

pub fn transcode(
    file: impl MediaSource + 'static,
    path: &Path,
    profile: Profile,
    sink: impl Write,
) -> Result<()> {
    transcode_as(file, path, profile.into(), sink)
}

pub(crate) fn transcode_as(
    file: impl MediaSource + 'static,
    path: &Path,
    encoding: Encoding,
    sink: impl Write,
) -> Result<()> {
    let mut format = reader(file, path).context("probe")?;
    let track = format
        .default_track(TrackType::Audio)
        .context("no audio track")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .context("unknown audio codec")?;
    let id = track.id;
    let mut encoder = encode::Encoder::new(encoding, sink)?;
    if params.codec == CODEC_ID_OPUS {
        let channels = params
            .channels
            .as_ref()
            .context("missing Opus channel count")?
            .count();
        let layout = match channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            _ => anyhow::bail!("unsupported Opus channel layout"),
        };
        let mut decoder = opus::Decoder::new(48000, layout)?;
        let mut samples = vec![0.0; 5760 * channels];
        while let Some(packet) = format.next_packet()? {
            if packet.track_id != id {
                continue;
            }
            let frames = decoder.decode_float(&packet.data, &mut samples, false)?;
            let start = packet.trim_start.get() as usize;
            let end = frames.saturating_sub(packet.trim_end.get() as usize);
            if start < end {
                encoder.push(&samples[start * channels..end * channels], channels, 48000)?;
            }
        }
    } else {
        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default().gapless(true))?;
        let mut samples = Vec::<f32>::new();
        while let Some(packet) = format.next_packet()? {
            if packet.track_id != id {
                continue;
            }
            let buffer = decoder
                .decode(&packet)
                .with_context(|| format!("decode at {}", packet.pts.get()))?;
            samples.resize(buffer.samples_interleaved(), 0.0);
            buffer.copy_to_slice_interleaved(&mut samples);
            encoder.push(
                &samples,
                buffer.spec().channels().count(),
                buffer.spec().rate(),
            )?;
        }
    }
    encoder.finish()
}
