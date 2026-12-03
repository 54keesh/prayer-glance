use chrono::{DateTime, Local, Utc};
use ksni::blocking::TrayMethods;
use prayer_config::{load, Overrides, Settings};
use prayer_core::{calculate, just_started, next_prayer, Prayer};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

struct Row {
    prayer: Prayer,
    time: String,
    is_next: bool,
}

/// Icon theme names, so no image files are bundled. A theme without them shows no icon.
fn icon_for(prayer: Prayer) -> &'static str {
    match prayer {
        Prayer::Fajr | Prayer::Isha => "weather-clear-night",
        Prayer::Sunrise | Prayer::Duha | Prayer::Dhuhr => "weather-clear",
        Prayer::Asr => "weather-few-clouds",
        Prayer::Maghrib => "weather-few-clouds-night",
    }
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
                    r.prayer.name(),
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
                // Times first so they line up in a proportional font; the marker goes last so it
                // does not shift the columns.
                StandardItem {
                    label: format!(
                        "{}   {}{}",
                        r.time,
                        r.prayer.name(),
                        if r.is_next { "   ◀" } else { "" }
                    ),
                    icon_name: icon_for(r.prayer).into(),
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

    // For the minute after a prayer starts, say so before the countdown moves on.
    let label = match just_started(now, &settings.params, settings.include_duha)
        .map_err(|e| e.to_string())?
    {
        Some(started) => started.announcement(),
        None => {
            let seconds = (next.1 - now.with_timezone(&Utc)).num_seconds().max(0);
            let minutes = (seconds + 59) / 60;
            format!(
                "{} in {:02}:{:02}",
                next.0.name(),
                minutes / 60,
                minutes % 60
            )
        }
    };

    let rows = today
        .entries(settings.include_duha)
        .into_iter()
        .map(|(prayer, time)| Row {
            prayer,
            time: time.with_timezone(&Local).format("%H:%M").to_string(),
            is_next: prayer == next.0,
        })
        .collect();
    Ok(Snapshot { label, rows, next })
}

fn notify(prayer: Prayer) -> Result<(), String> {
    let body = prayer.announcement();
    let status = Command::new("notify-send")
        .args([
            "--app-name",
            "prayer-glance",
            "--icon",
            "preferences-system-time",
            "Prayer time",
            &body,
        ])
        .status()
        .map_err(|e| format!("cannot run notify-send: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("notify-send exited with {status}"))
    }
}

const AUTOSTART_FILE: &str = "prayer-glance.desktop";

fn autostart_path() -> Result<PathBuf, String> {
    dirs::config_dir()
        .map(|dir| dir.join("autostart").join(AUTOSTART_FILE))
        .ok_or_else(|| "cannot find the config directory".to_string())
}

fn desktop_entry(exe: &str) -> String {
    // Exec values with spaces must be quoted, and quotes and backslashes escaped.
    let exec = if exe.contains(' ') {
        format!("\"{}\"", exe.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        exe.to_string()
    };
    format!(
        "[Desktop Entry]\nType=Application\nName=Prayer Glance\nComment=Next prayer countdown in the system tray\nExec={exec}\nIcon=preferences-system-time\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

fn autostart(action: Option<&str>) -> Result<(), String> {
    let path = autostart_path()?;
    match action {
        Some("enable") => {
            let exe =
                std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
            let exe = exe.to_str().ok_or("the program path is not valid UTF-8")?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
            std::fs::write(&path, desktop_entry(exe))
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            println!(
                "autostart enabled: {} starts at login ({})",
                exe,
                path.display()
            );
            Ok(())
        }
        Some("disable") => {
            match std::fs::remove_file(&path) {
                Ok(()) => println!("autostart disabled (removed {})", path.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("autostart was not enabled")
                }
                Err(e) => return Err(format!("cannot remove {}: {e}", path.display())),
            }
            Ok(())
        }
        Some("status") => {
            println!("{}", if path.exists() { "enabled" } else { "disabled" });
            Ok(())
        }
        _ => Err("usage: prayer-tray autostart enable|disable|status".into()),
    }
}

const USAGE: &str = "usage: prayer-tray [autostart enable|disable|status | notify-test]\n\nWith no arguments, runs the tray app.";

fn seconds_until_next_minute() -> u64 {
    60 - (Local::now().timestamp() as u64 % 60)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        None => return run_tray(),
        Some("autostart") => autostart(args.next().as_deref()),
        Some("notify-test") => notify(Prayer::Asr),
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown argument \"{other}\"\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("prayer-tray: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run_tray() -> ExitCode {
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
            // Best effort: a missing notify-send must not stop the tray.
            let _ = notify(pending.0);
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

#[cfg(test)]
mod tests {
    use super::desktop_entry;

    #[test]
    fn desktop_entry_uses_the_absolute_path() {
        let entry = desktop_entry("/home/me/.cargo/bin/prayer-tray");
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nExec=/home/me/.cargo/bin/prayer-tray\n"));
        assert!(entry.contains("\nType=Application\n"));
    }

    #[test]
    fn desktop_entry_quotes_paths_with_spaces() {
        let entry = desktop_entry("/home/my user/bin/prayer-tray");
        assert!(entry.contains("\nExec=\"/home/my user/bin/prayer-tray\"\n"));
    }
}
