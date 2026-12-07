//! What the tray should show and send, with no drawing, no notifications and no timers.
//!
//! The program that owns the event loop calls [`Engine::tick`] about once a second with the current
//! time and whatever [`ConfigWatcher::poll`] returned, then draws the new [`View`] and sends the
//! notifications. That keeps this logic the same on every platform and testable on its own.

mod watcher;

pub use watcher::{ConfigEvent, ConfigWatcher};

use chrono::{DateTime, Datelike, TimeZone, Utc};
use prayer_config::{DisplayMode, Settings};
use prayer_core::{
    calculate, countdown_label, just_started, minutes_left, next_prayer, reminder_text, Prayer,
};
use std::fmt::Display;

/// Shown until a location has been saved.
pub const LOCATION_PROMPT: &str = "Set your location";

/// One line of today's schedule.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub prayer: Prayer,
    /// The name to show, for example "Jumaah" for Dhuhr on a Friday.
    pub name: &'static str,
    /// Local time as "HH:MM".
    pub time: String,
    pub is_next: bool,
}

/// What to draw: the tray label and today's rows.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub label: String,
    pub rows: Vec<Row>,
}

/// The state of the schedule at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub view: View,
    pub next: (Prayer, DateTime<Utc>),
    /// Set during the minute the reminder is due, with the text to send.
    pub reminder: Option<String>,
}

/// Works out what to show at `now`. Times are shown in `now`'s time zone.
pub fn snapshot<Tz: TimeZone>(settings: &Settings, now: DateTime<Tz>) -> Result<Snapshot, String>
where
    Tz::Offset: Display,
{
    let tz = now.timezone();
    let next = next_prayer(now.clone(), &settings.params, settings.include_duha)
        .map_err(|e| e.to_string())?;
    let today = calculate(now.date_naive(), &settings.params).map_err(|e| e.to_string())?;

    // For the minute after a prayer starts, say so before the countdown moves on.
    let started = just_started(now.clone(), &settings.params, settings.include_duha)
        .map_err(|e| e.to_string())?;
    let seconds = (next.1 - now.with_timezone(&Utc)).num_seconds();
    // Dhuhr is Jumaah on Fridays, judged by the local day of the prayer in question.
    let next_weekday = next.1.with_timezone(&tz).weekday();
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
                next.1.with_timezone(&tz).format("%H:%M")
            ),
        },
    };

    let rows = today
        .entries(settings.include_duha)
        .into_iter()
        .map(|(prayer, time)| Row {
            prayer,
            name: prayer.name_on(now.weekday()),
            time: time.with_timezone(&tz).format("%H:%M").to_string(),
            is_next: prayer == next.0,
        })
        .collect();
    Ok(Snapshot {
        view: View { label, rows },
        next,
        reminder,
    })
}

/// What a call to [`Engine::tick`] asks the caller to do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    /// A new label and rows to draw, when anything changed.
    pub view: Option<View>,
    /// Texts to send as notifications, in order.
    pub notifications: Vec<String>,
    /// Problems worth printing, such as a config file that could not be read.
    pub messages: Vec<String>,
}

pub struct Engine {
    settings: Option<Settings>,
    /// The prayer shown as next at the last refresh, and when it starts.
    pending: Option<(Prayer, DateTime<Utc>)>,
    /// The prayer time a reminder was last sent for, so it goes out once even after a suspend.
    reminded: Option<DateTime<Utc>>,
    last_minute: i64,
}

impl Engine {
    /// Starts with `settings`, or with none when no location is saved yet. In that case the view
    /// is a prompt, and the engine starts working when [`ConfigEvent::Loaded`] arrives.
    pub fn start<Tz: TimeZone>(
        settings: Option<Settings>,
        now: DateTime<Tz>,
    ) -> Result<(Self, View), String>
    where
        Tz::Offset: Display,
    {
        let last_minute = now.timestamp() / 60;
        match settings {
            None => Ok((
                Self {
                    settings: None,
                    pending: None,
                    reminded: None,
                    last_minute,
                },
                View {
                    label: LOCATION_PROMPT.to_string(),
                    rows: Vec::new(),
                },
            )),
            Some(settings) => {
                let first = snapshot(&settings, now)?;
                Ok((
                    Self {
                        settings: Some(settings),
                        pending: Some(first.next),
                        reminded: None,
                        last_minute,
                    },
                    first.view,
                ))
            }
        }
    }

    pub fn has_settings(&self) -> bool {
        self.settings.is_some()
    }

