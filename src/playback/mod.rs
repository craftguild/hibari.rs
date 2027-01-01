use crate::{
    catalog::{Catalog, browse::Filter},
    updates::Changes,
};
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

mod adaptive;
pub mod buffer;
mod edit;
mod media;
mod prefetch;
mod queue;
#[cfg(test)]
mod tests;
mod timeline;
pub mod traffic;
use adaptive::Policy;
pub(crate) use adaptive::{Attempt, Measurements, Reason};
use buffer::Cache;
pub use edit::{Edit, QueuePage, QueueRef};
pub use media::Media;
pub use prefetch::Prefix;
use prefetch::{Fetch, Job};
use queue::Selection;
pub use queue::{Entry, Settings, View};
pub use timeline::Position;
use timeline::Timeline;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Ready,
    Playing,
    Paused,
    Stopped,
    Ended,
    Failed,
}

pub struct Open {
    pub session: Uuid,
    pub revision: i64,
    pub selection: Filter,
    pub selected: Option<String>,
    pub settings: Settings,
}

pub struct Update {
    pub queue: Uuid,
    pub index: Option<usize>,
    pub occurrence: Position,
    pub state: State,
    pub sequence: u64,
    pub repeat_all: bool,
    pub repeat_one: bool,
    pub crossfade_seconds: usize,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub ahead_ms: u64,
    pub seeking: bool,
    pub waiting: bool,
    pub attempt: Option<Attempt>,
}

#[derive(serde::Serialize)]
struct Transition {
    id: usize,
    session: Uuid,
    queue: Uuid,
    index: Option<usize>,
    occurrence: String,
    from: Option<State>,
    to: State,
    utc_ms: u128,
}

struct Session {
    id: Uuid,
    queue: Uuid,
    selection: Selection,
    timeline: Timeline,
    sequence: u64,
    state: State,
    cursor: Cursor,
    last_seen: Instant,
    history: Vec<Transition>,
    measurements: Measurements,
    prefixes: Vec<Prefix>,
    window: HashMap<usize, Job>,
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    repeat_all: bool,
    repeat_one: bool,
    crossfade_seconds: usize,
    seeking: bool,
    waiting: bool,
    playing: bool,
    ahead_ms: u64,
    remaining_ms: Option<u64>,
}

impl Cursor {
    fn can_prepare(self) -> bool {
        self.playing
            && !self.seeking
            && !self.waiting
            && (self.ahead_ms >= 5000 || self.remaining_ms.is_some_and(|ms| self.ahead_ms >= ms))
    }
}

#[derive(Clone)]
pub struct Summary {
    pub session: Uuid,
    pub title: String,
    pub state: State,
    pub buffered: usize,
    pub limit: usize,
    pub prepared: usize,
    pub index: Option<usize>,
    pub count: usize,
    pub measurements: Measurements,
}

#[derive(Default)]
struct Store {
    sessions: HashMap<Uuid, Session>,
    policies: HashMap<String, Policy>,
}

#[derive(Clone)]
pub struct Playback {
    store: Arc<Mutex<Store>>,
    pub cache: Cache,
    capacity: usize,
}

impl Session {
    fn transition(&mut self, state: State, initial: bool) {
        if !initial && state == self.state {
            return;
        }
        self.record_transition(state, initial);
    }

    fn record_transition(&mut self, state: State, initial: bool) {
        self.history.push(Transition {
            id: self.history.len() + 1,
            session: self.id,
            queue: self.queue,
            index: self.current().index,
            occurrence: self.timeline.current.to_string(),
            from: (!initial).then_some(self.state),
            to: state,
            utc_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
        });
        self.state = state;
    }
}

impl Playback {
    pub fn new(capacity: usize, changes: Changes) -> Self {
        Self {
            store: Default::default(),
            cache: Cache::with_changes(capacity, changes),
            capacity,
        }
    }

    pub fn open(&self, catalog: &Catalog, mut open: Open) -> Result<View> {
        if open.selected.is_none() {
            open.selection.sort = None;
            open.settings.shuffle = false;
        }
        let library = catalog.snapshot();
        ensure!(library.revision == open.revision, "stale library");
        let items = library
            .matching(&open.selection)?
            .into_iter()
            .map(|item| Arc::new(item.clone()))
            .collect();
        let selected = open.selected.as_deref();
        let selection = Selection::new(items, selected, open.settings)?;
        let timeline = Timeline::new(selection.build(), selected, selection.items.len())?;
        let mut store = self.store.lock().unwrap();
        ensure!(
            catalog.snapshot().revision == open.revision,
            "stale library"
        );
        let old = store.sessions.remove(&open.session);
        let initial = old.is_none();
        let (history, state, measurements) = old
            .map(|s| (s.history, s.state, s.measurements))
            .unwrap_or_default();
        for item in &selection.items {
            store.policies.entry(item.root.clone()).or_default();
        }
        let mut session = Session {
            id: open.session,
            queue: Uuid::new_v4(),
            selection,
            timeline,
            sequence: 0,
            state,
            cursor: Cursor::default(),
            last_seen: Instant::now(),
            history,
            measurements,
            prefixes: Vec::new(),
            window: Default::default(),
        };
        session.record_transition(State::Ready, initial);
        store.sessions.insert(open.session, session);
        Ok(self.scheduled(&mut store, open.session))
    }

    pub fn configure(
        &self,
        id: Uuid,
        queue: Uuid,
        index: Option<usize>,
        occurrence: Position,
        settings: Settings,
    ) -> Result<View> {
        let mut store = self.store.lock().unwrap();
        let session = store.session(id, queue)?;
        let position = session.position(index, occurrence)?;
        let mut selection = session.selection.clone();
        selection.configure(session.timeline.anchor_id(position), settings);
        session.replace(selection, position)?;
        Ok(self.scheduled(&mut store, id))
    }

