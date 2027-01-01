use super::{Media, traffic::Traffic};
use crate::{
    catalog::{Item, scan},
    codec::Encoding,
};
use anyhow::{Result, ensure};
use bytes::{Bytes, BytesMut};
use std::{
    collections::{HashMap, VecDeque},
    io,
    ops::Range,
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
};
use tokio::sync::Notify;
use uuid::Uuid;

const BLOCK: usize = 32 * 1024;
mod producer;

#[derive(Clone, Copy)]
pub enum Origin {
    Request(Uuid, &'static str),
    Prefetch(Uuid),
}

#[derive(Clone)]
pub struct Cache {
    sources: Arc<Mutex<HashMap<String, Vec<Weak<Source>>>>>,
    capacity: usize,
    pub traffic: Arc<Traffic>,
}

struct Source {
    transcode_id: OnceLock<Uuid>,
    item: Item,
    encoding: Encoding,
    traffic: Arc<Traffic>,
    state: Mutex<State>,
    demand: Condvar,
    ready: Notify,
}

struct State {
    start: usize,
    end: usize,
    capacity: usize,
    blocks: VecDeque<Bytes>,
    leases: HashMap<Uuid, Range<usize>>,
    finished: bool,
    failed: bool,
    cancelled: bool,
}

pub struct Lease {
    source: Arc<Source>,
    id: Uuid,
    origin: Origin,
}

impl Cache {
    #[cfg(test)]
    pub fn new(capacity: usize) -> Self {
        Self::with_changes(capacity, Default::default())
    }

    pub fn with_changes(capacity: usize, changes: crate::updates::Changes) -> Self {
        Self {
            sources: Default::default(),
            capacity,
            traffic: Arc::new(Traffic::new(changes)),
        }
    }

    pub fn stream(
        &self,
        media: Media<'_>,
        bytes: Range<usize>,
        ahead: usize,
        origin: Origin,
    ) -> Lease {
        let end = bytes.start.saturating_add(ahead).min(bytes.end);
        self.reserve(media, bytes.start..end, origin)
    }

    pub fn reserve(&self, media: Media<'_>, range: Range<usize>, origin: Origin) -> Lease {
        let key = key(media);
        let mut sources = self.sources.lock().unwrap();
        sources.retain(|_, group| {
            group.retain(|source| source.strong_count() != 0);
            !group.is_empty()
        });
        let group = sources.entry(key).or_default();
        for source in group.iter().filter_map(Weak::upgrade) {
            let mut state = source.state.lock().unwrap();
            if !state.leases.is_empty() && range.start <= state.end && state.fits(&range, None) {
                let id = Uuid::new_v4();
                state.leases.insert(id, range);
                source.demand.notify_one();
                drop(state);
                return Lease { source, id, origin };
            }
        }
        let lease = Lease::start(media, range, self.capacity, self.traffic.clone(), origin);
        group.push(Arc::downgrade(&lease.source));
        lease
    }

    pub fn length(&self, media: Media<'_>) -> Option<usize> {
        media.direct_size().or_else(|| {
            self.sources
                .lock()
                .unwrap()
                .get(&key(media))?
                .iter()
                .filter_map(Weak::upgrade)
                .find_map(|source| source.state.lock().unwrap().length())
        })
    }
}

fn key(media: Media<'_>) -> String {
    format!(
        "{}-{}-{:?}",
        media.item.id, media.item.version, media.encoding
    )
}

impl Lease {
    fn start(
        media: Media<'_>,
        range: Range<usize>,
        capacity: usize,
        traffic: Arc<Traffic>,
        origin: Origin,
    ) -> Self {
        Self::start_with(media, range, capacity, traffic, origin, scan::open)
    }

    fn start_with<R: symphonia::core::io::MediaSource + 'static>(
        media: Media<'_>,
        range: Range<usize>,
        capacity: usize,
        traffic: Arc<Traffic>,
        origin: Origin,
        open: impl FnOnce(&Item) -> Result<R> + Send + 'static,
    ) -> Self {
        let id = Uuid::new_v4();
        let start = media.origin(range.start);
        let source = Arc::new(Source {
            transcode_id: OnceLock::new(),
            item: media.item.clone(),
            encoding: media.encoding,
            traffic,
            state: Mutex::new(State {
                start,
                end: start,
                capacity,
                blocks: VecDeque::new(),
                leases: HashMap::from([(id, range)]),
                finished: false,
                failed: false,
                cancelled: false,
            }),
            demand: Condvar::new(),
            ready: Notify::new(),
        });
        let producer = source.clone();
        tokio::task::spawn_blocking(move || producer.run(start, origin, open));
        Self { source, id, origin }
    }

