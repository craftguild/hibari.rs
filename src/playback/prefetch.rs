use super::{
    Entry, Media, Session, State,
    adaptive::Policy,
    buffer::{Cache, Lease, Origin},
};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Serialize, Clone, Copy)]
pub struct Prefix {
    pub index: usize,
    pub bytes: usize,
}

#[derive(Clone)]
pub struct Fetch {
    pub id: Uuid,
    lease: watch::Receiver<Option<Arc<Lease>>>,
    cancel: CancellationToken,
}

pub(super) struct Job {
    bytes: usize,
    fetch: Fetch,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.fetch.cancel.cancel();
    }
}

impl Fetch {
    pub async fn ready(mut self) -> Result<Arc<Lease>> {
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => anyhow::bail!("obsolete prefix"),
            result = self.lease.wait_for(Option::is_some) => Ok(result?.as_ref().unwrap().clone()),
        }
    }
}

struct Preparation {
    id: Uuid,
    session: Uuid,
    queue: Uuid,
    entry: Entry,
    target: usize,
    start: Instant,
    lease: Option<Arc<Lease>>,
    outcome: &'static str,
}

impl Preparation {
    fn log(&self, event: &'static str) {
        let bytes = self.lease.as_ref().map_or(0, |lease| lease.buffered());
        let transcode = self.lease.as_ref().and_then(|lease| lease.transcode_id());
        crate::logging::record!(INFO, Prefetch, event,
            prefetch_id = %self.id, session = %self.session, queue = %self.queue,
            occurrence = %self.entry.occurrence, media_id = self.entry.item.id,
            output = %self.entry.encoding, target_bytes = self.target, prepared_bytes = bytes,
            transcode_id = transcode.map(|id| id.to_string()),
            duration_ms = self.start.elapsed().as_millis() as u64, "Prefetch job"
        );
    }
}

impl Drop for Preparation {
    fn drop(&mut self) {
        self.log(self.outcome);
    }
}

impl Job {
    fn start(
        cache: Cache,
        mut job: Preparation,
        policy: &Policy,
        previous: Option<Arc<Lease>>,
    ) -> Self {
        let (sender, lease) = watch::channel(None);
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let slot = policy.slot.clone();
        let id = job.id;
        let bytes = job.target;
        job.log("started");
        tokio::spawn(async move {
            let prepare = async {
                let _permit = slot.acquire().await.unwrap();
                let media = Media::new(&job.entry.item, job.entry.encoding);
                let lease = Arc::new(cache.reserve(media, 0..bytes, Origin::Prefetch(id)));
                job.lease = Some(lease.clone());
                drop(previous);
                if lease.prepare().await.is_ok() {
                    sender.send_replace(Some(lease));
                    job.outcome = "ready";
                } else {
                    job.outcome = "failed";
                }
            };
            tokio::select! {
                biased;
                _ = stop.cancelled() => {}
                _ = prepare => {}
            }
        });
        Self {
            bytes,
            fetch: Fetch { id, lease, cancel },
        }
    }

    pub fn buffered(&self) -> usize {
        self.fetch
            .lease
            .borrow()
            .as_ref()
            .map_or(0, |lease| lease.buffered())
    }

    pub fn fetch(&self, bytes: usize) -> Result<Fetch> {
        ensure!(bytes > 0 && bytes <= self.bytes, "prefix outside plan");
        Ok(self.fetch.clone())
    }
}

fn estimated_bytes(entry: &Entry, seconds: usize) -> usize {
    let size = entry.output.size.unwrap_or(usize::MAX);
    let bytes = if let Some(bitrate) = entry.output.bitrate {
        (bitrate as usize * seconds).div_ceil(8)
    } else if entry.item.duration_ms > 0 {
        ((size as u128 * seconds as u128 * 1000) / entry.item.duration_ms as u128).min(size as u128)
            as usize
    } else {
        512_000
    };
    bytes.min(size)
}

impl Session {
    fn plan(&self, policies: &HashMap<String, Policy>, capacity: usize) -> Vec<Prefix> {
        let cursor = self.cursor;
        if cursor.repeat_one
            || cursor.waiting
            || cursor.seeking
            || !matches!(self.state, State::Ready | State::Playing | State::Ended)
        {
            return vec![];
        }
        let mut remaining = capacity;
        let mut result = Vec::new();
        let mut seen = HashSet::from([self.current().index]);
        for (offset, position) in self
            .timeline
            .upcoming(cursor.repeat_all)
            .take(5)
            .enumerate()
        {
            let step = offset + 1;
            let entry = self.timeline.entry(position);
            let index = entry.index.unwrap();
            if !seen.insert(entry.index) {
                continue;
            }
            let root = entry.item.root.as_str();
            let policy = &policies[root];
            if step > policy.count {
                continue;
            }
            let near_end = step == 1 && cursor.remaining_ms.is_some_and(|ms| ms <= 10_000);
            let seconds = policy.seconds * if near_end { 2 } else { 1 };
            let crossfade = step == 1
                && cursor.crossfade_seconds > 0
                && !self.current().output.video
                && !entry.output.video;
            let seconds = if crossfade {
                cursor.crossfade_seconds + 5
            } else {
                seconds
            };
            let bytes = estimated_bytes(&entry, seconds).min(remaining);
            if bytes > 0 {
                result.push(Prefix { index, bytes });
                remaining -= bytes;
            }
        }
        result
    }

    pub fn schedule(
        &mut self,
        cache: &Cache,
        policies: &HashMap<String, Policy>,
        blocked: &HashSet<String>,
        capacity: usize,
    ) {
        let upcoming = self.plan(policies, capacity);
        self.prefixes = upcoming
            .iter()
            .copied()
            .filter(|prefix| {
                self.cursor.can_prepare()
                    && self
                        .upcoming_entry(prefix.index)
                        .is_ok_and(|entry| !blocked.contains(&entry.item.root))
            })
            .collect();
        let current = self.current().index;
        let keep_current = self.state == State::Ready && !self.cursor.seeking;
        self.window.retain(|index, job| {
            if Some(*index) == current {
                return keep_current && job.buffered() != 0;
            }
            if self.prefixes.iter().any(|p| p.index == *index) {
                return job.fetch.lease.has_changed().is_ok() || job.buffered() > 0;
            }
            // Keep completed prefixes across a short playback startup, but stop any pending reads.
            !self.cursor.can_prepare()
                && upcoming.iter().any(|p| p.index == *index)
                && job.buffered() != 0
        });
        for prefix in &self.prefixes {
            if self
                .window
                .get(&prefix.index)
                .is_some_and(|job| job.bytes == prefix.bytes)
            {
                continue;
            }
            let previous = self
                .window
                .remove(&prefix.index)
                .and_then(|job| job.fetch.lease.borrow().clone());
            let entry = self.upcoming_entry(prefix.index).expect("planned entry");
            let policy = &policies[&entry.item.root];
            let job = Preparation {
                id: Uuid::new_v4(),
                session: self.id,
                queue: self.queue,
                entry,
                target: prefix.bytes,
                start: Instant::now(),
                lease: None,
                outcome: "cancelled",
            };
            self.window.insert(
                prefix.index,
                Job::start(cache.clone(), job, policy, previous),
            );
        }
    }
}
