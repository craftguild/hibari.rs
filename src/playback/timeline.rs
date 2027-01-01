use super::{Entry, Settings};
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Bound::{Excluded, Unbounded},
    str::FromStr,
};

// Insertions sort before the base entry at their slot. A slot counts across cycles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Position {
    slot: usize,
    order: usize,
}

impl Position {
    pub fn base(slot: usize) -> Self {
        Self {
            slot,
            order: usize::MAX,
        }
    }

    pub fn manual(self) -> bool {
        self.order != usize::MAX
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.manual() {
            write!(f, "{}:{}", self.slot, self.order)
        } else {
            write!(f, "{}", self.slot)
        }
    }
}

impl FromStr for Position {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (slot, order) = match value.split_once(':') {
            Some((slot, order)) => (slot, order.parse()?),
            None => (value, usize::MAX),
        };
        let slot = slot.parse()?;
        ensure!(slot <= i64::MAX as usize, "invalid queue position");
        Ok(Self { slot, order })
    }
}

#[derive(Clone)]
pub(super) struct Timeline {
    base: Vec<Entry>,
    manual: BTreeMap<Position, Entry>,
    removed: BTreeSet<usize>,
    past: Vec<Position>,
    forward: Vec<Position>,
    next_id: usize,
    visible: usize,
    pub current: Position,
}

impl Timeline {
    pub fn new(base: Vec<Entry>, selected: Option<&str>, next_id: usize) -> Result<Self> {
        let current = base
            .iter()
            .position(|entry| {
                entry.index.is_some() && selected.is_none_or(|id| entry.item.id == id)
            })
            .ok_or_else(|| {
                anyhow::anyhow!(if selected.is_some() {
                    "unsupported selection"
                } else {
                    "empty group"
                })
            })?;
        Ok(Self {
            visible: base.iter().filter(|entry| entry.index.is_some()).count(),
            base,
            manual: BTreeMap::new(),
            removed: BTreeSet::new(),
            past: Vec::new(),
            forward: Vec::new(),
            next_id,
            current: Position::base(current),
        })
    }

    fn visible_base(&self) -> usize {
        let end = self.cycle_end(self.current);
        let removed = self
            .removed
            .range(end - self.base.len()..end)
            .filter(|&&slot| self.base[slot % self.base.len()].index.is_some())
            .count();
        self.visible - removed
    }

    fn pending_manual(&self) -> impl Iterator<Item = &Entry> {
        self.manual
            .range(self.current..)
            .map(|(_, entry)| entry)
            .filter(|entry| entry.index.is_some())
    }

    pub fn count(&self) -> usize {
        self.visible_base() + self.pending_manual().count()
    }

    pub fn can_shuffle(&self) -> bool {
        let current = self.get(self.current).expect("valid timeline position");
        let visible = self.visible_base();
        if visible > 1 || (visible == 1 && current.index.is_none()) {
            return true;
        }
        if visible == 1 && self.current.manual() {
            let end = self.cycle_end(self.current);
            if (end - self.base.len()..end).map(Position::base).any(|pos| {
                self.playable(pos)
                    && self
                        .get(pos)
                        .is_some_and(|entry| entry.item.id != current.item.id)
            }) {
                return true;
            }
        }
        self.pending_manual()
            .any(|entry| entry.item.id != current.item.id)
    }

    pub fn items(&self) -> impl Iterator<Item = &Entry> {
        self.manual.values()
    }

    fn get(&self, position: Position) -> Option<&Entry> {
        if position.manual() {
            self.manual.get(&position)
        } else {
            self.base.get(position.slot % self.base.len())
        }
    }

    pub fn entry(&self, position: Position) -> Entry {
        let mut entry = self.get(position).expect("valid timeline position").clone();
        entry.occurrence = position;
        entry
    }

    pub fn index(&self, position: Position) -> Option<usize> {
        self.get(position)?.index
    }

    fn playable(&self, position: Position) -> bool {
        self.index(position).is_some()
            && (position.manual() || !self.removed.contains(&position.slot))
    }

    fn next_after(&self, pos: Position, repeat_all: bool) -> Option<Position> {
        let slot = if pos.manual() {
            pos.slot
        } else {
            pos.slot.checked_add(1)?
        };
        let end = self.cycle_end(pos);
        let next_manual = self
            .manual
            .range((Excluded(pos), Unbounded))
            .find(|(position, entry)| (repeat_all || position.slot <= end) && entry.index.is_some())
            .map(|(&position, _)| position);
        if self.visible == 0 {
            return next_manual;
        }
        let end = if repeat_all { usize::MAX } else { end };
        let next_base = (slot..end)
            .map(Position::base)
            .find(|&position| self.playable(position));
        match (next_manual, next_base) {
            (Some(manual), Some(base)) => Some(manual.min(base)),
            (manual, base) => manual.or(base),
        }
    }

    fn cycle_end(&self, pos: Position) -> usize {
        let base = pos.slot.saturating_sub(usize::from(pos.manual()));
        (base / self.base.len() + 1) * self.base.len()
    }