    pub fn transcode_id(&self) -> Option<Uuid> {
        self.source.transcode_id.get().copied()
    }

    pub fn length(&self) -> Option<usize> {
        self.source.state.lock().unwrap().length()
    }

    pub async fn measure(
        cache: &Cache,
        media: Media<'_>,
        request_id: Uuid,
    ) -> Result<(usize, Self)> {
        let capacity = cache.capacity;
        let mut lease = cache.reserve(media, 0..capacity, Origin::Request(request_id, "measure"));
        let mut start = 0;
        loop {
            lease.prepare().await?;
            if let Some(length) = lease.length() {
                return Ok((length, lease));
            }
            start += capacity / 2;
            let range = start..start.saturating_add(capacity);
            if !lease.resize(range.clone()) {
                // Another reader still needs the beginning of the shared window.
                lease = Self::start(
                    media,
                    range,
                    capacity,
                    cache.traffic.clone(),
                    Origin::Request(request_id, "restart"),
                );
            }
        }
    }

    pub fn contains(&self, start: usize) -> bool {
        let state = self.source.state.lock().unwrap();
        state.start <= start && start < state.end
    }
}

impl State {
    fn fits(&self, range: &Range<usize>, replacing: Option<Uuid>) -> bool {
        if self.failed || range.start < self.start {
            return false;
        }
        let mut span = range.clone();
        for (id, window) in &self.leases {
            if Some(*id) != replacing {
                span.start = span.start.min(window.start);
                span.end = span.end.max(window.end);
            }
        }
        span.len() <= self.capacity
    }

    fn length(&self) -> Option<usize> {
        (self.finished && !self.failed).then_some(self.end)
    }

    fn discard(&mut self) {
        let minimum = self
            .leases
            .values()
            .map(|r| r.start)
            .min()
            .unwrap_or(self.end);
        while let Some(block) = self.blocks.front() {
            if self.start + block.len() > minimum {
                break;
            }
            self.start += block.len();
            self.blocks.pop_front();
        }
    }
}

impl Lease {
    pub fn resize(&self, range: Range<usize>) -> bool {
        let mut state = self.source.state.lock().unwrap();
        if !state.fits(&range, Some(self.id)) {
            return false;
        }
        state.leases.insert(self.id, range);
        state.discard();
        self.source.demand.notify_one();
        true
    }

    pub fn buffered(&self) -> usize {
        let state = self.source.state.lock().unwrap();
        let range = &state.leases[&self.id];
        state.end.min(range.end).saturating_sub(range.start)
    }

    pub fn prefix(&self, range: Range<usize>) -> Bytes {
        let state = self.source.state.lock().unwrap();
        let mut prefix = BytesMut::with_capacity(range.len());
        let mut position = state.start;
        for block in &state.blocks {
            let start = range.start.saturating_sub(position).min(block.len());
            let end = range.end.saturating_sub(position).min(block.len());
            prefix.extend_from_slice(&block[start..end]);
            position += block.len();
            if position >= range.end {
                break;
            }
        }
        prefix.freeze()
    }

    pub async fn prepare(&self) -> Result<usize> {
        loop {
            let ready = self.source.ready.notified();
            {
                let state = self.source.state.lock().unwrap();
                let range = &state.leases[&self.id];
                ensure!(!state.failed, "conversion failed");
                if state.finished || state.end >= range.end {
                    return Ok(state.end.min(range.end).saturating_sub(range.start));
                }
            }
            ready.await;
        }
    }

