use chrono::{Datelike, Local};
use ksni::blocking::TrayMethods;
use prayer_config::{autostart, default_config_path};
use prayer_core::Prayer;
use prayer_engine::{ConfigWatcher, Engine, Row};
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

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

fn autostart(action: Option<&str>) -> Result<(), String> {
    match action {
        Some("enable") => {
            let exe =
                std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
            autostart::enable(&exe)?;
            println!(
                "autostart enabled: {} starts at login ({})",
                exe.display(),
                autostart::path()?.display()
            );
            Ok(())
        }
        Some("disable") => {
            if autostart::disable()? {
                println!(
                    "autostart disabled (removed {})",
                    autostart::path()?.display()
                );
            } else {
                println!("autostart was not enabled");
            }
            Ok(())
        }
        Some("status") => {
            println!(
                "{}",
                if autostart::is_enabled() {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            Ok(())
        }
        _ => Err("usage: prayer-tray autostart enable|disable|status".into()),
    }
}

const USAGE: &str = "usage: prayer-tray [autostart enable|disable|status | notify-test]\n\nWith no arguments, runs the tray app.";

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
    // On a first run there is no location yet. Rather than quit with nothing on screen, the engine
    // shows a prompt, we open the settings window, and it starts working once a location is saved.
    let mut watcher = ConfigWatcher::new(default_config_path());
    let initial = match watcher.initial() {
        Ok(settings) => settings,
        Err(message) => {
            eprintln!("prayer-tray: {message}");
            return ExitCode::FAILURE;
        }
    };
    let waiting_for_location = initial.is_none();
    let (mut engine, view) = match Engine::start(initial, Local::now()) {
        Ok(started) => started,
        Err(message) => {
            eprintln!("prayer-tray: {message}");
            return ExitCode::FAILURE;
        }
    };

    let handle = match (PrayerTray {
        label: view.label,
        rows: view.rows,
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

    loop {
        // Wake every second so a saved config shows up at once; the engine waits for the minute
        // to change before doing the per-minute work.
        thread::sleep(Duration::from_secs(1));
        let update = engine.tick(Local::now(), watcher.poll());
        for message in &update.messages {
            eprintln!("prayer-tray: {message}");
        }
        for text in &update.notifications {
            // Best effort: a missing notify-send must not stop the tray.
            let _ = notify(text);
        }
        if let Some(view) = update.view {
            handle.update(|tray| {
                tray.label = view.label;
                tray.rows = view.rows;
            });
        }
    }
}
