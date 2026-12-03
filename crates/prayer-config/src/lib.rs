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

#[derive(Deserialize, Default)]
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
    })
}
