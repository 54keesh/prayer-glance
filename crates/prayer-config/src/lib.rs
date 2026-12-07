//! Configuration shared by the command line and the tray app.

pub mod autostart;

use clap::ValueEnum;
use prayer_core::{Asr, HighLatitude, Method, Params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum MethodName {
    Mwl,
    Egypt,
    France,
    Isna,
    Karachi,
    Turkey,
    Makkah,
    Malaysia,
    Russia,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum AsrName {
    Standard,
    Hanafi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum HighLatitudeName {
    NightMiddle,
    NightSeventh,
    Angle,
}

/// What the tray label shows for the next prayer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayMode {
    /// "Asr in 01:23"
    #[default]
    Countdown,
    /// "Asr: 15:42"
    Time,
}

/// The most minutes ahead of a prayer a reminder can be set for.
pub const MAX_NOTIFY_BEFORE_MINUTES: u32 = 20;

/// The config file as written, with every key. Missing keys take their defaults.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "snake_case", deny_unknown_fields)]
pub struct FileConfig {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub method: Option<MethodName>,
    pub asr: Option<AsrName>,
    pub high_latitude: Option<HighLatitudeName>,
    pub include_duha: bool,
    pub fajr_angle: Option<f64>,
    pub isha_angle: Option<f64>,
    pub notify: bool,
    pub notify_before_minutes: u32,
    pub display_mode: DisplayMode,
}

impl FileConfig {
    /// Whether both a latitude and a longitude are set.
    pub fn has_location(&self) -> bool {
        self.latitude.is_some() && self.longitude.is_some()
    }
}

impl Default for FileConfig {
    fn default() -> Self {
        Self {
            latitude: None,
            longitude: None,
            method: None,
            asr: None,
            high_latitude: None,
            include_duha: false,
            fajr_angle: None,
            isha_angle: None,
            notify: true,
            notify_before_minutes: 0,
            display_mode: DisplayMode::default(),
        }
    }
}

/// Values that take precedence over the config file, for example command line flags.
#[derive(Default)]
pub struct Overrides {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub method: Option<MethodName>,
    pub asr: Option<AsrName>,
    pub high_latitude: Option<HighLatitudeName>,
    pub duha: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub params: Params,
    pub include_duha: bool,
    /// Send desktop notifications, both at prayer time and for the reminder.
    pub notify: bool,
    /// Minutes ahead of each prayer to send a reminder; 0 means no reminder.
    pub notify_before_minutes: u32,
    /// What the tray label shows between prayers.
    pub display_mode: DisplayMode,
}

pub fn default_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("prayer-glance/config.toml"))
}

/// Whether the default config file has a location yet. A missing file counts as not set.
pub fn location_is_set() -> Result<bool, String> {
    match default_config_path() {
        Some(path) => read_file_config(&path).map(|config| config.has_location()),
        None => Ok(false),
    }
}

/// Reads the config file; a missing file gives the defaults.
pub fn read_file_config(path: &Path) -> Result<FileConfig, String> {
    if !path.exists() {
        return Ok(FileConfig::default());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("invalid config {}: {e}", path.display()))
}

fn set<T: Serialize>(doc: &mut toml_edit::DocumentMut, key: &str, value: &T) -> Result<(), String> {
    let value = value
        .serialize(toml_edit::ser::ValueSerializer::new())
        .map_err(|e| format!("cannot write {key}: {e}"))?;
    doc[key] = toml_edit::Item::Value(value);
    Ok(())
}

/// Writes the values into the config file, keeping its comments and any other layout.
/// Optional values that are unset are left out of the file.
pub fn write_file_config(path: &Path, config: &FileConfig) -> Result<(), String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut doc: toml_edit::DocumentMut = existing
        .parse()
        .map_err(|e| format!("invalid config {}: {e}", path.display()))?;

    if let Some(v) = &config.latitude {
        set(&mut doc, "latitude", v)?;
    }
    if let Some(v) = &config.longitude {
        set(&mut doc, "longitude", v)?;
    }
    if let Some(v) = &config.method {
        set(&mut doc, "method", v)?;
    }
    if let Some(v) = &config.asr {
        set(&mut doc, "asr", v)?;
    }
    if let Some(v) = &config.high_latitude {
        set(&mut doc, "high_latitude", v)?;
    }
    set(&mut doc, "include_duha", &config.include_duha)?;
    if let Some(v) = &config.fajr_angle {
        set(&mut doc, "fajr_angle", v)?;
    }
    if let Some(v) = &config.isha_angle {
        set(&mut doc, "isha_angle", v)?;
    }
    set(&mut doc, "notify", &config.notify)?;
    set(
        &mut doc,
        "notify_before_minutes",
        &config.notify_before_minutes,
    )?;
    set(&mut doc, "display_mode", &config.display_mode)?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    // Write beside the file and rename, so a reader never sees a half-written config.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_string())
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

