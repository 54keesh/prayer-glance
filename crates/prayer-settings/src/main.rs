use adw::prelude::*;
use gtk::glib;
use prayer_config::{
    autostart, default_config_path, read_file_config, write_file_config, AsrName, DisplayMode,
    FileConfig, HighLatitudeName, MethodName, MAX_NOTIFY_BEFORE_MINUTES,
};
use prayer_geocode as geocode;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

const APP_ID: &str = "dev.prayerglance.Settings";

static METHODS: [(MethodName, &str); 10] = [
    (MethodName::Mwl, "Muslim World League"),
    (MethodName::Egypt, "Egypt (Survey Authority)"),
    (MethodName::France, "France (UOIF)"),
    (MethodName::Isna, "North America (ISNA)"),
    (MethodName::Karachi, "Karachi, Islamic Sciences"),
    (MethodName::Turkey, "Turkey (Diyanet)"),
    (MethodName::Makkah, "Makkah (Umm al-Qura)"),
    (MethodName::Malaysia, "Malaysia (JAKIM)"),
    (MethodName::Russia, "Russia"),
    (MethodName::Custom, "Custom angles"),
];
static ASRS: [(AsrName, &str); 2] = [
    (AsrName::Standard, "Standard (Shafi, Maliki, Hanbali)"),
    (AsrName::Hanafi, "Hanafi"),
];
static HIGH_LATITUDES: [(HighLatitudeName, &str); 3] = [
    (HighLatitudeName::NightMiddle, "Middle of the night"),
    (HighLatitudeName::NightSeventh, "Seventh of the night"),
    (HighLatitudeName::Angle, "Angle based"),
];
static DISPLAY_MODES: [(DisplayMode, &str); 2] = [
    (DisplayMode::Countdown, "Countdown"),
    (DisplayMode::Time, "Time"),
];

// Defaults the loader uses when the file leaves these out.
const DEFAULT_METHOD: MethodName = MethodName::Mwl;
const DEFAULT_ASR: AsrName = AsrName::Standard;
const DEFAULT_HIGH_LATITUDE: HighLatitudeName = HighLatitudeName::NightMiddle;
const DEFAULT_FAJR_ANGLE: f64 = 18.0;
const DEFAULT_ISHA_ANGLE: f64 = 17.0;

type Edit<'a> = &'a dyn Fn(&mut FileConfig);
type Save = Rc<dyn Fn(Edit)>;

fn index_of<T: PartialEq + Copy>(items: &[(T, &str)], value: T) -> u32 {
    items.iter().position(|(v, _)| *v == value).unwrap_or(0) as u32
}

fn combo<T: Copy + 'static>(
    title: &str,
    subtitle: Option<&str>,
    items: &'static [(T, &'static str)],
    selected: u32,
    on_change: impl Fn(T) + 'static,
) -> adw::ComboRow {
    let labels: Vec<&str> = items.iter().map(|(_, label)| *label).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&labels))
        .selected(selected)
        .build();
    if let Some(subtitle) = subtitle {
        row.set_subtitle(subtitle);
    }
    row.connect_selected_notify(move |row| {
        if let Some((value, _)) = items.get(row.selected() as usize) {
            on_change(*value);
        }
    });
    row
}

fn switch_row(title: &str, subtitle: Option<&str>, active: bool) -> (adw::ActionRow, gtk::Switch) {
    let switch = gtk::Switch::builder()
        .active(active)
        .valign(gtk::Align::Center)
        .build();
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable_widget(&switch)
        .build();
    if let Some(subtitle) = subtitle {
        row.set_subtitle(subtitle);
    }
    row.add_suffix(&switch);
    (row, switch)
}

fn spin_row(
    title: &str,
    subtitle: Option<&str>,
    value: f64,
    range: (f64, f64),
    step: f64,
    digits: u32,
) -> (adw::ActionRow, gtk::SpinButton) {
    let adjustment = gtk::Adjustment::new(value, range.0, range.1, step, step * 10.0, 0.0);
    let spin = gtk::SpinButton::new(Some(&adjustment), step, digits);
    spin.set_valign(gtk::Align::Center);
    spin.set_numeric(true);
    let row = adw::ActionRow::builder().title(title).build();
    if let Some(subtitle) = subtitle {
        row.set_subtitle(subtitle);
    }
    row.add_suffix(&spin);
    (row, spin)
}