    pub async fn next(
        &mut self,
        offset: usize,
        limit: usize,
        ahead: usize,
    ) -> io::Result<Option<Bytes>> {
        if offset >= limit {
            return Ok(None);
        }
        let range = offset..offset.saturating_add(ahead).min(limit);
        if !self.resize(range.clone()) {
            // A slow reader can retain the prefix after a rolling reader moves on.
            let source = &self.source;
            if source.state.lock().unwrap().failed {
                return Err(io::Error::other("media unavailable"));
            }
            let media = Media::new(&source.item, source.encoding);
            let origin = match self.origin {
                Origin::Request(id, _) => Origin::Request(id, "restart"),
                origin => origin,
            };
            *self = Self::start(media, range, ahead, source.traffic.clone(), origin);
        }
        loop {
            let ready = self.source.ready.notified();
            {
                let state = self.source.state.lock().unwrap();
                if state.failed {
                    return Err(io::Error::other("media unavailable"));
                }
                if offset < state.end {
                    let mut position = state.start;
                    for block in &state.blocks {
                        if position + block.len() > offset {
                            let start = offset - position;
                            return Ok(Some(
                                block.slice(start..(limit - position).min(block.len())),
                            ));
                        }
                        position += block.len();
                    }
                }
                if state.finished {
                    return Ok(None);
                }
            }
            ready.await;
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.source.state.lock().unwrap();
        state.leases.remove(&self.id);
        state.discard();
        self.source.demand.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Profile;
    use std::{
        io::{Cursor, Read, Seek, SeekFrom},
        time::Duration,
    };
    use symphonia::core::io::MediaSource;
    use tokio::{sync::oneshot, time::timeout};

    struct Slow {
        data: Cursor<Vec<u8>>,
        gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    }

    impl Read for Slow {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some((started, release)) = self.gate.take() {
                started.send(()).unwrap();
                let _ = release.blocking_recv();
            }
            self.data.read(buf)
        }
    }

    impl Seek for Slow {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            self.data.seek(position)
        }
    }

    impl MediaSource for Slow {
        fn is_seekable(&self) -> bool {
            true
        }
        fn byte_len(&self) -> Option<u64> {
            Some(self.data.get_ref().len() as u64)
        }
    }

    #[tokio::test]
    async fn current_playback_progresses_while_a_later_read_is_blocked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Music");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("Current.wav"),
            include_bytes!("../../tests/fixtures/silent.wav"),
        )
        .unwrap();
        let catalog = crate::catalog::Catalog::open(&temp.path().join("test.sqlite"))
            .await
            .unwrap();
        let config = crate::config::Config {
            home: temp.path().join("config"),
            directories: vec![root],
            ..Default::default()
        };
        scan::refresh(&catalog, &config, &Default::default())
            .await
            .unwrap();
        let snapshot = catalog.snapshot();
        let item = snapshot.items.values().next().unwrap();
        let mut later = item.clone();
        later.id = "later".into();
        let cache = Cache::new(1024 * 1024);
        let (started, entered) = oneshot::channel();
        let (release, gate) = oneshot::channel();
        let origin = Origin::Request(Uuid::new_v4(), "stream");
        let lease = Lease::start_with(
            Media::new(&later, Profile::Original),
            0..1024,
            cache.capacity,
            cache.traffic.clone(),
            origin,
            |_| {
                Ok(Slow {
                    data: Cursor::new(vec![0; 1024 * 1024]),
                    gate: Some((started, gate)),
                })
            },
        );
        let source = lease.source.clone();
        timeout(Duration::from_secs(3), async {
            entered.await.unwrap();
            let current = Media::new(item, Profile::Mp3);
            let prefix = cache.reserve(current, 0..512, origin);
            assert_eq!(prefix.prepare().await.unwrap(), 512);
            let mut stream = cache.stream(current, 512..usize::MAX, 32768, origin);
            assert!(Arc::ptr_eq(&stream.source, &prefix.source));
            drop(prefix);
            assert!(
                !stream
                    .next(512, usize::MAX, 32768)
                    .await
                    .unwrap()
                    .unwrap()
                    .is_empty()
            );
            drop(lease);
            release.send(()).unwrap();
            loop {
                let ready = source.ready.notified();
                if source.state.lock().unwrap().finished {
                    break;
                }
                ready.await;
            }
            assert_eq!(source.state.lock().unwrap().end, 0);
        })
        .await
        .unwrap();
    }
}