    pub fn view(&self, id: Uuid, queue: Uuid) -> Result<View> {
        Ok(self
            .store
            .lock()
            .unwrap()
            .session(id, queue)?
            .view(&self.cache))
    }

    fn scheduled(&self, store: &mut Store, id: Uuid) -> View {
        store.schedule(&self.cache, self.capacity);
        self.cache.traffic.changes.mark();
        store.sessions[&id].view(&self.cache)
    }

    pub fn update(&self, id: Uuid, update: Update) -> Result<View> {
        let mut store = self.store.lock().unwrap();
        let Store { sessions, policies } = &mut *store;
        let session = sessions
            .get_mut(&id)
            .filter(|session| session.queue == update.queue)
            .ok_or_else(|| anyhow::anyhow!("stale queue"))?;
        let position = session.position(update.index, update.occurrence)?;
        if update.sequence <= session.sequence {
            return Ok(session.view(&self.cache));
        }
        let item = session.timeline.entry(position).item;
        let changed = position != session.timeline.current;
        session.sequence = update.sequence;
        session.last_seen = Instant::now();
        let duration = update
            .duration_ms
            .filter(|ms| *ms > 0)
            .or_else(|| (item.duration_ms > 0).then_some(item.duration_ms as u64));
        if let Some(attempt) = update.attempt {
            session.measurements.observe(
                attempt,
                policies.get_mut(&item.root).unwrap(),
                session.last_seen,
                &item.root,
            );
        }
        session
            .timeline
            .advance(position, session.cursor.repeat_all);
        if session.cursor.repeat_all != update.repeat_all
            || session.cursor.repeat_one != update.repeat_one
        {
            session.timeline.reset_repeats();
        }
        session.cursor = Cursor {
            repeat_all: update.repeat_all,
            crossfade_seconds: update.crossfade_seconds,
            repeat_one: update.repeat_one && session.current().index.is_some(),
            seeking: update.seeking,
            waiting: update.waiting,
            playing: update.state == State::Playing,
            ahead_ms: update.ahead_ms,
            remaining_ms: duration.map(|ms| ms.saturating_sub(update.position_ms)),
        };
        // A crossfade hands over a playing session without a new startup.
        if changed && session.state == State::Playing && update.state == State::Playing {
            session.record_transition(State::Playing, false);
            return Ok(self.scheduled(&mut store, id));
        }
        if changed || session.state == State::Ended && update.state == State::Playing {
            session.transition(State::Ready, false);
        }
        session.transition(update.state, false);
        Ok(self.scheduled(&mut store, id))
    }

    pub fn prefix(
        &self,
        id: Uuid,
        queue: Uuid,
        index: usize,
        media: Media<'_>,
        bytes: usize,
    ) -> Result<Fetch> {
        let mut store = self.store.lock().unwrap();
        let session = store.session(id, queue)?;
        ensure!(
            session.prefixes.iter().any(|p| p.index == index),
            "stale prefix"
        );
        let entry = session.upcoming_entry(index)?;
        ensure!(
            entry.item.id == media.item.id
                && entry.item.version == media.item.version
                && entry.encoding == media.encoding,
            "wrong media"
        );
        session.window[&index].fetch(bytes)
    }

    pub fn close(&self, id: Uuid, queue: Uuid) -> bool {
        let mut store = self.store.lock().unwrap();
        if store.session(id, queue).is_err() {
            return false;
        }
        store.sessions.remove(&id);
        store.schedule(&self.cache, self.capacity);
        self.cache.traffic.changes.mark();
        true
    }

    pub fn expire(&self, catalog: &Catalog) {
        let mut store = self.store.lock().unwrap();
        let library = catalog.snapshot();
        let count = store.sessions.len();
        store.sessions.retain(|_, session| {
            session.last_seen.elapsed() < Duration::from_secs(120)
                && session
                    .selection
                    .items
                    .iter()
                    .chain(session.timeline.items().map(|entry| &entry.item))
                    .all(|item| {
                        library
                            .items
                            .get(&item.id)
                            .is_some_and(|known| item.version == known.version)
                    })
        });
        if store.sessions.len() != count {
            store.schedule(&self.cache, self.capacity);
            self.cache.traffic.changes.mark();
        }
    }

    pub fn summaries(&self) -> Vec<Summary> {
        self.store
            .lock()
            .unwrap()
            .sessions
            .values()
            .map(|s| Summary {
                session: s.id,
                title: s.current().item.title.clone(),
                state: s.state,
                buffered: s.window.values().map(Job::buffered).sum(),
                limit: self.capacity,
                prepared: s.window.values().filter(|job| job.buffered() > 0).count(),
                index: s.current().index,
                count: s.timeline.count(),
                measurements: s.measurements.clone(),
            })
            .collect()
    }
}

impl Store {
    fn session(&mut self, id: Uuid, queue: Uuid) -> Result<&mut Session> {
        self.sessions
            .get_mut(&id)
            .filter(|session| session.queue == queue)
            .ok_or_else(|| anyhow::anyhow!("stale queue"))
    }

    fn schedule(&mut self, cache: &Cache, capacity: usize) {
        let blocked: HashSet<_> = self
            .sessions
            .values()
            .filter(|session| {
                matches!(session.state, State::Ready | State::Playing)
                    && !session.cursor.can_prepare()
            })
            .map(|session| session.current().item.root.clone())
            .collect();
        for session in self.sessions.values_mut() {
            session.schedule(cache, &self.policies, &blocked, capacity);
        }
    }
}
