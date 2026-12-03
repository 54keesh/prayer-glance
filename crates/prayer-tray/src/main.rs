use chrono::{DateTime, Datelike, Local, Utc};
use ksni::blocking::TrayMethods;
use prayer_config::{default_config_path, load, location_is_set, DisplayMode, Overrides, Settings};
use prayer_core::{
    calculate, countdown_label, just_started, minutes_left, next_prayer, reminder_text, Prayer,
};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, SystemTime};

struct Row {
    prayer: Prayer,
    name: &'static str,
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

// The mosque emoji from Noto Color Emoji, trimmed to fill its frame.
const ICON_NAME: &str = "prayer-glance-mosque";
const ICON_PNG: &[u8] = include_bytes!("../assets/mosque.png");

fn icon_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("prayer-glance/icons"))
}

/// Writes the tray icon to the cache folder, which the tray host adds to its icon search path.
fn install_icon() -> Option<PathBuf> {
    let dir = icon_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(dir.join(format!("{ICON_NAME}.png")), ICON_PNG).ok()?;
    Some(dir)
}

struct PrayerTray {
    label: String,
    rows: Vec<Row>,
    icon_dir: Option<PathBuf>,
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
        match self.icon_dir {
            Some(_) => ICON_NAME.into(),
            None => "preferences-system-time".into(),
        }
    }

    fn icon_theme_path(&self) -> String {
        self.icon_dir
            .as_ref()
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_default()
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
                // Rows only display information, so they are disabled and not clickable. The next
                // prayer stays enabled so it is drawn in the normal colour instead of grey.
                StandardItem {
                    label: format!(
                        "{}   {}{}",
                        r.time,
                        r.name,
                        if r.is_next { "   🟢" } else { "" }
                    ),
                    icon_name: icon_for(r.prayer).into(),
                    enabled: r.is_next,
                    ..Default::default()
                }
                .into()
            })
            .collect();
        if !items.is_empty() {
            items.push(ksni::MenuItem::Separator);
        }
        items.push(
            StandardItem {
                label: "Settings…".into(),
                icon_name: "preferences-system".into(),
                activate: Box::new(|_| open_settings()),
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
    /// Set during the minute the reminder is due, with the text to send.
    reminder: Option<String>,
}

fn snapshot(settings: &Settings, now: DateTime<Local>) -> Result<Snapshot, String> {
    let next =
        next_prayer(now, &settings.params, settings.include_duha).map_err(|e| e.to_string())?;
    let today = calculate(now.date_naive(), &settings.params).map_err(|e| e.to_string())?;

    // For the minute after a prayer starts, say so before the countdown moves on.
    let started =
        just_started(now, &settings.params, settings.include_duha).map_err(|e| e.to_string())?;
    let seconds = (next.1 - now.with_timezone(&Utc)).num_seconds();
    // Dhuhr is Jumaah on Fridays, judged by the local day of the prayer in question.
    let next_weekday = next.1.with_timezone(&Local).weekday();
    let reminder = match started {
        None if settings.notify_before_minutes > 0
            && minutes_left(seconds) == i64::from(settings.notify_before_minutes) =>
        {
            Some(reminder_text(
                next.0,
                next_weekday,
                i64::from(settings.notify_before_minutes),
            ))
        }
        _ => None,
    };
    let label = match (&started, &reminder) {
        (Some(prayer), _) => prayer.announcement(now.weekday()),
        (None, Some(text)) => text.clone(),
        (None, None) => match settings.display_mode {
            DisplayMode::Countdown => countdown_label(next.0, next_weekday, seconds),
            DisplayMode::Time => format!(
                "{}: {}",
                next.0.name_on(next_weekday),
                next.1.with_timezone(&Local).format("%H:%M")
            ),
        },
    };

    let rows = today
        .entries(settings.include_duha)
        .into_iter()
        .map(|(prayer, time)| Row {
            prayer,
            name: prayer.name_on(now.weekday()),
            time: time.with_timezone(&Local).format("%H:%M").to_string(),
            is_next: prayer == next.0,
        })
        .collect();
    Ok(Snapshot {
        label,
        rows,
        next,
        reminder,
    })
}

fn notify(body: &str) -> Result<(), String> {
    let icon = icon_dir()
        .map(|dir| dir.join(format!("{ICON_NAME}.png")))
        .filter(|path| path.exists())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| "preferences-system-time".into());
    let status = Command::new("notify-send")
        .args([
            "--app-name",
            "prayer-glance",
            "--icon",
            &icon,
            "Prayer time",
            body,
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

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Starts the settings window, which sits next to this program when both were installed together.
fn open_settings() {
    let program = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("prayer-settings")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("prayer-settings"));
    match Command::new(&program).spawn() {
        Ok(mut child) => {
            // Reap it when the window closes.
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => eprintln!("prayer-tray: cannot start {}: {e}", program.display()),
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        None => return run_tray(),
        Some("autostart") => autostart(args.next().as_deref()),
        Some("notify-test") => notify(&Prayer::Asr.announcement(Local::now().weekday())),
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

/// Takes an exclusive lock held for the life of the process. `Ok(None)` means another instance
/// holds it; the kernel releases the lock on exit, so a crash leaves nothing stale.
fn single_instance_lock() -> std::io::Result<Option<File>> {
    let dir = dirs::runtime_dir()
        .or_else(dirs::cache_dir)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&dir)?;
    let file = File::create(dir.join("prayer-glance.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

fn run_tray() -> ExitCode {
    let _lock = match single_instance_lock() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("prayer-tray: already running");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("prayer-tray: cannot create the lock file: {e}");
            return ExitCode::FAILURE;
        }
    };
    // On a first run there is no location yet. Rather than quit with nothing on screen, show a
    // prompt, open the settings window and start working once a location is saved.
    let waiting_for_location = matches!(location_is_set(), Ok(false));
    let mut settings: Option<Settings> = None;
    let mut pending: Option<(Prayer, DateTime<Utc>)> = None;
    let (label, rows) = if waiting_for_location {
        ("Set your location".to_string(), Vec::new())
    } else {
        let loaded = match load(None, &Overrides::default()) {
            Ok(s) => s,
            Err(message) => {
                eprintln!("prayer-tray: {message}");
                return ExitCode::FAILURE;
            }
        };
        let first = match snapshot(&loaded, Local::now()) {
            Ok(s) => s,
            Err(message) => {
                eprintln!("prayer-tray: {message}");
                return ExitCode::FAILURE;
            }
        };
        settings = Some(loaded);
        pending = Some(first.next);
        (first.label, first.rows)
    };

    let handle = match (PrayerTray {
        label,
        rows,
        icon_dir: install_icon(),
    })
    .spawn()
    {
        Ok(handle) => handle,
        Err(e) => {
            eprintln!("prayer-tray: cannot register the tray icon: {e}");
            return ExitCode::FAILURE;
        }
    };
    if waiting_for_location {
        eprintln!("prayer-tray: no location set yet, opening the settings window");
        open_settings();
    }

    // The prayer time a reminder was last sent for, so it goes out once even after a suspend.
    let mut reminded: Option<DateTime<Utc>> = None;
    let config_path = default_config_path();
    let mut config_stamp = config_path.as_deref().and_then(modified);
    let mut last_minute = Local::now().timestamp() / 60;
    loop {
        // Wake every second so a saved config shows up at once; the per-minute work waits for
        // the minute to change.
        thread::sleep(Duration::from_secs(1));
        let now = Local::now();
        let stamp = config_path.as_deref().and_then(modified);
        let config_changed = stamp != config_stamp;
        let minute = now.timestamp() / 60;
        let new_minute = minute != last_minute;
        if !config_changed && !new_minute {
            continue;
        }

        if config_changed {
            config_stamp = stamp;
            match load(None, &Overrides::default()) {
                Ok(s) => settings = Some(s),
                Err(message) if settings.is_some() => {
                    eprintln!("prayer-tray: keeping the old settings: {message}")
                }
                // Still waiting for a first location. Saving the latitude before the longitude
                // is expected, so only report a location that is set but unusable.
                Err(message) => {
                    if matches!(location_is_set(), Ok(true)) {
                        eprintln!("prayer-tray: {message}");
                    }
                }
            }
        }
        if new_minute {
            last_minute = minute;
        }
        let Some(current) = settings.as_ref() else {
            continue;
        };
        if new_minute && current.notify {
            if let Some((prayer, at)) = pending {
                // Best effort: a missing notify-send must not stop the tray.
                if now.with_timezone(&Utc) >= at {
                    let weekday = at.with_timezone(&Local).weekday();
                    let _ = notify(&prayer.announcement(weekday));
                }
            }
        }
        match snapshot(current, now) {
            Ok(s) => {
                if let Some(text) = &s.reminder {
                    if current.notify && reminded != Some(s.next.1) {
                        let _ = notify(text);
                    }
                    reminded = Some(s.next.1);
                }
                pending = Some(s.next);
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
