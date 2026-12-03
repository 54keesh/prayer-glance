//! Configuration shared by the command line and the tray app.

use clap::ValueEnum;
use prayer_core::{Asr, HighLatitude, Method, Params};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, Copy, Deserialize, ValueEnum)]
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

#[derive(Clone, Copy, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum AsrName {
    Standard,
    Hanafi,
}

#[derive(Clone, Copy, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum HighLatitudeName {
    NightMiddle,
    NightSeventh,
    Angle,
}

/// What the tray label shows for the next prayer.
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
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

#[derive(Deserialize)]
#[serde(default, rename_all = "snake_case", deny_unknown_fields)]
struct FileConfig {
    latitude: Option<f64>,
    longitude: Option<f64>,
    method: Option<MethodName>,
    asr: Option<AsrName>,
    high_latitude: Option<HighLatitudeName>,
    include_duha: bool,
    fajr_angle: Option<f64>,
    isha_angle: Option<f64>,
    notify: bool,
    notify_before_minutes: u32,
    display_mode: DisplayMode,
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

/// Loads the config file (if present) and applies the overrides on top.
pub fn load(config: Option<PathBuf>, overrides: &Overrides) -> Result<Settings, String> {
    let path = config.or_else(default_config_path);
    let file: FileConfig = match &path {
        Some(p) if p.exists() => {
            let text = std::fs::read_to_string(p)
                .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
            toml::from_str(&text).map_err(|e| format!("invalid config {}: {e}", p.display()))?
        }
        _ => FileConfig::default(),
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