    /// Call about once a second. Work happens when the minute changes or the config changed;
    /// otherwise the returned update is empty.
    pub fn tick<Tz: TimeZone>(&mut self, now: DateTime<Tz>, config: ConfigEvent) -> Update
    where
        Tz::Offset: Display,
    {
        let mut update = Update::default();
        let minute = now.timestamp() / 60;
        let new_minute = minute != self.last_minute;
        let config_changed = !matches!(config, ConfigEvent::Unchanged);
        if !config_changed && !new_minute {
            return update;
        }

        let Self {
            settings,
            pending,
            reminded,
            last_minute,
        } = self;

        match config {
            ConfigEvent::Unchanged => {}
            ConfigEvent::Loaded(loaded) => *settings = Some(loaded),
            ConfigEvent::Failed {
                message,
                location_set,
            } => {
                if settings.is_some() {
                    update
                        .messages
                        .push(format!("keeping the old settings: {message}"));
                } else if location_set {
                    // Still waiting for a first location. Saving the latitude before the longitude
                    // is expected, so only a location that is set but unusable is reported.
                    update.messages.push(message);
                }
            }
        }
        if new_minute {
            *last_minute = minute;
        }
        let Some(settings) = settings.as_ref() else {
            return update;
        };

        if new_minute && settings.notify {
            if let Some((prayer, at)) = *pending {
                if now.with_timezone(&Utc) >= at {
                    let weekday = at.with_timezone(&now.timezone()).weekday();
                    update.notifications.push(prayer.announcement(weekday));
                }
            }
        }
        match snapshot(settings, now) {
            Ok(snap) => {
                if let Some(text) = &snap.reminder {
                    if settings.notify && *reminded != Some(snap.next.1) {
                        update.notifications.push(text.clone());
                    }
                    *reminded = Some(snap.next.1);
                }
                *pending = Some(snap.next);
                update.view = Some(snap.view);
            }
            Err(message) => update.messages.push(message),
        }
        update
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, FixedOffset, NaiveDate};
    use prayer_core::{Asr, HighLatitude, Method, Params};

    fn pkt() -> FixedOffset {
        FixedOffset::east_opt(5 * 3600).unwrap()
    }

    fn at(t: DateTime<Utc>) -> DateTime<FixedOffset> {
        t.with_timezone(&pkt())
    }

    fn params() -> Params {
        Params {
            latitude: 31.5204,
            longitude: 74.3587,
            method: Method::Karachi,
            asr: Asr::Hanafi,
            high_latitude: HighLatitude::NightMiddle,
        }
    }

    fn settings() -> Settings {
        Settings {
            params: params(),
            include_duha: false,
            notify: true,
            notify_before_minutes: 0,
            display_mode: DisplayMode::Countdown,
        }
    }

    /// Dhuhr on a date. 2 December 2026 is a Wednesday and 4 December is a Friday.
    fn dhuhr(day: u32) -> DateTime<Utc> {
        let date = NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
        calculate(date, &params()).unwrap().dhuhr
    }

    /// The first whole minute at or after `t`.
    fn minute_start(t: DateTime<Utc>) -> DateTime<Utc> {
        t + Duration::seconds((60 - t.timestamp().rem_euclid(60)) % 60)
    }

