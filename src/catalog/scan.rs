use super::{Catalog, Item, Snapshot};
use crate::{codec, config::Config};
use anyhow::{Context, Result, ensure};
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{File, Metadata},
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::sync::mpsc;
use walkdir::WalkDir;

#[derive(Default, Clone)]
pub struct Status(Arc<RwLock<BTreeMap<String, Scan>>>, crate::updates::Changes);

#[derive(Clone, Serialize)]
pub struct Scan {
    pub root: String,
    pub state: &'static str,
    pub count: usize,
    pub error: Option<String>,
}

impl Status {
    pub(crate) fn new(changes: crate::updates::Changes) -> Self {
        Self(Default::default(), changes)
    }

    pub fn sources(&self) -> Vec<Scan> {
        self.0.read().unwrap().values().cloned().collect()
    }
    fn update(&self, scan: Scan) {
        self.0.write().unwrap().insert(scan.root.clone(), scan);
        self.1.mark();
    }
}

pub(super) fn fingerprint(metadata: &Metadata) -> String {
    let stamp = format!(
        "{}:{}:{}:{}:{}:{}:{}",
        metadata.dev(),
        metadata.ino(),
        metadata.size(),
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.ctime(),
        metadata.ctime_nsec()
    );
    format!("{:x}", Sha256::digest(stamp.as_bytes()))[..24].to_owned()
}

pub fn open(item: &Item) -> Result<File> {
    let path = Path::new(&item.path);
    let root = Path::new(&item.root);
    ensure!(
        path.starts_with(root)
            && path.canonicalize()? == root.canonicalize()?.join(path.strip_prefix(root)?),
        "unavailable media path"
    );
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && fingerprint(&metadata) == item.version,
        "media changed"
    );
    Ok(file)
}

fn identity(directory: &Path) -> Result<Option<(u64, u64)>> {
    let metadata = match directory.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    ensure!(metadata.is_dir(), "directory unavailable or symbolic link");
    Ok(Some((metadata.dev(), metadata.ino())))
}

