use super::{Cursor, Media, Session, State, buffer::Cache, media::Output, prefetch::Prefix};
use crate::{catalog::Item, codec::Encoding};
use anyhow::{Result, ensure};
use rand::seq::SliceRandom;
use std::sync::Arc;
use uuid::Uuid;

use super::timeline::Position;

#[derive(Clone)]
pub struct Entry {
    pub item: Arc<Item>,
    pub index: Option<usize>,
    pub encoding: Encoding,
    pub output: Output,
    pub occurrence: Position,
}

impl Entry {
    pub fn url(&self) -> String {
        format!(
            "/player/media/{}/{}/{}",
            self.item.id, self.item.version, self.encoding
        )
    }

    pub(super) fn new(item: Arc<Item>, settings: Settings, index: usize) -> Option<Self> {
        let encoding = settings.audio.browser_output(&item);
        let media = Media::new(&item, encoding);
        if !media.available() {
            return None;
        }
        let output = media.output(media.direct_size());
        let visible = !settings.music_only || !output.video;
        Some(Self {
            item,
            index: visible.then_some(index),
            encoding,
            output,
            occurrence: Position::base(index),
        })
    }
}

pub struct View {
    pub id: Uuid,
    pub count: usize,
    pub can_shuffle: bool,
    pub current: Entry,
    pub previous: Option<Entry>,
    pub next: Option<Entry>,
    pub prefixes: Vec<(Prefix, Entry)>,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub audio: Encoding,
    pub music_only: bool,
    pub shuffle: bool,
}

// Keep the selection and its order so filters can be reversed without reshuffling.
#[derive(Clone)]
pub(super) struct Selection {
    pub items: Vec<Arc<Item>>,
    order: Vec<usize>,
    pub settings: Settings,
}

impl Selection {
    pub fn new(items: Vec<Arc<Item>>, selected: Option<&str>, settings: Settings) -> Result<Self> {
        let mut selection = Self {
            order: (0..items.len()).collect(),
            items,
            settings,
        };
        if let Some(selected) = selected {
            ensure!(
                selection
                    .items
                    .iter()
                    .any(|item| item.id == selected
                        && (!settings.music_only || item.video.is_empty())),
                "invalid selection"
            );
            if settings.shuffle {
                selection.shuffle(selected);
            }
        }
        Ok(selection)
    }

    fn shuffle(&mut self, selected: &str) {
        if let Some(index) = self
            .order
            .iter()
            .position(|&i| self.items[i].id == selected)
        {
            self.order.swap(0, index);
            self.order[1..].shuffle(&mut rand::rng());
        }
    }

    pub fn configure(&mut self, selected: &str, settings: Settings) {
        if settings.shuffle != self.settings.shuffle {
            if settings.shuffle {
                self.shuffle(selected);
            } else {
                self.order.sort_unstable();
            }
        }
        self.settings = settings;
    }

    pub fn build(&self) -> Vec<Entry> {
        let mut visible = 0;
        self.order
            .iter()
            .filter_map(|&index| {
                let entry = Entry::new(self.items[index].clone(), self.settings, visible)?;
                visible += usize::from(entry.index.is_some());
                Some(entry)
            })
            .collect()
    }
}

impl Session {
    pub fn current(&self) -> Entry {
        self.timeline.entry(self.timeline.current)
    }

    pub fn view(&self, cache: &Cache) -> View {
        let get = |position| {
            let mut entry = self.timeline.entry(position);
            entry.output.size = cache.length(Media::new(&entry.item, entry.encoding));
            entry
        };
        let current = self.timeline.current;
        let upcoming: Vec<_> = self
            .timeline
            .upcoming(self.cursor.repeat_all)
            .take(5)
            .collect();
        View {
            id: self.queue,
            count: self.timeline.count(),
            can_shuffle: self.timeline.can_shuffle(),
            current: get(current),
            previous: self.timeline.previous(self.cursor.repeat_all).map(get),
            next: upcoming.first().copied().map(get),
            prefixes: self
                .prefixes
                .iter()
                .filter_map(|p| {
                    upcoming
                        .iter()
                        .find(|&&pos| self.timeline.index(pos) == Some(p.index))
                        .map(|&pos| (*p, get(pos)))
                })
                .collect(),
        }
    }

    pub fn replace(&mut self, selection: Selection, position: Position) -> Result<()> {
        let changed_order = selection.settings.shuffle != self.selection.settings.shuffle;
        let old = self.current();
        let mut timeline = self.timeline.clone();
        timeline.advance(position, self.cursor.repeat_all);
        timeline.configure(selection.build(), selection.settings, changed_order)?;
        let current = timeline.entry(timeline.current);
        let changed = old.item.id != current.item.id || old.encoding != current.encoding;
        self.selection = selection;
        self.timeline = timeline;
        self.renew();
        let state =
            if changed && matches!(self.state, State::Playing | State::Paused | State::Ready) {
                self.cursor = Cursor::default();
                State::Ready
            } else {
                self.state
            };
        self.record_transition(state, false);
        Ok(())
    }
}