type Rows = Rc<RefCell<Vec<adw::ActionRow>>>;

/// Everything the city search needs to show progress and fill in the location.
#[derive(Clone)]
struct CitySearch {
    entry: gtk::Entry,
    button: gtk::Button,
    results: adw::PreferencesGroup,
    rows: Rows,
    lat: gtk::SpinButton,
    lon: gtk::SpinButton,
    overlay: adw::ToastOverlay,
}

impl CitySearch {
    fn toast(&self, message: &str) {
        self.overlay.add_toast(adw::Toast::new(message));
    }

    fn clear_results(&self) {
        for row in self.rows.borrow_mut().drain(..) {
            self.results.remove(&row);
        }
        self.results.set_visible(false);
    }

    /// Looks the typed name up without blocking the window, then lists the matches.
    fn run(&self) {
        let query = self.entry.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.button.set_sensitive(false);
        self.button.set_label("Searching…");

        let this = self.clone();
        glib::spawn_future_local(async move {
            let outcome = gtk::gio::spawn_blocking(move || geocode::search(&query)).await;
            this.button.set_sensitive(true);
            this.button.set_label("Search");
            this.clear_results();

            let places = match outcome {
                Ok(Ok(places)) => places,
                Ok(Err(message)) => return this.toast(&message),
                Err(_) => return this.toast("The search stopped unexpectedly"),
            };
            if places.is_empty() {
                return this.toast("No place found with that name");
            }
            for place in places {
                // Row titles are markup, so a name with an ampersand must be escaped.
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&place.label).as_str())
                    .subtitle(format!("{:.4}, {:.4}", place.latitude, place.longitude))
                    .activatable(true)
                    .build();
                let picked = this.clone();
                row.connect_activated(move |_| {
                    picked.lat.set_value(place.latitude);
                    picked.lon.set_value(place.longitude);
                    picked.clear_results();
                    picked.toast(&format!("Location set to {}", place.label));
                });
                this.results.add(&row);
                this.rows.borrow_mut().push(row);
            }
            this.results.set_visible(true);
        });
    }
}

/// The Location group, and a results group that stays hidden until a search finds something.
fn location_group(
    config: &FileConfig,
    save: &Save,
    overlay: &adw::ToastOverlay,
) -> (adw::PreferencesGroup, adw::PreferencesGroup) {
    let unset = config.latitude.is_none() || config.longitude.is_none();
    let group = adw::PreferencesGroup::builder()
        .title("Location")
        .description(if unset {
            "Not set yet. Prayer times need both a latitude and a longitude."
        } else {
            "Used to calculate prayer times."
        })
        .build();

    let (lat_row, lat) = spin_row(
        "Latitude",
        Some("Degrees, north is positive"),
        config.latitude.unwrap_or(0.0),
        (-90.0, 90.0),
        0.01,
        4,
    );
    let (lon_row, lon) = spin_row(
        "Longitude",
        Some("Degrees, east is positive"),
        config.longitude.unwrap_or(0.0),
        (-180.0, 180.0),
        0.01,
        4,
    );
    let s = save.clone();
    lat.connect_value_changed(move |spin| {
        let value = spin.value();
        s(&|c| c.latitude = Some(value));
    });
    let s = save.clone();
    lon.connect_value_changed(move |spin| {
        let value = spin.value();
        s(&|c| c.longitude = Some(value));
    });

    let entry = gtk::Entry::builder()
        .placeholder_text("City name")
        .width_chars(16)
        .valign(gtk::Align::Center)
        .build();
    let button = gtk::Button::builder()
        .label("Search")
        .valign(gtk::Align::Center)
        .build();
    let search_row = adw::ActionRow::builder()
        .title("Find your city")
        .subtitle("Only the text you type is sent")
        .build();
    search_row.add_suffix(&entry);
    search_row.add_suffix(&button);

    let results = adw::PreferencesGroup::builder()
        .title("Search results")
        .description("Pick one to fill in the latitude and longitude.")
        .visible(false)
        .build();
    let search = CitySearch {
        entry: entry.clone(),
        button: button.clone(),
        results: results.clone(),
        rows: Rows::default(),
        lat: lat.clone(),
        lon: lon.clone(),
        overlay: overlay.clone(),
    };
    let on_click = search.clone();
    button.connect_clicked(move |_| on_click.run());
    entry.connect_activate(move |_| search.run());

    group.add(&search_row);
    group.add(&lat_row);
    group.add(&lon_row);
    (group, results)
}

