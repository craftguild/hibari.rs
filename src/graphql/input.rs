use super::*;
use crate::catalog::browse::{Sort, SortKey};
use crate::config::Profile;

pub fn optional<T>(input: Input<T>) -> Option<T> {
    match input {
        Input::Value(value) => Some(value),
        Input::Undefined | Input::Null => None,
    }
}

pub fn index(input: Input<i32>) -> Result<Option<usize>> {
    optional(input)
        .map(|value| value.try_into().map_err(|_| invalid()))
        .transpose()
}

pub fn id(value: Id) -> Result<Uuid> {
    value.as_str().parse().map_err(|_| invalid())
}

pub fn position(value: Id) -> Result<playback::Position> {
    value.as_str().parse().map_err(|_| invalid())
}

pub fn queue_ref(input: QueueRef) -> Result<playback::QueueRef> {
    Ok(playback::QueueRef {
        session: id(input.session)?,
        queue: id(input.queue)?,
        current: position(input.current)?,
    })
}

pub fn selection(input: LibraryInput) -> Result<Filter> {
    Ok(Filter {
        search: input.search,
        folder: optional(input.folder),
        artist: optional(input.artist),
        music_only: input.music_only,
        page: input.page.try_into().map_err(|_| invalid())?,
        sort: optional(input.sort).map(|sort| Sort {
            key: match sort.key {
                LibrarySortKey::Title => SortKey::Title,
                LibrarySortKey::Album => SortKey::Album,
                LibrarySortKey::Artist => SortKey::Artist,
                LibrarySortKey::Duration => SortKey::Duration,
            },
            descending: matches!(sort.direction, LibrarySortDirection::Desc),
        }),
    })
}

pub fn settings(input: AudioInput, shuffle: bool, music_only: bool) -> Result<Settings> {
    let audio = match (input.format, optional(input.mode), optional(input.value)) {
        (AudioFormat::Original, None, None) => Encoding::Original,
        (AudioFormat::Mp3, Some(mode), Some(value)) => {
            Encoding::new(Profile::Mp3, mode == BitrateMode::Variable, value).ok_or_else(invalid)?
        }
        (AudioFormat::Opus, Some(mode), Some(value)) => {
            Encoding::new(Profile::Opus, mode == BitrateMode::Variable, value)
                .ok_or_else(invalid)?
        }
        _ => return Err(invalid()),
    };
    Ok(Settings {
        audio,
        shuffle,
        music_only,
    })
}

fn number(s: String) -> Result<u64> {
    s.parse().map_err(|_| invalid())
}

fn attempt(input: AttemptInput) -> Result<playback::Attempt> {
    Ok(playback::Attempt {
        id: number(input.id)?,
        reason: match input.reason {
            StartReason::Initial => playback::Reason::Initial,
            StartReason::Skip => playback::Reason::Skip,
            StartReason::Automatic => playback::Reason::Automatic,
            StartReason::Reconfigure => playback::Reason::Reconfigure,
        },
        start_ms: optional(input.start_ms).map(number).transpose()?,
        stalls: number(input.stalls)?,
        stall_ms: number(input.stall_ms)?,
    })
}

pub fn update(input: PlaybackUpdate) -> Result<playback::Update> {
    let crossfade_seconds = optional(input.crossfade_seconds).unwrap_or_default();
    if !(0..=15).contains(&crossfade_seconds) {
        return Err(invalid());
    }
    Ok(playback::Update {
        crossfade_seconds: crossfade_seconds as usize,
        queue: id(input.queue)?,
        index: index(input.index)?,
        occurrence: position(input.occurrence)?,
        state: match input.state {
            PlaybackState::Ready => playback::State::Ready,
            PlaybackState::Playing => playback::State::Playing,
            PlaybackState::Paused => playback::State::Paused,
            PlaybackState::Stopped => playback::State::Stopped,
            PlaybackState::Ended => playback::State::Ended,
            PlaybackState::Failed => playback::State::Failed,
        },
        sequence: number(input.sequence)?,
        repeat_all: input.repeat_all,
        repeat_one: input.repeat_one,
        position_ms: number(input.position_ms)?,
        duration_ms: optional(input.duration_ms).map(number).transpose()?,
        ahead_ms: number(input.ahead_ms)?,
        seeking: input.seeking,
        waiting: input.waiting,
        attempt: optional(input.attempt).map(attempt).transpose()?,
    })
}
