//! Notices when the config file changes and loads it. Works the same on every platform.

use prayer_config::{load, read_file_config, Overrides, Settings};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What [`ConfigWatcher::poll`] found.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigEvent {
    Unchanged,
    Loaded(Settings),
    Failed {
        message: String,
        /// Whether the file has both a latitude and a longitude. A first-run config that has only
        /// one of them is expected while it is being saved, so it is not worth reporting.
        location_set: bool,
    },
}

pub struct ConfigWatcher {
    path: Option<PathBuf>,
    stamp: Option<SystemTime>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

impl ConfigWatcher {
    /// Starts watching `path` (normally `prayer_config::default_config_path()`).
    pub fn new(path: Option<PathBuf>) -> Self {
        let stamp = path.as_deref().and_then(modified);
        Self { path, stamp }
    }

    /// The settings to start with: `None` when no location is saved yet, and an error when the
    /// file cannot be used.
    pub fn initial(&self) -> Result<Option<Settings>, String> {
        let Some(path) = &self.path else {
            return Ok(None);
        };
        match read_file_config(path) {
            Ok(config) if !config.has_location() => Ok(None),
            _ => load(Some(path.clone()), &Overrides::default()).map(Some),
        }
    }

    /// Checks the file's modified time. Reports a change once, after loading the file.
    pub fn poll(&mut self) -> ConfigEvent {
        let stamp = self.path.as_deref().and_then(modified);
        if stamp == self.stamp {
            return ConfigEvent::Unchanged;
        }
        self.stamp = stamp;
        let Some(path) = &self.path else {
            return ConfigEvent::Unchanged;
        };
        match load(Some(path.clone()), &Overrides::default()) {
            Ok(settings) => ConfigEvent::Loaded(settings),
            Err(message) => ConfigEvent::Failed {
                message,
                location_set: read_file_config(path)
                    .map(|config| config.has_location())
                    .unwrap_or(false),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Writes `text` and sets the modified time to `second` seconds after the epoch, so tests do
    /// not depend on how fine the file system's clock is.
    fn write(path: &Path, text: &str, second: u64) {
        std::fs::write(path, text).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + second))
            .unwrap();
    }

    fn temp_config(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prayer-engine-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    const LOCATION: &str = "latitude = 31.5\nlongitude = 74.3\n";

    #[test]
    fn there_are_no_settings_until_a_location_is_saved() {
        let path = temp_config("initial-none");
        write(&path, "notify = true\n", 1);
        assert_eq!(ConfigWatcher::new(Some(path)).initial(), Ok(None));
        assert_eq!(ConfigWatcher::new(None).initial(), Ok(None));
    }

    #[test]
    fn a_saved_location_gives_settings() {
        let path = temp_config("initial-some");
        write(&path, LOCATION, 1);
        let settings = ConfigWatcher::new(Some(path)).initial().unwrap().unwrap();
        assert_eq!(settings.params.latitude, 31.5);
    }

    #[test]
    fn an_unusable_file_is_an_error_at_start() {
        let path = temp_config("initial-bad");
        write(&path, &format!("{LOCATION}notify_before_minutes = 99\n"), 1);
        let error = ConfigWatcher::new(Some(path)).initial().unwrap_err();
        assert!(error.contains("notify_before_minutes"), "{error}");
    }

    #[test]
    fn a_change_is_reported_once() {
        let path = temp_config("poll");
        write(&path, LOCATION, 1);
        let mut watcher = ConfigWatcher::new(Some(path.clone()));
        assert_eq!(watcher.poll(), ConfigEvent::Unchanged);

        write(&path, &format!("{LOCATION}notify_before_minutes = 7\n"), 2);
        match watcher.poll() {
            ConfigEvent::Loaded(settings) => assert_eq!(settings.notify_before_minutes, 7),
            other => panic!("expected Loaded, got {other:?}"),
        }
        assert_eq!(watcher.poll(), ConfigEvent::Unchanged);
    }

    #[test]
    fn a_bad_file_is_reported_with_whether_a_location_is_set() {
        let path = temp_config("poll-bad");
        write(&path, LOCATION, 1);
        let mut watcher = ConfigWatcher::new(Some(path.clone()));

        write(&path, &format!("{LOCATION}notify_before_minutes = 99\n"), 2);
        match watcher.poll() {
            ConfigEvent::Failed {
                message,
                location_set,
            } => {
                assert!(message.contains("notify_before_minutes"), "{message}");
                assert!(location_set);
            }
            other => panic!("expected Failed, got {other:?}"),
        }

        write(&path, "latitude = 31.5\n", 3);
        match watcher.poll() {
            ConfigEvent::Failed { location_set, .. } => assert!(!location_set),
            other => panic!("expected Failed, got {other:?}"),
        }
    }
}
