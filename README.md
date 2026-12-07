# prayer-glance

The next prayer and a countdown, always in front of you: in your tmux status bar and in your system tray. One Rust core, computed offline from your latitude and longitude, no account and no network calls.

```
$ prayer-glance next
Asr in 01:23
$ prayer-glance today
  Fajr     05:19
  Sunrise  06:45
  Dhuhr    11:52
> Asr      15:22
  Maghrib  17:00
  Isha     18:25
```

Sunrise is listed because it is when Fajr ends.

## Status

| Part | State |
| :--- | :--- |
| `prayer-core`: calculation library | Working, tested against reference times |
| `prayer-glance`: command line | Working |
| tmux and tmux-powerline | Working (see below) |
| `prayer-tray`: system tray app (Linux) | Working: registers, publishes the countdown, tooltip, menu and notifications |

## Install on Ubuntu

Download the `.deb` package from the [releases page](https://github.com/54keesh/prayer-glance/releases) and install it. It puts all three programs in `/usr/bin`, adds "Prayer Glance" to the app grid and pulls in what it needs. It needs Ubuntu 22.04 or newer, on amd64:

```sh
sudo apt install ./prayer-glance_0.1.0-1_amd64.deb
```

To check the download first, put `SHA256SUMS` next to the `.deb` and run `sha256sum -c SHA256SUMS`.

Then open **Prayer Glance** from the app grid. On a first run it opens the settings window so you can pick your city, and the **Start at login** switch there turns on autostart. Afterwards the settings are in the tray menu, under `Settings…`. Nothing needs to be built or edited by hand.

To build the package yourself, on the oldest Ubuntu you want to support (a package built on a newer one will not install on an older one):

```sh
cargo install cargo-deb
make deb     # writes target/debian/prayer-glance_<version>-1_amd64.deb
```

## Windows and macOS (in progress)

The Windows and macOS app lives in `crates/prayer-desktop` and is built with [Tauri](https://tauri.app). It has a native tray icon and menu, notifications, a settings page, and a **Start at login** switch, and it uses the same `prayer-engine` as the Linux tray. Linux keeps its own lighter tray and GTK window.

- **macOS:** the countdown shows beside the icon in the menu bar, and there is no Dock icon.
- **Windows:** the tray has no text beside the icon, so the countdown and all of today's times are in the hover tooltip.
- **Builds:** the `Desktop builds` GitHub Actions workflow produces an installer for each system (run it from the Actions tab, or push to the `cross-platform` branch). The builds are not signed, so Windows SmartScreen and macOS Gatekeeper will warn when you open them.
- **On Linux** the crate also builds, only for development: `cd crates/prayer-desktop && cargo build`. It needs the WebKitGTK and appindicator development packages, and it is not part of the main workspace, so the Linux builds above never need them.

## Build and install from source

Needs Rust 1.89 or newer. The optional settings window (`prayer-settings`) also needs the GTK4 and libadwaita development files, for example `sudo apt install libgtk-4-dev libadwaita-1-dev` on Debian and Ubuntu.

```sh
cargo install --path crates/prayer-glance
cargo install --path crates/prayer-tray    # optional tray app
cargo install --path crates/prayer-settings    # optional settings window for the tray (needs GTK4 and libadwaita)
mkdir -p ~/.config/prayer-glance
cp config.example.toml ~/.config/prayer-glance/config.toml   # then edit your location
```

Without a config file you can pass the options directly:

```sh
prayer-glance --latitude 31.5204 --longitude 74.3587 --method karachi --asr hanafi next
```

## Configuration

See [`config.example.toml`](config.example.toml). The calculation method sets the Fajr and Isha angles (`mwl`, `egypt`, `france`, `isna`, `karachi`, `turkey`, `makkah`, `malaysia`, `russia`, or `custom` with your own angles). Asr is `standard` or `hanafi`.

## tmux

Plain tmux:

```tmux
set -g status-interval 30
set -g status-right '#(prayer-glance next) | %H:%M'
```

tmux-powerline: copy [`integrations/tmux-powerline/prayer_glance.sh`](integrations/tmux-powerline/prayer_glance.sh) to your segments folder and add a line to the right-hand segments in your theme (format `name background foreground`):

```sh
"prayer_glance 22 255"
```

- **v4 and newer (installed with tpm):** the segments folder is `~/.config/tmux-powerline/segments/`, and your theme lives in `~/.config/tmux-powerline/themes/`. Lines in the theme array have no trailing backslash.
- **v1.x (a git clone, for example in `~/.powerline`):** copy it into the clone's `segments/` folder, and give the theme line a trailing `\`.

`prayer-glance` must be on the `PATH` that tmux runs with, and its config is read from `~/.config/prayer-glance/config.toml`. The segment prints `Asr in 01:23` and refreshes at your `status-interval`. Tested on tmux 3.8 with tmux-powerline v1.4.0 and v4.0.0.

## Tray app

`prayer-tray` shows the next prayer in your system tray and refreshes every minute. It uses the StatusNotifierItem protocol, so it works on KDE Plasma, XFCE and other desktops that support it. On GNOME you need the AppIndicator extension (Ubuntu ships it as `ubuntu-appindicators`).

- **Countdown text:** it publishes `Asr in 01:23` as the title, the tooltip and the Ayatana label. Hosts built on AppIndicator can show the label next to the icon. Other hosts show it in the tooltip, and the menu lists today's times.
- **Display mode:** set `display_mode = "time"` in the config to show the time of the next prayer (`Asr: 15:42`) instead of the countdown. The default is `"countdown"`. Prayer-time and reminder messages replace the label in either mode.
- **Jumaah:** on Fridays Dhuhr is shown as Jumaah everywhere (label, menu, notifications and the command line).
- **Prayer time arrives:** for the minute after a prayer starts, the label (and `prayer-glance next`, so tmux too) reads `Time for Asr` before the countdown moves on to the next prayer. At sunrise it reads `Fajr time has ended`.
- **Menu:** today's times with an icon per prayer and the next one marked with 🟢. The rows only display information, so they are greyed out and not clickable, except the next prayer, which keeps the normal colour (clicking it only closes the menu). There is no Quit item; stop the tray with `pkill prayer-tray`. The icons are theme icon names (weather icons), so a theme without them shows none.
- **Tray icon:** the mosque emoji (🕌) as drawn by Noto Color Emoji, written to `~/.cache/prayer-glance/icons/` at startup.
- **Notifications:** at each prayer time it runs `notify-send` (best effort, silently skipped if it is missing). Set `notify = false` in the config to turn them off. Set `notify_before_minutes` (0 to 20, default 0 which is off) to also get a reminder such as `Isha in 20 minutes` that long before every prayer, including Sunrise and Duha. The label shows the same text for that minute.
- **Settings window:** the tray menu has a `Settings…` item that opens `prayer-settings`, a GTK4 and libadwaita window for the location, calculation method, Asr, high latitude, Duha, display mode and notifications. You can also run `prayer-settings` yourself. Changes are saved to the config as you make them, keeping any comments you wrote in the file. The Location group also has a city search: type a name, press Enter and pick a match to fill in the latitude and longitude. It uses the [Open-Meteo geocoding API](https://open-meteo.com/en/docs/geocoding-api) through `curl` (so it needs `curl` and a network connection), and only the text you type is sent.
- **Live reload:** the tray watches the config file and applies a change within a second, whether it came from the settings window or a text editor, so it never needs a restart. If the file becomes invalid it keeps the previous settings and prints the error to stderr.
- **First run:** with no location in the config, the tray stays up showing `Set your location` and opens the settings window. Search for your city there; as soon as both coordinates are saved the tray starts counting down, with no restart.
- **Config:** the same `~/.config/prayer-glance/config.toml` as the command line.

```sh
prayer-tray                    # run the tray app
prayer-tray notify-test        # send a sample notification, to check your notification daemon
prayer-tray autostart enable   # start at login (GNOME and other desktops that read ~/.config/autostart)
prayer-tray autostart disable
prayer-tray autostart status
```

`autostart enable` writes `~/.config/autostart/prayer-glance.desktop` pointing at the full path of the `prayer-tray` you ran it with, so it works even when `~/.cargo/bin` is not on the login `PATH`. Run it again after moving or reinstalling the binary.

The settings window has the same thing as a **Start at login** switch, which runs the same code: on writes that file, pointing at the `prayer-tray` next to `prayer-settings` (or the one on your `PATH`), and off removes it. It is not stored in the config file.

### Hyprland and Waybar (not tested by me)

Hyprland does not read `~/.config/autostart`. Start the tray from the Hyprland config instead:

```
exec-once = prayer-tray
```

For glanceable text in Waybar, a custom module is the safer option, because I do not know whether Waybar draws the tray label:

```jsonc
"custom/prayer": {
  "exec": "prayer-glance next",
  "interval": 30,
  "tooltip": false
}
```

Add `"custom/prayer"` to `modules-right`. If it shows nothing, use the full path to `prayer-glance` in `exec`.

I have confirmed that it registers with the tray watcher and publishes the label, title and tooltip over D-Bus. I have not yet confirmed how each desktop draws the label.

## How it is calculated

The sun's position for the date gives solar noon. Fajr and Isha are the moments the sun is a given angle below the horizon, sunrise and Maghrib are at the horizon, and Asr is when an object's shadow reaches its height (or twice its height for Hanafi). The formulas follow the algorithm documented at [praytimes.org](https://praytimes.org) (MIT licensed, by Hamid Zarrabi-Zadeh).

Times are approximate. Your local masjid may use different angles or add a few minutes, so check against it.

## Development

Plain `cargo build` and `cargo test` skip `prayer-settings`, so they work without GTK. Add `--workspace` to include it, which needs the GTK4 and libadwaita development files.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Credits

- Prayer time formulas: [praytimes.org](https://praytimes.org) (MIT).
- Tray icon: the mosque emoji image from [Noto Color Emoji](https://github.com/googlefonts/noto-emoji), rendered from the font (SIL Open Font License 1.1).
- City search: the [Open-Meteo geocoding API](https://open-meteo.com/en/docs/geocoding-api). Check its terms before using it heavily.

## Licence

MIT. See [LICENSE](LICENSE).
