use super::{Entry, Playback, Position, Session, State, Store, View};
use crate::catalog::{Catalog, Item, browse::Filter};
use anyhow::{Result, ensure};
use std::{sync::Arc, time::Instant};
use uuid::Uuid;

pub struct QueueRef {
    pub session: Uuid,
    pub queue: Uuid,
    pub current: Position,
}

pub struct QueuePage {
    pub items: Vec<Entry>,
    pub next: Option<Position>,
}

pub enum Edit {
    Enqueue { id: String, version: String },
    Remove(Position),
    Jump(Position),
}

impl Session {
    pub(super) fn renew(&mut self) {
        self.queue = Uuid::new_v4();
        self.sequence = 0;
        self.last_seen = Instant::now();
        self.window.clear();
        self.prefixes.clear();
    }

    pub(super) fn position(&self, index: Option<usize>, pos: Position) -> Result<Position> {
        ensure!(
            pos == self.timeline.current
                || self.timeline.previous(self.cursor.repeat_all) == Some(pos)
                || self.timeline.ahead(pos, self.cursor.repeat_all),
            "stale position"
        );
        ensure!(
            index.is_none() || self.timeline.index(pos) == index,
            "stale position"
        );
        Ok(pos)
    }

    pub(super) fn upcoming_entry(&self, index: usize) -> Result<Entry> {
        self.timeline
            .upcoming(self.cursor.repeat_all)
            .take(5)
            .find(|&pos| self.timeline.index(pos) == Some(index))
            .map(|pos| self.timeline.entry(pos))
            .ok_or_else(|| anyhow::anyhow!("stale prefix"))
    }

    fn page(&self, after: Option<Position>) -> Result<QueuePage> {
        let current = self.timeline.current;
        if self.cursor.repeat_one {
            ensure!(after.is_none(), "stale position");
            return Ok(QueuePage {
                items: vec![self.current()],
                next: None,
            });
        }
        if let Some(pos) = after {
            ensure!(
                self.timeline.ahead(pos, self.cursor.repeat_all),
                "stale position"
            );
        }
        let mut items = Vec::with_capacity(50);
        if after.is_none() {
            items.push(self.timeline.entry(current));
        }
        let mut upcoming = self
            .timeline
            .after(after.unwrap_or(current), self.cursor.repeat_all);
        items.extend(
            upcoming
                .by_ref()
                .take(50 - items.len())
                .map(|pos| self.timeline.entry(pos)),
        );
        let next = upcoming
            .next()
            .and_then(|_| items.last())
            .map(|entry| entry.occurrence);
        Ok(QueuePage { items, next })
    }

    fn edit_position(&mut self, pos: Position, jump: bool) -> Result<()> {
        ensure!(
            !self.cursor.repeat_one && self.timeline.ahead(pos, self.cursor.repeat_all),
            "stale position"
        );
        let state = if jump {
            self.timeline.advance(pos, self.cursor.repeat_all);
            self.cursor = super::Cursor {
                repeat_all: self.cursor.repeat_all,
                ..Default::default()
            };
            State::Ready
        } else {
            self.timeline.remove(pos);
            self.state
        };
        self.renew();
        self.record_transition(state, false);
        Ok(())
    }
}

impl Store {
    fn enqueue(
        &mut self,
        input: &QueueRef,
        items: Vec<Arc<Item>>,
        empty_error: &'static str,
    ) -> Result<()> {
        let session = self.checked_session(input)?;
        let settings = session.selection.settings;
        let entries: Vec<_> = items
            .into_iter()
            .filter_map(|item| Entry::new(item, settings, 0))
            .filter(|entry| entry.index.is_some())
            .collect();
        ensure!(!entries.is_empty(), empty_error);
        session.cursor.repeat_one = false;
        session.timeline.enqueue(entries);
        session.renew();
        session.record_transition(session.state, false);
        Ok(())
    }

    fn checked_session(&mut self, input: &QueueRef) -> Result<&mut Session> {
        let session = self.session(input.session, input.queue)?;
        ensure!(session.timeline.current == input.current, "stale position");
        Ok(session)
    }
}

impl Playback {
    pub fn queue_page(&self, input: &QueueRef, after: Option<Position>) -> Result<QueuePage> {
        self.store
            .lock()
            .unwrap()
            .checked_session(input)?
            .page(after)
    }

    pub fn edit(&self, catalog: &Catalog, input: &QueueRef, edit: Edit) -> Result<View> {
        let mut store = self.store.lock().unwrap();
        match edit {
            Edit::Enqueue { id, version } => {
                let snapshot = catalog.snapshot();
                let item = snapshot
                    .items
                    .get(&id)
                    .filter(|item| item.version == version)
                    .ok_or_else(|| anyhow::anyhow!("stale library"))?;
                store.enqueue(input, vec![Arc::new(item.clone())], "unsupported selection")?;
                store.policies.entry(item.root.clone()).or_default();
            }
            Edit::Jump(pos) | Edit::Remove(pos) => {
                store
                    .checked_session(input)?
                    .edit_position(pos, matches!(edit, Edit::Jump(_)))?;
            }
        }
        Ok(self.scheduled(&mut store, input.session))
    }

    pub fn enqueue_group(
        &self,
        catalog: &Catalog,
        input: &QueueRef,
        revision: i64,
        mut selection: Filter,
    ) -> Result<View> {
        let snapshot = catalog.snapshot();
        ensure!(snapshot.revision == revision, "stale library");
        selection.sort = None;
        let items: Vec<_> = snapshot
            .matching(&selection)?
            .into_iter()
            .filter(|item| !selection.music_only || item.video.is_empty())
            .map(|item| Arc::new(item.clone()))
            .collect();
        let mut store = self.store.lock().unwrap();
        ensure!(catalog.snapshot().revision == revision, "stale library");
        let roots: std::collections::HashSet<_> =
            items.iter().map(|item| item.root.clone()).collect();
        store.enqueue(input, items, "empty group")?;
        for root in roots {
            store.policies.entry(root).or_default();
        }
        Ok(self.scheduled(&mut store, input.session))
    }
}