fn calculation_group(config: &FileConfig, save: &Save) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Calculation")
        .build();

    let method = config.method.unwrap_or(DEFAULT_METHOD);

    // The angle rows only matter for the custom method, so they show only then.
    let (fajr_row, fajr) = spin_row(
        "Fajr angle",
        Some("Degrees below the horizon"),
        config.fajr_angle.unwrap_or(DEFAULT_FAJR_ANGLE),
        (0.0, 30.0),
        0.5,
        1,
    );
    let (isha_row, isha) = spin_row(
        "Isha angle",
        Some("Degrees below the horizon"),
        config.isha_angle.unwrap_or(DEFAULT_ISHA_ANGLE),
        (0.0, 30.0),
        0.5,
        1,
    );
    fajr_row.set_visible(method == MethodName::Custom);
    isha_row.set_visible(method == MethodName::Custom);
    let s = save.clone();
    fajr.connect_value_changed(move |spin| {
        let value = spin.value();
        s(&|c| c.fajr_angle = Some(value));
    });
    let s = save.clone();
    isha.connect_value_changed(move |spin| {
        let value = spin.value();
        s(&|c| c.isha_angle = Some(value));
    });

    let s = save.clone();
    let (fajr_shown, isha_shown) = (fajr_row.clone(), isha_row.clone());
    let method_row = combo(
        "Preset methods",
        None,
        &METHODS,
        index_of(&METHODS, method),
        move |m| {
            let custom = m == MethodName::Custom;
            fajr_shown.set_visible(custom);
            isha_shown.set_visible(custom);
            // A custom method is invalid without angles, so write the ones on screen.
            let (fajr, isha) = (fajr.value(), isha.value());
            s(&|c| {
                c.method = Some(m);
                if custom {
                    c.fajr_angle = Some(fajr);
                    c.isha_angle = Some(isha);
                }
            });
        },
    );

    let s = save.clone();
    let asr_row = combo(
        "Asr shadow method",
        None,
        &ASRS,
        index_of(&ASRS, config.asr.unwrap_or(DEFAULT_ASR)),
        move |a| s(&|c| c.asr = Some(a)),
    );
    let s = save.clone();
    let high_row = combo(
        "High latitude adjustment",
        Some("Only matters far from the equator"),
        &HIGH_LATITUDES,
        index_of(
            &HIGH_LATITUDES,
            config.high_latitude.unwrap_or(DEFAULT_HIGH_LATITUDE),
        ),
        move |h| s(&|c| c.high_latitude = Some(h)),
    );
    let (duha_row, duha) = switch_row(
        "Include sunnah prayers",
        Some("Adds Duha, 15 minutes after sunrise"),
        config.include_duha,
    );
    let s = save.clone();
    duha.connect_active_notify(move |switch| {
        let active = switch.is_active();
        s(&|c| c.include_duha = active);
    });

    group.add(&method_row);
    group.add(&fajr_row);
    group.add(&isha_row);
    group.add(&asr_row);
    group.add(&high_row);
    group.add(&duha_row);
    group
}

fn display_group(config: &FileConfig, save: &Save) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Display").build();
    let s = save.clone();
    let row = combo(
        "Display mode",
        Some("Next prayer as a countdown or a time"),
        &DISPLAY_MODES,
        index_of(&DISPLAY_MODES, config.display_mode),
        move |mode| s(&|c| c.display_mode = mode),
    );
    group.add(&row);
    group
}

