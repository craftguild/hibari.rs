use crate::net;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Mp3,
    Opus,
    Original,
}

impl Profile {
    pub fn mime(self, original: &str) -> &str {
        match self {
            Self::Mp3 => "audio/mpeg",
            Self::Opus => "audio/ogg",
            Self::Original => original,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub directories: Vec<PathBuf>,
    pub scan_seconds: u64,
    pub audio: Profile,
    pub buffer_mib: usize,
    pub dlna: DlnaConfig,
    pub ui: UiConfig,
    #[serde(skip)]
    pub home: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DlnaConfig {
    pub name: String,
    pub bind: Option<Vec<String>>,
    pub interfaces: Option<Vec<String>>,
    pub port: u16,
    pub discovery: bool,
}

impl Default for DlnaConfig {
    fn default() -> Self {
        Self {
            name: "hibari".into(),
            bind: None,
            interfaces: None,
            port: 8200,
            discovery: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    pub bind: Option<Vec<String>>,
    pub port: u16,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            bind: None,
            port: 8201,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self {
            directories: ["Music", "Movies"]
                .into_iter()
                .map(|dir| home.join(dir))
                .filter(|dir| dir.is_dir())
                .collect(),
            scan_seconds: 300,
            audio: Profile::Mp3,
            buffer_mib: 256,
            dlna: DlnaConfig::default(),
            ui: UiConfig::default(),
            home: home.join(".config/hibari"),
        }
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        let defaults = Self::default();
        ensure!(defaults.home.is_absolute(), "HOME must be an absolute path");
        let dir = &defaults.home;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)?;
        let metadata = fs::symlink_metadata(dir)?;
        ensure!(metadata.is_dir(), "configuration path must be a directory");
        if metadata.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let path = dir.join("config.toml");
        if !path.try_exists()? {
            let temp = dir.join(format!(".config-{}", uuid::Uuid::new_v4()));
            let mut file = fs::OpenOptions::new()
                .mode(0o600)
                .write(true)
                .create_new(true)
                .open(&temp)?;
            std::io::Write::write_all(&mut file, toml::to_string_pretty(&defaults)?.as_bytes())?;
            let linked = fs::hard_link(&temp, &path);
            fs::remove_file(temp)?;
            if let Err(e) = linked
                && e.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(e.into());
            }
        }
        let config: Self =
            toml::from_str(&fs::read_to_string(&path)?).context("invalid config.toml")?;
        ensure!(
            !config.dlna.name.trim().is_empty()
                && !config
                    .dlna
                    .name
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}')),
            "dlna.name must be a non-blank, single-line name"
        );
        ensure!(
            config.scan_seconds > 0 && config.scan_seconds <= 86400,
            "scan_seconds must be 1–86400"
        );
        ensure!(
            (1..=4096).contains(&config.buffer_mib),
            "buffer_mib must be 1–4096"
        );
        ensure!(
            config.dlna.port != config.ui.port || config.dlna.port == 0,
            "dlna.port and ui.port must differ unless both are 0"
        );
        net::validate(&config)?;
        for (index, root) in config.directories.iter().enumerate() {
            ensure!(
                root.is_absolute()
                    && !root.starts_with(dir)
                    && !root
                        .components()
                        .any(|c| c == std::path::Component::ParentDir),
                "directories must be absolute paths outside the configuration directory"
            );
            ensure!(
                config.directories[..index]
                    .iter()
                    .all(|other| !other.starts_with(root) && !root.starts_with(other)),
                "media directories must not overlap"
            );
        }
        Ok(config)
    }

    pub fn socket(&self) -> PathBuf {
        self.home.join("server.sock")
    }
    pub fn database(&self) -> PathBuf {
        self.home.join("library.sqlite3")
    }
    pub fn buffer_bytes(&self) -> usize {
        self.buffer_mib * 1024 * 1024
    }
    pub fn lock(&self) -> Result<fs::File> {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(self.home.join("server.lock"))?;
        fs2::FileExt::try_lock_exclusive(&file).context("another server owns this library")?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests;
