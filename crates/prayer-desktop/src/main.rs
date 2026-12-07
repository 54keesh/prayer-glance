//! Prayer Glance for Windows and macOS: a native tray icon and menu, and a settings window.
//!
//! Linux keeps its own lighter tray (`prayer-tray`) and GTK window (`prayer-settings`); this crate
//! builds on Linux only so it can be developed and tested there. What to show and send comes from
//! `prayer-engine`, the same logic the Linux tray uses.

// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::Local;
use prayer_config::{
    default_config_path, read_file_config, write_file_config, AsrName, DisplayMode, FileConfig,
    HighLatitudeName, MethodName,
};
use prayer_engine::{ConfigWatcher, Engine, View};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_notification::NotificationExt;

/// The config as the settings page sees it. `FileConfig` itself is not serialisable.
#[derive(Serialize, Deserialize)]
struct ConfigDto {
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

impl From<FileConfig> for ConfigDto {
    fn from(c: FileConfig) -> Self {
        Self {
            latitude: c.latitude,
            longitude: c.longitude,
            method: c.method,
            asr: c.asr,
            high_latitude: c.high_latitude,
            include_duha: c.include_duha,
            fajr_angle: c.fajr_angle,
            isha_angle: c.isha_angle,
            notify: c.notify,
            notify_before_minutes: c.notify_before_minutes,
            display_mode: c.display_mode,
        }
    }
}

impl From<ConfigDto> for FileConfig {
    fn from(c: ConfigDto) -> Self {
        Self {
            latitude: c.latitude,
            longitude: c.longitude,
            method: c.method,
            asr: c.asr,
            high_latitude: c.high_latitude,
            include_duha: c.include_duha,
            fajr_angle: c.fajr_angle,
            isha_angle: c.isha_angle,
            notify: c.notify,
            notify_before_minutes: c.notify_before_minutes,
            display_mode: c.display_mode,
        }
    }
}

#[tauri::command]
fn get_config() -> Result<ConfigDto, String> {
    let path = default_config_path().ok_or("cannot find the config directory")?;
    read_file_config(&path).map(Into::into)
}

#[tauri::command]
fn save_config(config: ConfigDto) -> Result<(), String> {
    let path = default_config_path().ok_or("cannot find the config directory")?;
    write_file_config(&path, &config.into())
}

#[tauri::command]
async fn search_city(query: String) -> Result<Vec<prayer_geocode::Place>, String> {
    tauri::async_runtime::spawn_blocking(move || prayer_geocode::search(&query))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| e.to_string())
}

/// Hover text: the label, then today's times with the next one marked.
fn tooltip(view: &View) -> String {
    let mut lines = vec![view.label.clone()];
    lines.extend(view.rows.iter().map(|r| {
        format!(
            "{}{:<8} {}",
            if r.is_next { "> " } else { "  " },
            r.name,
            r.time
        )
    }));
    lines.join("\n")
}

/// A native menu: today's times (the next one enabled, so it keeps the normal colour), then
/// Settings and Quit.
fn build_menu(app: &AppHandle, view: &View) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for row in &view.rows {
        let marker = if row.is_next { "   🟢" } else { "" };
        let text = format!("{}   {}{}", row.time, row.name, marker);
        let item = MenuItem::with_id(
            app,
            format!("row-{}", row.name),
            text,
            row.is_next,
            None::<&str>,
        )?;
        menu.append(&item)?;
    }
    if !view.rows.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&MenuItem::with_id(
        app,
        "settings",
        "Settings…",
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

/// Opens the settings window, or brings the open one to the front. The window is built on its own
/// thread because building one from a menu callback can deadlock on Windows.
fn open_settings(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(window) = app.get_webview_window("settings") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
        let built =
            WebviewWindowBuilder::new(&app, "settings", WebviewUrl::App("index.html".into()))
                .title("Prayer Glance Settings")
                .inner_size(520.0, 780.0)
                .build();
        if let Err(e) = built {
            eprintln!("prayer-desktop: cannot open the settings window: {e}");
        }
    });
}

fn notify(app: &AppHandle, text: &str) {
    let shown = app
        .notification()
        .builder()
        .title("Prayer time")
        .body(text)
        .show();
    if let Err(e) = shown {
        eprintln!("prayer-desktop: cannot show a notification: {e}");
    }
}

fn main() {
    let app = tauri::Builder::default()
        // A second launch opens the settings window of the one that is already running.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_settings(app)
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            search_city,
            get_autostart,
            set_autostart
        ])
        .setup(|app| {
            // A menu bar app: no Dock icon.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            // macOS asks the user once; elsewhere this answers at once.
            let _ = handle.notification().request_permission();

            let mut watcher = ConfigWatcher::new(default_config_path());
            let initial = watcher.initial()?;
            let waiting_for_location = initial.is_none();
            let (mut engine, view) = Engine::start(initial, Local::now())?;

            let menu = build_menu(&handle, &view)?;
            let tray = TrayIconBuilder::with_id("main")
                .icon(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
                .menu(&menu)
                .show_menu_on_left_click(true)
                .tooltip(tooltip(&view))
                .title(&view.label)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "settings" => open_settings(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            if waiting_for_location {
                open_settings(&handle);
            }

            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                let update = engine.tick(Local::now(), watcher.poll());
                for message in &update.messages {
                    eprintln!("prayer-desktop: {message}");
                }
                for text in &update.notifications {
                    notify(&handle, text);
                }
                if let Some(view) = update.view {
                    if let Ok(menu) = build_menu(&handle, &view) {
                        let _ = tray.set_menu(Some(menu));
                    }
                    // The title shows beside the icon on macOS; Windows only has the tooltip.
                    let _ = tray.set_title(Some(view.label.clone()));
                    let _ = tray.set_tooltip(Some(tooltip(&view)));
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Prayer Glance");

    // Closing the settings window must not quit a tray app.
    app.run(|_app, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                api.prevent_exit();
            }
        }
    });
}
