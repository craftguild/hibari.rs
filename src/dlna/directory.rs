use super::{escaped, features};
use crate::{
    catalog::{Item, Snapshot},
    config::Profile,
    http::external_seekable,
    playback::Media,
    server::App,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn folder_id(root: &Path, relative: &Path) -> String {
    let mut hash = Sha256::new();
    hash.update(root.as_os_str().as_encoded_bytes());
    hash.update(b"\0");
    hash.update(relative.as_os_str().as_encoded_bytes());
    format!("f{:x}", hash.finalize())[..25].into()
}

fn profiles(item: &Item, audio: Profile) -> Vec<Profile> {
    let primary = Media::playback(item, audio, false);
    let mut result = vec![if primary.available() {
        primary.encoding.profile()
    } else {
        Profile::Original
    }];
    if item.convertible && !item.video.is_empty() {
        result.push(Media::playback(item, audio, true).encoding.profile());
    }
    result
}

pub fn protocols(app: &App, library: &Snapshot) -> String {
    library
        .items
        .values()
        .flat_map(|item| {
            profiles(item, app.config.audio)
                .into_iter()
                .map(move |profile| format!("http-get:*:{}:*", Media::new(item, profile).mime()))
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(",")
}

struct Folder<'a> {
    parent: String,
    title: String,
    children: Vec<String>,
    items: Vec<&'a Item>,
}

impl<'a> Folder<'a> {
    fn new(parent: &str, title: String) -> Self {
        Self {
            parent: parent.into(),
            title,
            children: Vec::new(),
            items: Vec::new(),
        }
    }

    fn metadata(&self, id: &str) -> String {
        let count = self.children.len() + self.items.len();
        format!(
            r#"<container id="{id}" parentID="{}" restricted="1" childCount="{count}"><dc:title>{}</dc:title><upnp:class>object.container.storageFolder</upnp:class></container>"#,
            self.parent,
            escaped(&self.title)
        )
    }
}

struct Tree<'a> {
    folders: BTreeMap<String, Folder<'a>>,
    parents: BTreeMap<&'a str, String>,
}

impl<'a> Tree<'a> {
    fn new(app: &App, library: &'a Snapshot) -> Self {
        let root = Folder::new("-1", app.config.dlna.name.clone());
        let mut tree = Self {
            folders: BTreeMap::from([("0".into(), root)]),
            parents: BTreeMap::new(),
        };
        let mut labels = BTreeMap::new();
        for path in &app.config.directories {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("/");
            let number = labels.entry(name).or_insert(0);
            *number += 1;
            let title = if *number == 1 {
                name.to_string()
            } else {
                format!("{name} ({number})")
            };
            tree.insert("0", folder_id(path, Path::new("")), title);
        }
        for item in library.items.values() {
            let root = Path::new(&item.root);
            let mut parent = folder_id(root, Path::new(""));
            let Some(path) = Path::new(&item.path)
                .parent()
                .and_then(|path| path.strip_prefix(root).ok())
            else {
                continue;
            };
            if !tree.folders.contains_key(&parent) {
                continue;
            }
            let mut relative = PathBuf::new();
            for name in path.components() {
                relative.push(name);
                let id = folder_id(root, &relative);
                if !tree.folders.contains_key(&id) {
                    tree.insert(
                        &parent,
                        id.clone(),
                        name.as_os_str().to_string_lossy().into_owned(),
                    );
                }
                parent = id;
            }
            tree.folders.get_mut(&parent).unwrap().items.push(item);
            tree.parents.insert(&item.id, parent);
        }
        tree
    }

    fn insert(&mut self, parent: &str, id: String, title: String) {
        self.folders
            .get_mut(parent)
            .unwrap()
            .children
            .push(id.clone());
        self.folders.insert(id, Folder::new(parent, title));
    }
}

fn media_path(item: &Item, profile: Profile) -> String {
    let name = match profile {
        Profile::Original => "original",
        Profile::Mp3 => "mp3",
        Profile::Opus => "opus",
    };
    format!("media/{}/{}/{name}", item.id, item.version)
}

pub fn playlist(app: &App) -> String {
    let mut list = String::from("#EXTM3U\n");
    for item in app.catalog.snapshot().ordered_items() {
        let profile = profiles(item, app.config.audio)[0];
        let seconds = if item.duration_ms > 0 {
            item.duration_ms / 1000
        } else {
            -1
        };
        let title = if item.artist.is_empty() {
            item.title.clone()
        } else {
            format!("{} - {}", item.artist, item.title)
        };
        let title = title.replace(char::is_control, " ");
        let path = media_path(item, profile);
        writeln!(list, "#EXTINF:{seconds},{title}\n{path}").unwrap();
    }
    list
}

fn resource(
    app: &App,
    base: &str,
    item: &Item,
    profile: Profile,
    start_immediately: bool,
) -> String {
    let media = Media::new(item, profile);
    let size = app.playback.cache.length(media);
    let length = size
        .map(|size| format!(r#" size="{size}""#))
        .unwrap_or_default();
    let duration = if item.duration_ms > 0 {
        let ms = item.duration_ms;
        format!(
            r#" duration="{}:{:02}:{:02}.{:03}""#,
            ms / 3600000,
            ms / 60000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    } else {
        String::new()
    };
    let mime = media.mime();
    let features = features(profile, external_seekable(start_immediately, media));
    format!(
        r#"<res protocolInfo="http-get:*:{mime}:{features}"{length}{duration}>{}/{}</res>"#,
        base,
        media_path(item, profile)
    )
}

fn track(app: &App, base: &str, parent: &str, item: &Item, start_immediately: bool) -> String {
    let class = if item.video.is_empty() {
        "object.item.audioItem.musicTrack"
    } else {
        "object.item.videoItem"
    };
    let resources = profiles(item, app.config.audio)
        .into_iter()
        .map(|profile| resource(app, base, item, profile, start_immediately))
        .collect::<String>();
    format!(
        r#"<item id="{}" parentID="{}" restricted="1"><dc:title>{}</dc:title><upnp:class>{class}</upnp:class><upnp:artist>{}</upnp:artist><upnp:album>{}</upnp:album>{resources}</item>"#,
        item.id,
        parent,
        escaped(&item.title),
        escaped(&item.artist),
        escaped(&item.album)
    )
}

pub fn browse<'a>(
    app: &App,
    library: &Snapshot,
    base: &str,
    arg: impl Fn(&str) -> &'a str,
) -> Result<String, u16> {
    let id = arg("ObjectID");
    let metadata = match arg("BrowseFlag") {
        "BrowseMetadata" => true,
        "BrowseDirectChildren" => false,
        _ => return Err(402),
    };
    let start = arg("StartingIndex").parse::<usize>().map_err(|_| 402u16)?;
    let count = arg("RequestedCount").parse::<usize>().map_err(|_| 402u16)?;
    let sort = arg("SortCriteria");
    if !matches!(sort, "" | "+dc:title" | "-dc:title") {
        return Err(709);
    }
    let tree = Tree::new(app, library);
    let start_immediately = app.delivery.start_immediately();
    let (total, page) = if metadata {
        let xml = if let Some(folder) = tree.folders.get(id) {
            folder.metadata(id)
        } else {
            let parent = tree.parents.get(id).ok_or(701u16)?;
            track(app, base, parent, &library.items[id], start_immediately)
        };
        (1, vec![xml])
    } else {
        let folder = tree
            .folders
            .get(id)
            .ok_or(if tree.parents.contains_key(id) {
                710u16
            } else {
                701u16
            })?;
        let mut children: Vec<_> = folder
            .children
            .iter()
            .map(|child| {
                (
                    sort.is_empty().then_some(0),
                    tree.folders[child].title.as_str(),
                    child.as_str(),
                )
            })
            .chain(folder.items.iter().map(|item| {
                (
                    sort.is_empty().then_some(1),
                    item.title.as_str(),
                    item.id.as_str(),
                )
            }))
            .collect();
        children.sort_unstable();
        if sort == "-dc:title" {
            children.reverse();
        }
        let total = children.len();
        let page = children
            .into_iter()
            .skip(start)
            .take(if count == 0 { total } else { count })
            .map(|(_, _, child)| match tree.folders.get(child) {
                Some(folder) => folder.metadata(child),
                None => track(app, base, id, &library.items[child], start_immediately),
            })
            .collect::<Vec<_>>();
        (total, page)
    };
    let didl = format!(
        r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/">{}</DIDL-Lite>"#,
        page.join("")
    );
    Ok(format!(
        "<Result>{}</Result><NumberReturned>{}</NumberReturned><TotalMatches>{total}</TotalMatches><UpdateID>{}</UpdateID>",
        escaped(&didl),
        page.len(),
        library.revision as u32
    ))
}