fn notifications_group(config: &FileConfig, save: &Save) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Notifications")
        .build();
    let (notify_row, notify) = switch_row("Send notifications", None, config.notify);
    let (minutes_row, minutes) = spin_row(
        "Number of minutes to notify before prayer",
        Some("0 turns the reminder off"),
        f64::from(config.notify_before_minutes),
        (0.0, f64::from(MAX_NOTIFY_BEFORE_MINUTES)),
        1.0,
        0,
    );
    minutes_row.set_sensitive(config.notify);

    let s = save.clone();
    let minutes_shown = minutes_row.clone();
    notify.connect_active_notify(move |switch| {
        let active = switch.is_active();
        minutes_shown.set_sensitive(active);
        s(&|c| c.notify = active);
    });
    let s = save.clone();
    minutes.connect_value_changed(move |spin| {
        let value = spin.value_as_int().max(0) as u32;
        s(&|c| c.notify_before_minutes = value);
    });

    group.add(&notify_row);
    group.add(&minutes_row);
    group
}

/// The tray program: next to this one when they were installed together, otherwise on the PATH.
fn find_tray() -> Option<PathBuf> {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("prayer-tray")))
        .filter(|path| path.exists());
    sibling.or_else(|| {
        let paths = std::env::var_os("PATH")?;
        std::env::split_paths(&paths)
            .map(|dir| dir.join("prayer-tray"))
            .find(|path| path.is_file())
    })
}

/// Turns starting the tray at login on or off. This is the same thing as
/// `prayer-tray autostart enable|disable`, and it is not part of the config file.
fn startup_group(overlay: &adw::ToastOverlay) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Startup").build();
    let (row, switch) = switch_row(
        "Start at login",
        Some("Show the next prayer in the tray after you log in"),
        autostart::is_enabled(),
    );

    // Putting the switch back after a failure fires the handler again, so skip that one.
    let reverting = Rc::new(Cell::new(false));
    let overlay = overlay.clone();
    switch.connect_active_notify(move |switch| {
        if reverting.get() {
            return;
        }
        let active = switch.is_active();
        let result = if active {
            find_tray()
                .ok_or_else(|| "Cannot find prayer-tray, is it installed?".to_string())
                .and_then(|exe| autostart::enable(&exe))
        } else {
            autostart::disable().map(|_| ())
        };
        if let Err(message) = result {
            overlay.add_toast(adw::Toast::new(&message));
            reverting.set(true);
            switch.set_active(!active);
            reverting.set(false);
        }
    });
    group.add(&row);
    group
}

fn window_with(app: &adw::Application, child: &impl IsA<gtk::Widget>) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&adw::HeaderBar::new());
    child.set_vexpand(true);
    content.append(child);
    adw::ApplicationWindow::builder()
        .application(app)
        .title("Prayer Glance Settings")
        .default_width(560)
        .default_height(760)
        .content(&content)
        .build()
        .present();
}

fn show_problem(app: &adw::Application, message: &str) {
    let page = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title("Cannot open the settings")
        .description(message)
        .build();
    window_with(app, &page);
}

fn build_ui(app: &adw::Application, path: PathBuf) {
    let config = match read_file_config(&path) {
        Ok(config) => config,
        Err(message) => return show_problem(app, &message),
    };

    let overlay = adw::ToastOverlay::new();
    let state = Rc::new(RefCell::new(config.clone()));
    // Every change is written to the file straight away; the tray reloads it on its own.
    let save: Save = {
        let overlay = overlay.clone();
        Rc::new(move |edit: Edit| {
            let mut config = state.borrow_mut();
            edit(&mut config);
            if let Err(message) = write_file_config(&path, &config) {
                overlay.add_toast(adw::Toast::new(&message));
            }
        })
    };

    let page = adw::PreferencesPage::new();
    let (location, results) = location_group(&config, &save, &overlay);
    page.add(&location);
    page.add(&results);
    page.add(&calculation_group(&config, &save));
    page.add(&display_group(&config, &save));
    page.add(&notifications_group(&config, &save));
    page.add(&startup_group(&overlay));
    page.add(
        &adw::PreferencesGroup::builder()
            .description(
                "Changes are saved as you make them. The tray picks them up automatically.",
            )
            .build(),
    );

    overlay.set_child(Some(&page));
    window_with(app, &overlay);
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        // A second launch is forwarded to the running instance, which lands here again. Show
        // the window it already has instead of opening another.
        if let Some(window) = app.windows().first() {
            window.present();
            return;
        }
        match default_config_path() {
            Some(path) => build_ui(app, path),
            None => show_problem(app, "Cannot find the config directory."),
        }
    });
    app.run()
}
