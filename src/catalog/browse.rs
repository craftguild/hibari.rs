use super::{Item, Snapshot};
use anyhow::{Result, ensure};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet},
};

const PAGE_SIZE: usize = 50;

#[derive(Default)]
pub struct Filter {
    pub search: String,
    pub folder: Option<String>,
    pub artist: Option<String>,
    pub music_only: bool,
    pub page: usize,
    pub sort: Option<Sort>,
}

#[derive(Clone, Copy)]
pub enum SortKey {
    Title,
    Album,
    Artist,
    Duration,
}

#[derive(Clone, Copy)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

// Compare runs of digits by magnitude without parsing them into a bounded integer.
fn compare_text(mut left: &[u8], mut right: &[u8]) -> Ordering {
    fn number<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
        let len = bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let (digits, rest) = bytes.split_at(len);
        *bytes = rest;
        let start = digits.iter().position(|&byte| byte != b'0').unwrap_or(len);
        &digits[start..]
    }

    while let (Some(&a), Some(&b)) = (left.first(), right.first()) {
        let order = if a.is_ascii_digit() && b.is_ascii_digit() {
            let a = number(&mut left);
            let b = number(&mut right);
            a.len().cmp(&b.len()).then_with(|| a.cmp(b))
        } else {
            left = &left[1..];
            right = &right[1..];
            a.cmp(&b)
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

fn album_order(items: &mut [&Item]) {
    let mut keys: Vec<_> = items
        .iter()
        .map(|&item| {
            (
                item,
                item.album.trim().to_lowercase(),
                item.title.trim().to_lowercase(),
            )
        })
        .collect();
    keys.sort_unstable_by(|(a, album_a, title_a), (b, album_b, title_b)| {
        album_a
            .is_empty()
            .cmp(&album_b.is_empty())
            .then_with(|| compare_text(album_a.as_bytes(), album_b.as_bytes()))
            .then_with(|| a.disc_number.unwrap_or(1).cmp(&b.disc_number.unwrap_or(1)))
            .then_with(|| a.track_number.is_none().cmp(&b.track_number.is_none()))
            .then_with(|| a.track_number.cmp(&b.track_number))
            .then_with(|| compare_text(title_a.as_bytes(), title_b.as_bytes()))
            .then_with(|| a.id.cmp(&b.id))
    });
    for (item, (sorted, ..)) in items.iter_mut().zip(keys) {
        *item = sorted;
    }
}

impl Sort {
    fn order(self, items: &mut [&Item]) {
        let mut keys: Vec<_> = items
            .iter()
            .map(|&item| {
                let title = item.title.trim().to_lowercase();
                let value = match self.key {
                    SortKey::Album => item.album.trim().to_lowercase(),
                    SortKey::Artist => item.artist.trim().to_lowercase(),
                    _ => String::new(),
                };
                let missing = match self.key {
                    SortKey::Duration => item.duration_ms <= 0,
                    SortKey::Title => title.is_empty(),
                    _ => value.is_empty(),
                };
                (item, value, missing, title)
            })
            .collect();
        keys.sort_unstable_by(
            |(a, first, missing_a, title_a), (b, second, missing_b, title_b)| {
                let order = match self.key {
                    SortKey::Duration => a.duration_ms.cmp(&b.duration_ms),
                    SortKey::Title => compare_text(title_a.as_bytes(), title_b.as_bytes()),
                    _ => compare_text(first.as_bytes(), second.as_bytes()),
                };
                missing_a
                    .cmp(missing_b)
                    .then(if self.descending {
                        order.reverse()
                    } else {
                        order
                    })
                    .then_with(|| compare_text(title_a.as_bytes(), title_b.as_bytes()))
                    .then_with(|| a.id.cmp(&b.id))
            },
        );
        for (item, (sorted, ..)) in items.iter_mut().zip(keys) {
            *item = sorted;
        }
    }
}

pub struct Page<T> {
    pub revision: i64,
    pub total: usize,
    pub page: usize,
    pub rows: Vec<T>,
}

#[derive(Clone)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub has_children: bool,
}

fn folder_path(item: &Item) -> String {
    let relative = item.folder.split_once('/').map_or("", |(_, tail)| tail);
    if relative.is_empty() {
        return item.root.clone();
    }
    format!("{}/{relative}", item.root.trim_end_matches('/'))
}

impl Snapshot {
    pub fn matching(&self, filter: &Filter) -> Result<Vec<&Item>> {
        ensure!(
            filter.artist.is_none() || filter.folder.is_none(),
            "ambiguous selection"
        );
        let search = filter.search.trim().to_lowercase();
        let mut items: Vec<_> = self
            .items
            .values()
            .filter(|item| {
                filter
                    .artist
                    .as_ref()
                    .is_none_or(|name| item.artist.trim() == name)
                    && filter.folder.as_ref().is_none_or(|id| {
                        let path = folder_path(item);
                        path == *id
                            || path
                                .strip_prefix(id.trim_end_matches('/'))
                                .is_some_and(|tail| tail.starts_with('/'))
                    })
                    && (search.is_empty()
                        || [&item.title, &item.artist, &item.album]
                            .iter()
                            .any(|text| text.to_lowercase().contains(&search)))
            })
            .collect();
        if let Some(sort) = filter.sort {
            sort.order(&mut items);
        } else {
            album_order(&mut items);
        }
        Ok(items)
    }

    fn page<T>(&self, items: Vec<T>, page: usize) -> Page<T> {
        let total = items.len();
        let page = page.min(total.saturating_sub(1) / PAGE_SIZE);
        Page {
            revision: self.revision,
            total,
            page,
            rows: items
                .into_iter()
                .skip(page * PAGE_SIZE)
                .take(PAGE_SIZE)
                .collect(),
        }
    }

    pub fn library(&self, filter: &Filter) -> Result<Page<Item>> {
        let rows = self
            .matching(filter)?
            .into_iter()
            .filter(|item| !filter.music_only || item.video.is_empty())
            .collect();
        let page = self.page(rows, filter.page);
        Ok(Page {
            revision: page.revision,
            total: page.total,
            page: page.page,
            rows: page.rows.into_iter().cloned().collect(),
        })
    }

    pub fn folders(
        &self,
        roots: &[std::path::PathBuf],
        parent: Option<&str>,
        page: usize,
    ) -> Page<Node> {
        let mut nodes = BTreeMap::new();
        if let Some(parent) = parent {
            let prefix = format!("{}/", parent.trim_end_matches('/'));
            for item in self.items.values() {
                let path = folder_path(item);
                let Some(tail) = path.strip_prefix(&prefix) else {
                    continue;
                };
                let name = tail.split('/').next().unwrap();
                let node = nodes.entry(name.to_owned()).or_insert_with(|| Node {
                    id: format!("{prefix}{name}"),
                    name: name.into(),
                    has_children: false,
                });
                node.has_children |= tail.contains('/');
            }
            return self.page(nodes.into_values().collect(), page);
        }
        let labels: Vec<_> = roots
            .iter()
            .map(|root| {
                root.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("/")
            })
            .collect();
        let nodes = roots
            .iter()
            .zip(&labels)
            .map(|(root, label)| {
                let id = root.to_string_lossy().into_owned();
                let name = if labels.iter().filter(|other| *other == label).count() > 1 {
                    id.clone()
                } else {
                    label.to_string()
                };
                let has_children = self
                    .items
                    .values()
                    .any(|item| item.root == id && item.folder.contains('/'));
                Node {
                    id,
                    name,
                    has_children,
                }
            })
            .collect();
        self.page(nodes, page)
    }

    pub fn artists(&self, page: usize) -> Page<Node> {
        let names: HashSet<_> = self.items.values().map(|item| item.artist.trim()).collect();
        let mut nodes: Vec<_> = names
            .into_iter()
            .map(|name| Node {
                id: name.to_owned(),
                name: if name.is_empty() {
                    "Unknown Artist".into()
                } else {
                    name.into()
                },
                has_children: false,
            })
            .collect();
        nodes.sort_by_cached_key(|node| (node.name.to_lowercase(), node.id.clone()));
        self.page(nodes, page)
    }
}
