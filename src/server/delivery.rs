use crate::updates::Changes;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default, Deserialize, Serialize)]
struct Saved {
    start_immediately: bool,
}

pub(crate) struct Settings {
    path: PathBuf,
    start_immediately: AtomicBool,
    writer: Mutex<()>,
    changes: Changes,
}

impl Settings {
    pub(crate) fn load(home: &Path, changes: Changes) -> Self {
        let path = home.join("delivery.toml");
        let saved = match read(&path) {
            Ok(saved) => saved,
            Err(error) => {
                crate::logging::record!(WARN, Service, "delivery_settings_unavailable", reason=%error, "Using default delivery settings");
                Saved::default()
            }
        };
        Self {
            path,
            start_immediately: AtomicBool::new(saved.start_immediately),
            writer: Mutex::new(()),
            changes,
        }
    }

    pub(crate) fn start_immediately(&self) -> bool {
        self.start_immediately.load(Ordering::Relaxed)
    }

    pub(crate) async fn set_start_immediately(self: Arc<Self>, enabled: bool) -> Result<()> {
        tokio::task::spawn_blocking(move || {
            let _writer = self.writer.lock().unwrap();
            if self.start_immediately() != enabled {
                save(
                    &self.path,
                    Saved {
                        start_immediately: enabled,
                    },
                )?;
                self.start_immediately.store(enabled, Ordering::Relaxed);
                self.changes.mark();
            }
            Ok(())
        })
        .await?
    }
}

fn read(path: &Path) -> Result<Saved> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).context("invalid delivery.toml"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(error) => Err(error).context("could not read delivery.toml"),
    }
}

fn save(path: &Path, settings: Saved) -> Result<()> {
    let text = toml::to_string(&settings)?;
    let temporary = path.with_file_name(format!(".delivery-{}", uuid::Uuid::new_v4()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .context("could not create a temporary delivery settings file")?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result.context("could not save delivery.toml")
}