/// Loads the config file (if present) and applies the overrides on top.
pub fn load(config: Option<PathBuf>, overrides: &Overrides) -> Result<Settings, String> {
    let path = config.or_else(default_config_path);
    let file = match &path {
        Some(p) => read_file_config(p)?,
        None => FileConfig::default(),
    };

    let latitude = overrides.latitude.or(file.latitude);
    let longitude = overrides.longitude.or(file.longitude);
    let (Some(latitude), Some(longitude)) = (latitude, longitude) else {
        let hint = path
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "a config file".into());
        return Err(format!("location not set: add latitude and longitude to {hint} or pass --latitude and --longitude"));
    };
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err("latitude must be within -90..90 and longitude within -180..180".into());
    }

    if file.notify_before_minutes > MAX_NOTIFY_BEFORE_MINUTES {
        return Err(format!(
            "notify_before_minutes must be 0 to {MAX_NOTIFY_BEFORE_MINUTES}"
        ));
    }

    let method = match overrides.method.or(file.method).unwrap_or(MethodName::Mwl) {
        MethodName::Mwl => Method::MuslimWorldLeague,
        MethodName::Egypt => Method::Egypt,
        MethodName::France => Method::France,
        MethodName::Isna => Method::Isna,
        MethodName::Karachi => Method::Karachi,
        MethodName::Turkey => Method::Turkey,
        MethodName::Makkah => Method::Makkah,
        MethodName::Malaysia => Method::Malaysia,
        MethodName::Russia => Method::Russia,
        MethodName::Custom => match (file.fajr_angle, file.isha_angle) {
            (Some(fajr), Some(isha)) => Method::Custom { fajr, isha },
            _ => {
                return Err(
                    "method \"custom\" needs fajr_angle and isha_angle in the config file".into(),
                )
            }
        },
    };
    let asr = match overrides.asr.or(file.asr).unwrap_or(AsrName::Standard) {
        AsrName::Standard => Asr::Standard,
        AsrName::Hanafi => Asr::Hanafi,
    };
    let high_latitude = match overrides
        .high_latitude
        .or(file.high_latitude)
        .unwrap_or(HighLatitudeName::NightMiddle)
    {
        HighLatitudeName::NightMiddle => HighLatitude::NightMiddle,
        HighLatitudeName::NightSeventh => HighLatitude::NightSeventh,
        HighLatitudeName::Angle => HighLatitude::AngleBased,
    };

    Ok(Settings {
        params: Params {
            latitude,
            longitude,
            method,
            asr,
            high_latitude,
        },
        include_duha: overrides.duha || file.include_duha,
        notify: file.notify,
        notify_before_minutes: file.notify_before_minutes,
        display_mode: file.display_mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(name: &str, text: Option<&str>) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prayer-config-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap();
        }
        path
    }

    #[test]
    fn writing_keeps_comments_and_updates_values() {
        let path = temp_config(
            "comments",
            Some("# my location\nlatitude = 31.5\nlongitude = 74.3\n# reminder\nnotify_before_minutes = 5\n"),
        );
        let mut config = read_file_config(&path).unwrap();
        config.notify_before_minutes = 15;
        write_file_config(&path, &config).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my location"));
        assert!(text.contains("# reminder"));
        assert!(text.contains("notify_before_minutes = 15"));
        assert!(!text.contains("notify_before_minutes = 5"));
    }

    #[test]
    fn a_written_config_reads_back_the_same() {
        let path = temp_config("roundtrip", None);
        let config = FileConfig {
            latitude: Some(31.5204),
            longitude: Some(74.3587),
            method: Some(MethodName::Custom),
            asr: Some(AsrName::Hanafi),
            high_latitude: Some(HighLatitudeName::Angle),
            include_duha: true,
            fajr_angle: Some(18.5),
            isha_angle: Some(17.0),
            notify: false,
            notify_before_minutes: 12,
            display_mode: DisplayMode::Time,
        };
        write_file_config(&path, &config).unwrap();
        assert_eq!(read_file_config(&path).unwrap(), config);
        assert!(load(Some(path), &Overrides::default()).is_ok());
    }

    #[test]
    fn a_location_needs_both_coordinates() {
        let mut config = FileConfig::default();
        assert!(!config.has_location());
        config.latitude = Some(10.0);
        assert!(!config.has_location());
        config.longitude = Some(20.0);
        assert!(config.has_location());
    }

    #[test]
    fn a_missing_file_reads_as_the_defaults() {
        let path = temp_config("missing", None);
        assert_eq!(read_file_config(&path).unwrap(), FileConfig::default());
    }
}
