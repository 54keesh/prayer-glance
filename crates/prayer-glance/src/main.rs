use chrono::{DateTime, Datelike, Local, Utc};
use clap::{Args, Parser, Subcommand, ValueEnum};
use prayer_config::{AsrName, HighLatitudeName, MethodName, Overrides};
use prayer_core::{calculate, countdown_label, just_started, next_prayer};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Next prayer and countdown for tmux and status bars")]
struct Cli {
    /// Config file (default: ~/.config/prayer-glance/config.toml)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(flatten)]
    overrides: Flags,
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

#[derive(Args)]
struct Flags {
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

impl From<&Flags> for Overrides {
    fn from(f: &Flags) -> Self {
        Overrides {
            latitude: f.latitude,
            longitude: f.longitude,
            method: f.method,
            asr: f.asr,
            high_latitude: f.high_latitude,
            duha: f.duha,
        }
    }
}

fn clock(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}

fn run(cli: &Cli) -> Result<(), String> {
    let settings = prayer_config::load(cli.config.clone(), &(&cli.overrides).into())?;
    let now = Local::now();

    match &cli.command {
        Command::Next { style } => {
            let (prayer, time) = next_prayer(now, &settings.params, settings.include_duha)
                .map_err(|e| e.to_string())?;
            let weekday = time.with_timezone(&Local).weekday();
            match style {
                Style::Time => println!("{} {}", prayer.name_on(weekday), clock(time)),
                Style::Countdown => {
                    if let Some(started) =
                        just_started(now, &settings.params, settings.include_duha)
                            .map_err(|e| e.to_string())?
                    {
                        println!("{}", started.announcement(now.weekday()));
                        return Ok(());
                    }
                    let seconds = (time - now.with_timezone(&Utc)).num_seconds();
                    println!("{}", countdown_label(prayer, weekday, seconds));
                }
            }
        }
        Command::Today => {
            let times = calculate(now.date_naive(), &settings.params).map_err(|e| e.to_string())?;
            let (next, _) = next_prayer(now, &settings.params, settings.include_duha)
                .map_err(|e| e.to_string())?;
            for (prayer, time) in times.entries(settings.include_duha) {
                let marker = if prayer == next { ">" } else { " " };
                println!(
                    "{marker} {:<8} {}",
                    prayer.name_on(now.weekday()),
                    clock(time)
                );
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
