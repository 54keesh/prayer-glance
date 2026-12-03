use chrono::{DateTime, Local, Utc};
use ksni::blocking::TrayMethods;
use prayer_config::{load, Overrides, Settings};
use prayer_core::{calculate, next_prayer, Prayer};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

struct Row {
    name: &'static str,
    time: String,
    is_next: bool,
}

struct PrayerTray {
    label: String,
    rows: Vec<Row>,
}

impl PrayerTray {
    fn description(&self) -> String {
        self.rows
            .iter()
            .map(|r| {
                format!(
                    "{}{:<8} {}",
                    if r.is_next { "> " } else { "  " },
                    r.name,
                    r.time
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl ksni::Tray for PrayerTray {
    fn id(&self) -> String {
        "prayer-glance".into()
    }

    fn title(&self) -> String {
        self.label.clone()
    }

    fn icon_name(&self) -> String {
        "preferences-system-time".into()
    }

    fn x_ayatana_label(&self) -> String {
        self.label.clone()
    }

    fn x_ayatana_label_guide(&self) -> String {
        "Maghrib in 00:00".into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.label.clone(),
            description: self.description(),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let mut items: Vec<ksni::MenuItem<Self>> = self
            .rows
            .iter()
            .map(|r| {
                StandardItem {
                    label: format!(
                        "{}{:<8} {}",
                        if r.is_next { "▶ " } else { "    " },
                        r.name,
                        r.time
                    ),
                    ..Default::default()
                }
                .into()
            })
            .collect();
        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

struct Snapshot {
    label: String,
    rows: Vec<Row>,
    next: (Prayer, DateTime<Utc>),
}

fn snapshot(settings: &Settings, now: DateTime<Local>) -> Result<Snapshot, String> {
    let next =
        next_prayer(now, &settings.params, settings.include_duha).map_err(|e| e.to_string())?;
    let today = calculate(now.date_naive(), &settings.params).map_err(|e| e.to_string())?;

    let seconds = (next.1 - now.with_timezone(&Utc)).num_seconds().max(0);
    let minutes = (seconds + 59) / 60;
    let label = format!(
        "{} in {:02}:{:02}",
        next.0.name(),
        minutes / 60,
        minutes % 60
    );

    let rows = today
        .entries(settings.include_duha)
        .into_iter()
        .map(|(prayer, time)| Row {
            name: prayer.name(),
            time: time.with_timezone(&Local).format("%H:%M").to_string(),
            is_next: prayer == next.0,
        })
        .collect();
    Ok(Snapshot { label, rows, next })
}

fn notify(prayer: Prayer) {
    let body = if prayer == Prayer::Sunrise {
        "Sunrise: Fajr time has ended".to_string()
    } else {
        format!("Time for {}", prayer.name())
    };
    // Best effort: a missing notify-send must not stop the tray.
    let _ = Command::new("notify-send")
        .args([
            "--app-name",
            "prayer-glance",
            "--icon",
            "preferences-system-time",
            "Prayer time",
            &body,
        ])
        .status();
}

fn seconds_until_next_minute() -> u64 {
    60 - (Local::now().timestamp() as u64 % 60)
}

fn main() -> ExitCode {
    let settings = match load(None, &Overrides::default()) {
        Ok(s) => s,
        Err(message) => {
            eprintln!("prayer-tray: {message}");
            return ExitCode::FAILURE;
        }
    };
    let first = match snapshot(&settings, Local::now()) {
        Ok(s) => s,
        Err(message) => {
            eprintln!("prayer-tray: {message}");
            return ExitCode::FAILURE;
        }
    };

    let mut pending = first.next;
    let handle = match (PrayerTray {
        label: first.label,
        rows: first.rows,
    })
    .spawn()
    {
        Ok(handle) => handle,
        Err(e) => {
            eprintln!("prayer-tray: cannot register the tray icon: {e}");
            return ExitCode::FAILURE;
        }
    };

    loop {
        thread::sleep(Duration::from_secs(seconds_until_next_minute()));
        let now = Local::now();
        if now.with_timezone(&Utc) >= pending.1 {
            notify(pending.0);
        }
        match snapshot(&settings, now) {
            Ok(s) => {
                pending = s.next;
                handle.update(|tray| {
                    tray.label = s.label;
                    tray.rows = s.rows;
                });
            }
            Err(message) => eprintln!("prayer-tray: {message}"),
        }
    }
}