    pub fn ahead(&self, pos: Position, repeat_all: bool) -> bool {
        if !self.playable(pos) {
            return false;
        }
        if self.forward.contains(&pos) {
            return true;
        }
        let last = self.forward.first().copied().unwrap_or(self.current);
        let end = self.cycle_end(last);
        pos > last && (repeat_all || pos.slot < end || (pos.slot == end && pos.manual()))
    }

    pub fn upcoming(&self, repeat_all: bool) -> impl Iterator<Item = Position> + '_ {
        self.after(self.current, repeat_all)
    }

    pub fn after(&self, pos: Position, repeat_all: bool) -> impl Iterator<Item = Position> + '_ {
        let count = if pos == self.current {
            self.forward.len()
        } else {
            self.forward
                .iter()
                .position(|&entry| entry == pos)
                .unwrap_or(0)
        };
        let forward = self.forward[..count]
            .iter()
            .rev()
            .copied()
            .filter(|&entry| self.playable(entry));
        let last = if count > 0 { self.forward[0] } else { pos };
        forward.chain(std::iter::successors(
            self.next_after(last, repeat_all),
            move |&entry| self.next_after(entry, repeat_all),
        ))
    }

    pub fn previous(&self, repeat_all: bool) -> Option<Position> {
        if let Some(pos) = self.past.iter().rev().find(|&&pos| self.playable(pos)) {
            return Some(*pos);
        }
        let slot = self.current.slot;
        let start = if slot == 0 && repeat_all {
            self.base.len()
        } else {
            slot
        };
        (start.saturating_sub(self.base.len())..start)
            .rev()
            .map(Position::base)
            .find(|&pos| self.playable(pos))
    }

    pub fn advance(&mut self, next: Position, repeat_all: bool) {
        if next == self.current {
            return;
        }
        if Some(next) == self.previous(repeat_all) && Some(next) != self.upcoming(repeat_all).next()
        {
            if self.current.slot != 0 {
                self.forward.push(self.current);
            }
            if let Some(index) = self.past.iter().rposition(|&pos| pos == next) {
                self.past.truncate(index);
            }
        } else {
            self.past.push(self.current);
            if let Some(index) = self.forward.iter().rposition(|&pos| pos == next) {
                self.forward.truncate(index);
            } else {
                self.forward.clear();
            }
        }
        self.current = next;
    }

    pub fn enqueue(&mut self, entries: Vec<Entry>) {
        // Replaying a previous entry must still put inserts ahead of the next base track.
        let before = self.forward.iter().rposition(|pos| !pos.manual());
        let anchor = self.forward.first().copied().unwrap_or(self.current);
        let slot = before.map_or_else(
            || anchor.slot + usize::from(!anchor.manual()),
            |index| self.forward[index].slot,
        );
        let first = self.next_id;
        for mut entry in entries {
            let position = Position {
                slot,
                order: self.next_id,
            };
            self.next_id += 1;
            entry.index = Some(position.order);
            self.manual.insert(position, entry);
        }
        if let Some(index) = before {
            let positions = (first..self.next_id)
                .rev()
                .map(|order| Position { slot, order });
            self.forward.splice(index + 1..index + 1, positions);
        }
    }

    pub fn remove(&mut self, position: Position) {
        if position.manual() {
            self.manual.remove(&position);
        } else {
            self.removed.insert(position.slot);
        }
        self.forward.retain(|&pos| pos != position);
    }

    pub fn reset_repeats(&mut self) {
        self.removed.clear();
        self.forward.clear();
    }

    pub fn anchor_id(&self, pos: Position) -> &str {
        let slot = pos.slot.saturating_sub(usize::from(pos.manual()));
        &self.base[slot % self.base.len()].item.id
    }

    pub fn configure(
        &mut self,
        base: Vec<Entry>,
        settings: Settings,
        shuffled: bool,
    ) -> Result<()> {
        let old = self.current;
        let base_id = self.anchor_id(old);
        let index = base
            .iter()
            .position(|item| item.item.id == base_id)
            .ok_or_else(|| anyhow::anyhow!("unsupported selection"))?;
        if shuffled || base.len() != self.base.len() {
            let mut pending = BTreeMap::new();
            for (&pos, entry) in self.manual.range(old..) {
                let position = Position {
                    slot: index + 1,
                    order: pos.order,
                };
                pending.insert(position, entry.clone());
            }
            self.manual = pending;
            self.current = if old.manual() {
                Position {
                    slot: index + 1,
                    order: old.order,
                }
            } else {
                Position::base(index)
            };
            self.past.clear();
            self.reset_repeats();
        }
        self.base = base;
        self.visible = self
            .base
            .iter()
            .filter(|entry| entry.index.is_some())
            .count();
        for (&pos, entry) in &mut self.manual {
            *entry = Entry::new(entry.item.clone(), settings, pos.order)
                .ok_or_else(|| anyhow::anyhow!("unsupported selection"))?;
        }
        Ok(())
    }
}
