use super::*;
use crate::config::Profile;

// Each projection implements the generated trait, which checks every field's type at compile time.
macro_rules! fields {
    ($resolver:ident, $type:ty, $row:ident, { $($field:ident: $result:ty => $value:expr),+ $(,)? }) => {
        impl $resolver<(), Types, FieldError> for Fields {
            $(
                async fn $field<'a>(&'a self, _: FieldContext<'a, ()>, $row: &'a $type) -> Result<$result> {
                    Ok($value)
                }
            )+
        }
    };
}

fn count(value: usize) -> Result<i32> {
    value
        .try_into()
        .map_err(|_| FieldError::public("Value exceeds the supported range.").code("OUT_OF_RANGE"))
}

fn profile(encoding: Encoding) -> String {
    match encoding.profile() {
        Profile::Original => "original",
        Profile::Mp3 => "mp3",
        Profile::Opus => "opus",
    }
    .into()
}

fields!(LibraryPageResolver, Page<Item>, page, {
    revision: String => page.revision.to_string(),
    total: i32 => count(page.total)?,
    page: i32 => count(page.page)?,
    items: Vec<Item> => page.rows.clone(),
});

fields!(NavigationPageResolver, Page<Node>, page, {
    revision: String => page.revision.to_string(),
    total: i32 => count(page.total)?,
    nodes: Vec<Node> => page.rows.clone(),
});

fields!(NavigationNodeResolver, Node, node, {
    id: String => node.id.clone(),
    name: String => node.name.clone(),
    has_children: bool => node.has_children,
});

fields!(ItemResolver, Item, item, {
    id: Id => Id::new(item.id.clone()),
    version: String => item.version.clone(),
    title: String => item.title.clone(),
    artist: String => item.artist.clone(),
    album: String => item.album.clone(),
    folder: String => item.folder.clone(),
    audio: String => item.audio.clone(),
    video: String => item.video.clone(),
    mime: String => item.mime.clone(),
    bytes: String => item.bytes.to_string(),
    duration_ms: String => item.duration_ms.to_string(),
    convertible: bool => item.convertible,
    has_cover: Option<bool> => item.has_cover,
});

fields!(PlaybackResolver, View, view, {
    id: Id => Id::new(view.id.to_string()),
    count: i32 => count(view.count)?,
    can_shuffle: bool => view.can_shuffle,
    index: Option<i32> => view.current.index.map(count).transpose()?,
    current: Entry => view.current.clone(),
    previous: Option<Entry> => view.previous.clone(),
    next: Option<Entry> => view.next.clone(),
    prefixes: Vec<(playback::Prefix, Entry)> => view.prefixes.clone(),
});

fields!(EntryResolver, Entry, entry, {
    occurrence: Id => Id::new(entry.occurrence.to_string()),
    index: Option<i32> => entry.index.map(count).transpose()?,
    item: Item => (*entry.item).clone(),
    profile: String => profile(entry.encoding),
    url: String => entry.url(),
    mime: String => entry.output.mime.clone(),
    size: Option<String> => entry.output.size.map(|size| size.to_string()),
    bitrate: Option<i32> => entry.output.bitrate.map(|rate| rate as i32),
    video: bool => entry.output.video,
});

fields!(QueuePageResolver, playback::QueuePage, page, {
    items: Vec<Entry> => page.items.clone(),
    next: Option<Id> => page.next.map(|pos| Id::new(pos.to_string())),
});

fields!(QueueRowResolver, Entry, entry, {
    occurrence: Id => Id::new(entry.occurrence.to_string()),
    manual: bool => entry.occurrence.manual(),
    item: Item => (*entry.item).clone(),
});

fields!(TrackInformationResolver, Information, info, {
    available: bool => info.available,
    album_artist: Option<String> => info.album_artist.clone(),
    year: Option<String> => info.year.clone(),
    genre: Option<String> => info.genre.clone(),
    track_number: Option<String> => info.track_number.clone(),
    disc_number: Option<String> => info.disc_number.clone(),
    sample_rate: Option<i32> => info.sample_rate,
    bit_depth: Option<i32> => info.bit_depth,
    channels: Option<i32> => info.channels,
    width: Option<i32> => info.width,
    height: Option<i32> => info.height,
});

fields!(PrefixResolver, (playback::Prefix, Entry), target, {
    index: i32 => count(target.0.index)?,
    bytes: String => target.0.bytes.to_string(),
    entry: Entry => target.1.clone(),
});

fields!(UpdatesResolver, (i64, u64), updates, {
    revision: String => updates.0.to_string(),
    status_revision: String => updates.1.to_string(),
});

fields!(StatusResolver, Status, status, {
    start_immediately: bool => status.start_immediately,
    revision: String => status.revision.to_string(),
    default_profile: String => status.default_profile.clone(),
    dlna_endpoints: Vec<crate::dlna::addresses::Endpoint> => status.dlna_endpoints.clone(),
    count: i32 => count(status.count)?,
    bytes: String => status.bytes.to_string(),
    sources: Vec<Scan> => status.sources.clone(),
    sessions: Vec<Summary> => status.sessions.clone(),
    peers: Vec<Peer> => status.peers.clone(),
    traffic: Totals => status.traffic.clone(),
});

fields!(DlnaEndpointResolver, crate::dlna::addresses::Endpoint, endpoint, {
    interface: String => endpoint.interface.clone(),
    address: String => endpoint.address.clone(),
    device: Option<String> => endpoint.device.clone(),
    playlist: Option<String> => endpoint.playlist.clone(),
});

fields!(SourceResolver, Scan, source, {
    root: String => source.root.clone(),
    state: String => source.state.into(),
    count: i32 => count(source.count)?,
});

fields!(SessionResolver, Summary, session, {
    session: Id => Id::new(session.session.to_string()),
    title: String => session.title.clone(),
    state: PlaybackState => match session.state {
        playback::State::Ready => PlaybackState::Ready,
        playback::State::Playing => PlaybackState::Playing,
        playback::State::Paused => PlaybackState::Paused,
        playback::State::Stopped => PlaybackState::Stopped,
        playback::State::Ended => PlaybackState::Ended,
        playback::State::Failed => PlaybackState::Failed,
    },
    buffered: String => session.buffered.to_string(),
    limit: String => session.limit.to_string(),
    prepared: i32 => count(session.prepared)?,
    index: Option<i32> => session.index.map(count).transpose()?,
    count: i32 => count(session.count)?,
    first_ms: Option<String> => session.measurements.first_ms.map(|value| value.to_string()),
    skip_ms: Option<String> => session.measurements.skip_ms.map(|value| value.to_string()),
    stalls: String => session.measurements.stalls.to_string(),
    stall_ms: String => session.measurements.stall_ms.to_string(),
});

fields!(PeerResolver, Peer, peer, {
    name: String => peer.name.clone(),
    address: String => peer.address.clone(),
    role: String => peer.role.into(),
    active: i32 => count(peer.active)?,
});

fields!(TrafficResolver, Totals, traffic, {
    read: String => traffic.read.to_string(),
    delivered: String => traffic.delivered.to_string(),
    dlna_first_ms: Option<String> => traffic.dlna_first_ms.map(|value| value.to_string()),
});