fn scan(root: &str, previous: &Snapshot, config: &Path) -> Result<Option<HashMap<String, Item>>> {
    let directory = Path::new(root);
    let Some(start) = identity(directory)? else {
        return Ok(None);
    };
    let mut items = HashMap::new();
    for entry in WalkDir::new(directory)
        .follow_links(false)
        .follow_root_links(false)
        .into_iter()
        .filter_entry(|entry| {
            !entry.path().starts_with(config)
                && (entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.'))
        })
    {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(mime) = codec::mime(&ext.to_ascii_lowercase()) else {
            continue;
        };
        let Some(name) = path.to_str() else { continue };
        let metadata = entry.metadata()?;
        if metadata.len() == 0 {
            continue;
        }
        let version = fingerprint(&metadata);
        let id = format!("{:x}", Sha256::digest(name.as_bytes()))[..32].to_owned();
        if let Some(old) = previous.items.get(&id)
            && old.version == version
            && old.root == root
            && old.has_cover.is_some()
            && old.order_tags_scanned
        {
            items.insert(id, old.clone());
            continue;
        }
        let file = File::open(path)?;
        let mut details = match codec::inspect(file, path) {
            Ok(details) => details,
            Err(error) if error.downcast_ref::<symphonia::core::errors::Error>().is_some_and(|e| matches!(e,symphonia::core::errors::Error::IoError(io) if io.kind() != std::io::ErrorKind::UnexpectedEof)) => return Err(error),
            Err(_) if mime.starts_with("video/") => codec::Details {
                video: "Other".into(),
                ..Default::default()
            },
            Err(error) => {
                crate::logging::record!(WARN, Catalog, "skipped", media_id=id, reason=%error, "skipped unsupported audio");
                continue;
            }
        };
        if details.title.is_empty() {
            details.title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        let folder = path
            .parent()
            .unwrap_or(directory)
            .strip_prefix(directory)?
            .to_string_lossy();
        let label = directory.file_name().unwrap_or_default().to_string_lossy();
        let folder = if folder.is_empty() {
            label.to_string()
        } else {
            format!("{label}/{folder}")
        };
        let mime = match (mime, details.video.is_empty()) {
            ("video/mp4", true) => "audio/mp4",
            ("video/webm", true) => "audio/webm",
            ("video/x-matroska", true) => "audio/x-matroska",
            _ => mime,
        };
        items.insert(
            id.clone(),
            Item {
                id,
                root: root.into(),
                path: name.into(),
                folder,
                version,
                title: details.title,
                album: details.album,
                artist: details.artist,
                duration_ms: details.duration_ms,
                bytes: metadata.len().try_into()?,
                mime: mime.into(),
                audio: details.audio,
                video: details.video,
                convertible: details.convertible,
                has_cover: Some(details.has_cover),
                disc_number: details.disc_number,
                track_number: details.track_number,
                order_tags_scanned: true,
            },
        );
    }
    ensure!(
        identity(directory)? == Some(start),
        "directory changed during scan"
    );
    Ok(Some(items))
}

pub async fn refresh(catalog: &Catalog, config: &Config, status: &Status) -> Result<()> {
    let roots: HashSet<_> = config
        .directories
        .iter()
        .map(|p| {
            p.to_str()
                .context("non-UTF-8 directory")
                .map(str::to_string)
        })
        .collect::<Result<_>>()?;
    let previous: HashSet<_> = catalog
        .snapshot()
        .items
        .values()
        .map(|item| item.root.clone())
        .collect();
    for root in previous.difference(&roots) {
        catalog.reconcile(root, HashMap::new()).await?;
    }
    for root in roots {
        let snapshot = catalog.snapshot();
        let count = snapshot
            .items
            .values()
            .filter(|item| item.root == root)
            .count();
        status.update(Scan {
            root: root.clone(),
            count,
            state: "scanning",
            error: None,
        });
        let path = root.clone();
        let home = config.home.clone();
        let result = tokio::task::spawn_blocking(move || scan(&path, &snapshot, &home)).await;
        match result.context("scan worker failed").and_then(|r| r) {
            Ok(Some(items)) => {
                let count = items.len();
                catalog.reconcile(&root, items).await?;
                status.update(Scan {
                    root,
                    count,
                    state: "ready",
                    error: None,
                });
            }
            Ok(None) => {
                catalog.reconcile(&root, HashMap::new()).await?;
                status.update(Scan {
                    root,
                    count: 0,
                    state: "unavailable",
                    error: Some("directory missing".into()),
                });
            }
            Err(error) => {
                crate::logging::record!(WARN, Catalog, "scan_failed", root, reason=%error, "retaining last successful scan");
                status.update(Scan {
                    root,
                    count,
                    state: "unavailable",
                    error: Some(error.to_string()),
                });
            }
        }
    }
    Ok(())
}

pub async fn watch(catalog: Catalog, config: Config, status: Status) -> Result<()> {
    let (tx, mut rx) = mpsc::channel(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.as_ref().is_ok_and(|event| event.kind.is_access()) {
            return;
        }
        let _ = tx.try_send(());
    })
    .ok();
    let mut watched = HashMap::new();
    loop {
        if let Some(watcher) = &mut watcher {
            for root in &config.directories {
                let current = identity(root).ok().flatten();
                if watched.get(root).copied() == current {
                    continue;
                }
                if watched.remove(root).is_some() {
                    let _ = watcher.unwatch(root);
                }
                if let Some(current) = current
                    && watcher.watch(root, RecursiveMode::Recursive).is_ok()
                {
                    watched.insert(root.clone(), current);
                }
            }
        }
        refresh(&catalog, &config, &status).await?;
        if watcher.is_none() {
            tokio::time::sleep(Duration::from_secs(config.scan_seconds)).await;
            continue;
        }
        if tokio::time::timeout(Duration::from_secs(config.scan_seconds), rx.recv())
            .await
            .is_ok()
        {
            tokio::time::sleep(Duration::from_millis(250)).await;
            while rx.try_recv().is_ok() {}
        }
    }
}
