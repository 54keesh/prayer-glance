use chrono::{DateTime, Local, Utc};
use clap::{Args, Parser, Subcommand, ValueEnum};
use prayer_core::{calculate, next_prayer, Asr, HighLatitude, Method, Params};
use serde::Deserialize;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Next prayer and countdown for tmux and status bars")]
struct Cli {
    /// Config file (default: ~/.config/prayer-glance/config.toml)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(flatten)]
    overrides: Overrides,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the next prayer with a countdown, e.g. "Asr in 01:23"
    Next {
        #[arg(long, value_enum, default_value_t = Style::Countdown)]
        style: Style,
    },
    /// Print today's prayer times
    Today,
}

#[derive(Clone, Copy, ValueEnum)]
enum Style {
    /// "Asr in 01:23"
    Countdown,
    /// "Asr 15:22"
    Time,
}

#[derive(Args, Default)]
struct Overrides {
    #[arg(long, global = true, allow_negative_numbers = true)]
    latitude: Option<f64>,
    #[arg(long, global = true, allow_negative_numbers = true)]
    longitude: Option<f64>,
    #[arg(long, global = true, value_enum)]
    method: Option<MethodName>,
    #[arg(long, global = true, value_enum)]
    asr: Option<AsrName>,
    #[arg(long, global = true, value_enum)]
    high_latitude: Option<HighLatitudeName>,
    /// Include Duha (15 minutes after sunrise)
    #[arg(long, global = true)]
    duha: bool,
}

#[derive(Clone, Copy, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
enum MethodName {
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
enum AsrName {
    Standard,
    Hanafi,
}

#[derive(Clone, Copy, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
enum HighLatitudeName {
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

struct Settings {
    params: Params,
    include_duha: bool,
}

fn load_settings(cli: &Cli) -> Result<Settings, String> {
    let path = cli
        .config
        .clone()
        .or_else(|| dirs::config_dir().map(|d| d.join("prayer-glance/config.toml")));
    let file: FileConfig = match &path {
        Some(p) if p.exists() => {
            let text = std::fs::read_to_string(p)
                .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
            toml::from_str(&text).map_err(|e| format!("invalid config {}: {e}", p.display()))?
        }
        _ => FileConfig::default(),
    };
    let o = &cli.overrides;

    let latitude = o.latitude.or(file.latitude);
    let longitude = o.longitude.or(file.longitude);
    let (Some(latitude), Some(longitude)) = (latitude, longitude) else {
        let hint = path
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "a config file".into());
        return Err(format!("location not set: add latitude and longitude to {hint} or pass --latitude and --longitude"));
    };
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err("latitude must be within -90..90 and longitude within -180..180".into());
    }

    let method = match o.method.or(file.method).unwrap_or(MethodName::Mwl) {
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
    let asr = match o.asr.or(file.asr).unwrap_or(AsrName::Standard) {
        AsrName::Standard => Asr::Standard,
        AsrName::Hanafi => Asr::Hanafi,
    };
    let high_latitude = match o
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
        include_duha: o.duha || file.include_duha,
    })
}

fn clock(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}

fn run(cli: &Cli) -> Result<(), String> {
    let settings = load_settings(cli)?;
    let now = Local::now();

    match &cli.command {
        Command::Next { style } => {
            let (prayer, time) = next_prayer(now, &settings.params, settings.include_duha)
                .map_err(|e| e.to_string())?;
            match style {
                Style::Time => println!("{} {}", prayer.name(), clock(time)),
                Style::Countdown => {
                    let seconds = (time - now.with_timezone(&Utc)).num_seconds().max(0);
                    let minutes = (seconds + 59) / 60;
                    println!(
                        "{} in {:02}:{:02}",
                        prayer.name(),
                        minutes / 60,
                        minutes % 60
                    );
                }
            }
        }
        Command::Today => {
            let times = calculate(now.date_naive(), &settings.params).map_err(|e| e.to_string())?;
            let (next, _) = next_prayer(now, &settings.params, settings.include_duha)
                .map_err(|e| e.to_string())?;
            for (prayer, time) in times.entries(settings.include_duha) {
                let marker = if prayer == next { ">" } else { " " };
                println!("{marker} {:<8} {}", prayer.name(), clock(time));
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("prayer-glance: {message}");
            ExitCode::FAILURE
        }
    }
}