    #[test]
    fn counts_down_to_the_next_prayer() {
        let d = dhuhr(2);
        let snap = snapshot(&settings(), at(d - Duration::minutes(10))).unwrap();
        assert_eq!(snap.view.label, "Dhuhr in 00:10");
        assert_eq!(snap.view.rows.len(), 6);
        let next: Vec<_> = snap.view.rows.iter().filter(|r| r.is_next).collect();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].prayer, Prayer::Dhuhr);
    }

    #[test]
    fn time_mode_shows_the_prayer_time() {
        let d = dhuhr(2);
        let mut s = settings();
        s.display_mode = DisplayMode::Time;
        let snap = snapshot(&s, at(d - Duration::minutes(10))).unwrap();
        assert_eq!(snap.view.label, format!("Dhuhr: {}", at(d).format("%H:%M")));
    }

    #[test]
    fn announces_the_minute_after_a_prayer_starts() {
        let d = dhuhr(2);
        let snap = snapshot(&settings(), at(d + Duration::seconds(10))).unwrap();
        assert_eq!(snap.view.label, "Time for Dhuhr");
    }

    #[test]
    fn friday_dhuhr_is_called_jumaah() {
        let d = dhuhr(4);
        let snap = snapshot(&settings(), at(d - Duration::minutes(10))).unwrap();
        assert_eq!(snap.view.label, "Jumaah in 00:10");
        let row = snap
            .view
            .rows
            .iter()
            .find(|r| r.prayer == Prayer::Dhuhr)
            .unwrap();
        assert_eq!(row.name, "Jumaah");
    }

    #[test]
    fn the_reminder_is_due_only_in_the_chosen_minute() {
        let d = dhuhr(2);
        let mut s = settings();
        s.notify_before_minutes = 15;

        let due = snapshot(&s, at(d - Duration::minutes(15))).unwrap();
        assert_eq!(due.reminder.as_deref(), Some("Dhuhr in 15 minutes"));
        assert_eq!(due.view.label, "Dhuhr in 15 minutes");

        assert_eq!(
            snapshot(&s, at(d - Duration::minutes(14)))
                .unwrap()
                .reminder,
            None
        );
        assert_eq!(
            snapshot(&s, at(d - Duration::minutes(16)))
                .unwrap()
                .reminder,
            None
        );
    }

    #[test]
    fn sends_the_prayer_time_notification_once() {
        let d = dhuhr(2);
        let (mut engine, view) =
            Engine::start(Some(settings()), at(d - Duration::minutes(2))).unwrap();
        assert!(view.label.starts_with("Dhuhr in"));

        let now = minute_start(d);
        let first = engine.tick(at(now), ConfigEvent::Unchanged);
        assert_eq!(first.notifications, vec!["Time for Dhuhr"]);
        assert_eq!(first.view.unwrap().label, "Time for Dhuhr");

        // The same minute again: nothing to do.
        let same_minute = engine.tick(at(now + Duration::seconds(5)), ConfigEvent::Unchanged);
        assert_eq!(same_minute, Update::default());

        // The next minute: Dhuhr has been announced and Asr is not due.
        let later = engine.tick(at(now + Duration::seconds(65)), ConfigEvent::Unchanged);
        assert!(later.notifications.is_empty());
        assert!(later.view.is_some());
    }

    #[test]
    fn the_reminder_goes_out_once() {
        let d = dhuhr(2);
        let mut s = settings();
        s.notify_before_minutes = 15;
        let (mut engine, _) =
            Engine::start(Some(s.clone()), at(d - Duration::minutes(20))).unwrap();

        let due = at(d - Duration::minutes(15));
        let first = engine.tick(due, ConfigEvent::Unchanged);
        assert_eq!(first.notifications, vec!["Dhuhr in 15 minutes"]);

        // Saving the config in the same minute refreshes the view but does not repeat it.
        let again = engine.tick(due, ConfigEvent::Loaded(s));
        assert!(again.notifications.is_empty());
        assert!(again.view.is_some());
    }

    #[test]
    fn stays_quiet_when_notifications_are_off() {
        let d = dhuhr(2);
        let mut s = settings();
        s.notify = false;
        s.notify_before_minutes = 15;
        let (mut engine, _) = Engine::start(Some(s), at(d - Duration::minutes(20))).unwrap();

        let reminder = engine.tick(at(d - Duration::minutes(15)), ConfigEvent::Unchanged);
        assert!(reminder.notifications.is_empty());

        let at_prayer = engine.tick(at(minute_start(d)), ConfigEvent::Unchanged);
        assert!(at_prayer.notifications.is_empty());
        assert!(at_prayer.view.is_some());
    }

    #[test]
    fn waits_for_a_location_then_starts_working() {
        let d = dhuhr(2);
        let (mut engine, view) = Engine::start(None, at(d - Duration::minutes(10))).unwrap();
        assert_eq!(
            view,
            View {
                label: LOCATION_PROMPT.to_string(),
                rows: Vec::new()
            }
        );
        assert!(!engine.has_settings());

        let now = at(d - Duration::minutes(9));
        assert_eq!(engine.tick(now, ConfigEvent::Unchanged), Update::default());

        let update = engine.tick(now, ConfigEvent::Loaded(settings()));
        assert_eq!(update.view.unwrap().label, "Dhuhr in 00:09");
        assert!(engine.has_settings());
    }

    #[test]
    fn a_bad_reload_keeps_the_old_settings_and_says_so() {
        let now = at(dhuhr(2) - Duration::minutes(10));
        let (mut engine, _) = Engine::start(Some(settings()), now).unwrap();
        let update = engine.tick(
            now,
            ConfigEvent::Failed {
                message: "oops".into(),
                location_set: true,
            },
        );
        assert_eq!(update.messages, vec!["keeping the old settings: oops"]);
        assert!(update.view.is_some());
        assert!(engine.has_settings());
    }

    #[test]
    fn a_half_saved_first_location_is_not_reported() {
        let now = at(dhuhr(2) - Duration::minutes(10));
        let (mut engine, _) = Engine::start(None, now).unwrap();

        let half = engine.tick(
            now,
            ConfigEvent::Failed {
                message: "location not set".into(),
                location_set: false,
            },
        );
        assert!(half.messages.is_empty());

        let unusable = engine.tick(
            now,
            ConfigEvent::Failed {
                message: "latitude must be within -90..90".into(),
                location_set: true,
            },
        );
        assert_eq!(unusable.messages, vec!["latitude must be within -90..90"]);
    }
}
