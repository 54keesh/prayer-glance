//! Start at login: a desktop entry in the user's autostart folder.
//!
//! Shared by `prayer-tray autostart ...` and the settings window, so both do the same thing.

use std::path::{Path, PathBuf};

const FILE_NAME: &str = "prayer-glance.desktop";

/// Where the login entry lives, in the user's autostart folder.
pub fn path() -> Result<PathBuf, String> {
    dirs::config_dir()
        .map(|dir| dir.join("autostart").join(FILE_NAME))
        .ok_or_else(|| "cannot find the config directory".to_string())
}

/// The desktop entry that starts the tray at login.
pub fn desktop_entry(exe: &str) -> String {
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

/// Starts `exe` at login. Use the full path, because the login `PATH` is often short.
pub fn enable(exe: &Path) -> Result<(), String> {
    enable_at(&path()?, exe)
}

/// Stops starting at login. Returns false when it was not enabled.
pub fn disable() -> Result<bool, String> {
    disable_at(&path()?)
}

pub fn is_enabled() -> bool {
    path().map(|p| p.exists()).unwrap_or(false)
}

fn enable_at(path: &Path, exe: &Path) -> Result<(), String> {
    let exe = exe.to_str().ok_or("the program path is not valid UTF-8")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::write(path, desktop_entry(exe))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn disable_at(path: &Path) -> Result<bool, String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_entry(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("prayer-autostart-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("autostart").join(FILE_NAME)
    }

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

    #[test]
    fn enabling_writes_the_entry_and_disabling_removes_it() {
        let path = temp_entry("toggle");
        enable_at(&path, Path::new("/usr/bin/prayer-tray")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\nExec=/usr/bin/prayer-tray\n"));

        assert!(disable_at(&path).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn disabling_when_not_enabled_is_not_an_error() {
        let path = temp_entry("absent");
        assert!(!disable_at(&path).unwrap());
    }

    #[test]
    fn enabling_twice_just_rewrites_the_entry() {
        let path = temp_entry("twice");
        enable_at(&path, Path::new("/old/prayer-tray")).unwrap();
        enable_at(&path, Path::new("/new/prayer-tray")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Exec=/new/prayer-tray"));
        assert!(!text.contains("/old/"));
    }
}
