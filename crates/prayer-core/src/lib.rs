//! Offline prayer time calculation.
//!
//! The maths follows the public algorithm documented at <https://praytimes.org>
//! (Prayer Times Calculator by Hamid Zarrabi-Zadeh, MIT licensed): the sun's
//! position gives solar noon, and every other prayer is the moment the sun
//! reaches a given angle below the horizon, or an object's shadow reaches a
//! given length.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc, Weekday};
use std::fmt;

/// Fajr and Isha calculation method.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Method {
    MuslimWorldLeague,
    Egypt,
    France,
    Isna,
    /// University of Islamic Sciences, Karachi.
    Karachi,
    Turkey,
    /// Umm al-Qura: Isha is 90 minutes after Maghrib.
    Makkah,
    Malaysia,
    Russia,
    Custom {
        fajr: f64,
        isha: f64,
    },
}

impl Method {
    fn angles(self) -> (f64, Option<f64>) {
        match self {
            Method::MuslimWorldLeague | Method::Turkey => (18.0, Some(17.0)),
            Method::Egypt => (19.5, Some(17.5)),
            Method::France => (12.0, Some(12.0)),
            Method::Isna => (15.0, Some(15.0)),
            Method::Karachi | Method::Malaysia => (18.0, Some(18.0)),
            Method::Makkah => (18.5, None),
            Method::Russia => (16.0, Some(15.0)),
            Method::Custom { fajr, isha } => (fajr, Some(isha)),
        }
    }
}

/// Shadow length used to decide when Asr starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asr {
    /// Shadow equals the object's height (Shafi, Maliki, Hanbali).
    Standard,
    /// Shadow equals twice the object's height.
    Hanafi,
}

/// How Fajr and Isha are bounded where the sun never gets low enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighLatitude {
    NightMiddle,
    NightSeventh,
    AngleBased,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    pub latitude: f64,
    pub longitude: f64,
    pub method: Method,
    pub asr: Asr,
    pub high_latitude: HighLatitude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prayer {
    Fajr,
    Sunrise,
    Duha,
    Dhuhr,
    Asr,
    Maghrib,
    Isha,
}

impl Prayer {
    pub fn name(self) -> &'static str {
        match self {
            Prayer::Fajr => "Fajr",
            Prayer::Sunrise => "Sunrise",
            Prayer::Duha => "Duha",
            Prayer::Dhuhr => "Dhuhr",
            Prayer::Asr => "Asr",
            Prayer::Maghrib => "Maghrib",
            Prayer::Isha => "Isha",
        }
    }

    /// The name shown on `weekday`: Dhuhr is called Jumaah on Fridays.
    pub fn name_on(self, weekday: Weekday) -> &'static str {
        match self {
            Prayer::Dhuhr if weekday == Weekday::Fri => "Jumaah",
            other => other.name(),
        }
    }

    /// Text to show when this prayer's time arrives. Sunrise only announces that Fajr has ended.
    pub fn announcement(self, weekday: Weekday) -> String {
        match self {
            Prayer::Sunrise => "Fajr time has ended".to_string(),
            other => format!("Time for {}", other.name_on(weekday)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalcError {
    /// The sun does not rise or set on this date at this latitude.
    NoSunriseOrSunset,
}

impl fmt::Display for CalcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalcError::NoSunriseOrSunset => write!(
                f,
                "the sun does not rise or set on this date at this latitude"
            ),
        }
    }
}

impl std::error::Error for CalcError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrayerTimes {
    pub fajr: DateTime<Utc>,
    pub sunrise: DateTime<Utc>,
    pub duha: DateTime<Utc>,
    pub dhuhr: DateTime<Utc>,
    pub asr: DateTime<Utc>,
    pub maghrib: DateTime<Utc>,
    pub isha: DateTime<Utc>,
}

impl PrayerTimes {
    /// The day's prayers in order. Sunrise marks the end of Fajr. Duha is optional.
    pub fn entries(&self, include_duha: bool) -> Vec<(Prayer, DateTime<Utc>)> {
        let mut list = vec![(Prayer::Fajr, self.fajr), (Prayer::Sunrise, self.sunrise)];
        if include_duha {
            list.push((Prayer::Duha, self.duha));
        }
        list.extend([
            (Prayer::Dhuhr, self.dhuhr),
            (Prayer::Asr, self.asr),
            (Prayer::Maghrib, self.maghrib),
            (Prayer::Isha, self.isha),
        ]);
        list
    }
}

// Sun is this many degrees below the horizon at sunrise and sunset (refraction + radius).
const SUN_HORIZON_ANGLE: f64 = 0.833;
// Maghrib is a minute after sunset, Duha 15 minutes after sunrise (hours).
const MAGHRIB_AFTER_SUNSET: f64 = 0.017;
const DUHA_AFTER_SUNRISE: f64 = 0.25;

fn dtr(d: f64) -> f64 {
    d.to_radians()
}
fn sin(d: f64) -> f64 {
    dtr(d).sin()
}
fn cos(d: f64) -> f64 {
    dtr(d).cos()
}
fn tan(d: f64) -> f64 {
    dtr(d).tan()
}
fn arcsin(x: f64) -> f64 {
    x.asin().to_degrees()
}
fn arccos(x: f64) -> f64 {
    x.acos().to_degrees()
}
fn arccot(x: f64) -> f64 {
    (1.0 / x).atan().to_degrees()
}
fn arctan2(y: f64, x: f64) -> f64 {
    y.atan2(x).to_degrees()
}
fn modulo(a: f64, b: f64) -> f64 {
    ((a % b) + b) % b
}

#[derive(Clone, Copy)]
struct Sun {
    declination: f64,
    equation_of_time: f64,
}

struct Calc {
    /// Days from J2000 at 0h for the date, shifted by longitude.
    day_offset: f64,
    latitude: f64,
}

impl Calc {
    fn new(date: NaiveDate, longitude: f64, latitude: f64) -> Self {
        // Julian day number at 0h UT for the date.
        let (mut y, mut m) = (
            i64::from(chrono::Datelike::year(&date)),
            i64::from(chrono::Datelike::month(&date)),
        );
        let d = f64::from(chrono::Datelike::day(&date));
        if m <= 2 {
            y -= 1;
            m += 12;
        }
        let a = (y as f64 / 100.0).floor();
        let b = 2.0 - a + (a / 4.0).floor();
        let jd =
            (365.25 * (y as f64 + 4716.0)).floor() + (30.6001 * (m as f64 + 1.0)).floor() + d + b
                - 1524.5;
        Calc {
            day_offset: jd - longitude / 360.0 - 2_451_545.0,
            latitude,
        }
    }

    fn sun(&self, hour: f64) -> Sun {
        let d = self.day_offset + hour / 24.0;
        let g = modulo(357.529 + 0.985_600_28 * d, 360.0);
        let q = modulo(280.459 + 0.985_647_36 * d, 360.0);
        let l = modulo(q + 1.915 * sin(g) + 0.02 * sin(2.0 * g), 360.0);
        let e = 23.439 - 0.000_000_36 * d;
        let right_ascension = modulo(arctan2(cos(e) * sin(l), cos(l)) / 15.0, 24.0);
        Sun {
            declination: arcsin(sin(e) * sin(l)),
            equation_of_time: q / 15.0 - right_ascension,
        }
    }

    fn mid_day(sun: Sun) -> f64 {
        modulo(12.0 - sun.equation_of_time, 24.0)
    }

    /// Hours from solar noon until the sun is `angle` degrees below the horizon (positive angle).
    fn hour_angle(&self, sun: Sun, angle: f64) -> f64 {
        let numerator = -sin(angle) - sin(sun.declination) * sin(self.latitude);
        let denominator = cos(sun.declination) * cos(self.latitude);
        arccos(numerator / denominator) / 15.0
    }

    /// Time the sun reaches `angle` below the horizon; `before_noon` selects sunrise side.
    fn angle_time(&self, noon: Sun, angle: f64, before_noon: bool) -> f64 {
        let direction = if before_noon { -1.0 } else { 1.0 };
        let approx = Self::mid_day(noon) + direction * self.hour_angle(noon, angle);
        let refined = self.sun(approx);
        Self::mid_day(refined) + direction * self.hour_angle(refined, angle)
    }

    fn asr_time(&self, noon: Sun, shadow_factor: f64) -> f64 {
        let angle =
            |sun: Sun| -arccot(shadow_factor + tan((self.latitude - sun.declination).abs()));
        let approx = Self::mid_day(noon) + self.hour_angle(noon, angle(noon));
        let refined = self.sun(approx);
        Self::mid_day(refined) + self.hour_angle(refined, angle(refined))
    }
}

fn adjust_high_latitude(
    mode: HighLatitude,
    time: f64,
    angle: Option<f64>,
    base: f64,
    night_len: f64,
    direction: f64,
) -> f64 {
    let factor = match mode {
        HighLatitude::NightMiddle => 0.5,
        HighLatitude::NightSeventh => 1.0 / 7.0,
        HighLatitude::AngleBased => angle.unwrap_or(0.0) / 60.0,
    };
    let max_len = night_len * factor;
    if time.is_nan() || (time - base) * direction > max_len {
        base + max_len * direction
    } else {
        time
    }
}

fn to_utc(date: NaiveDate, hours: f64, longitude: f64) -> Result<DateTime<Utc>, CalcError> {
    if !hours.is_finite() {
        return Err(CalcError::NoSunriseOrSunset);
    }
    let minutes = ((hours - longitude / 15.0) * 60.0 + 0.5).floor() as i64;
    let midnight = Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("midnight is valid"));
    Ok(midnight + Duration::minutes(minutes))
}

/// Calculates the day's prayer times for the given calendar date at the location.
pub fn calculate(date: NaiveDate, params: &Params) -> Result<PrayerTimes, CalcError> {
    let calc = Calc::new(date, params.longitude, params.latitude);
    let noon = calc.sun(12.0);
    let (fajr_angle, isha_angle) = params.method.angles();

    let sunrise = calc.angle_time(noon, SUN_HORIZON_ANGLE, true);
    let sunset = calc.angle_time(noon, SUN_HORIZON_ANGLE, false);
    if !sunrise.is_finite() || !sunset.is_finite() {
        return Err(CalcError::NoSunriseOrSunset);
    }
    let night_len = sunrise + 24.0 - sunset;

    let maghrib = sunset + MAGHRIB_AFTER_SUNSET;
    let fajr = adjust_high_latitude(
        params.high_latitude,
        calc.angle_time(noon, fajr_angle, true),
        Some(fajr_angle),
        sunrise,
        night_len,
        -1.0,
    );
    let isha_raw = match isha_angle {
        Some(angle) => calc.angle_time(noon, angle, false),
        None => maghrib + 1.5,
    };
    let isha = adjust_high_latitude(
        params.high_latitude,
        isha_raw,
        isha_angle,
        sunset,
        night_len,
        1.0,
    );
    let shadow_factor = if params.asr == Asr::Hanafi { 2.0 } else { 1.0 };

    let at = |hours: f64| to_utc(date, hours, params.longitude);
    Ok(PrayerTimes {
        fajr: at(fajr)?,
        sunrise: at(sunrise)?,
        duha: at(sunrise + DUHA_AFTER_SUNRISE)?,
        dhuhr: at(modulo(12.0 - noon.equation_of_time, 24.0))?,
        asr: at(calc.asr_time(noon, shadow_factor))?,
        maghrib: at(maghrib)?,
        isha: at(isha)?,
    })
}

/// The next prayer after `now`, looking into tomorrow once Isha has passed.
///
/// `now` carries the local time zone, which decides the calendar date used for the calculation.
pub fn next_prayer<Tz: TimeZone>(
    now: DateTime<Tz>,
    params: &Params,
    include_duha: bool,
) -> Result<(Prayer, DateTime<Utc>), CalcError> {
    let instant = now.with_timezone(&Utc);
    let today = now.date_naive();

    for date in [today, today.succ_opt().unwrap_or(today)] {
        let times = calculate(date, params)?;
        if let Some(found) = times
            .entries(include_duha)
            .into_iter()
            .find(|(_, time)| *time > instant)
        {
            return Ok(found);
        }
    }
    // Unreachable in practice: tomorrow's Fajr is always after today's moment.
    let tomorrow = calculate(today.succ_opt().unwrap_or(today), params)?;
    Ok((Prayer::Fajr, tomorrow.fajr))
}

/// Whole minutes left, rounding partial minutes up, so 19m01s is 20.
pub fn minutes_left(seconds_left: i64) -> i64 {
    (seconds_left.max(0) + 59) / 60
}

/// Countdown text such as "Isha in 00:20".
pub fn countdown_label(prayer: Prayer, weekday: Weekday, seconds_left: i64) -> String {
    let minutes = minutes_left(seconds_left);
    format!(
        "{} in {:02}:{:02}",
        prayer.name_on(weekday),
        minutes / 60,
        minutes % 60
    )
}

/// Reminder text such as "Isha in 20 minutes", sent ahead of the prayer.
pub fn reminder_text(prayer: Prayer, weekday: Weekday, minutes: i64) -> String {
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    format!("{} in {minutes} {unit}", prayer.name_on(weekday))
}

/// The prayer whose time arrived within the last minute, if any.
///
/// Used to announce "Time for Asr" for the minute after it starts, before the countdown moves on.
pub fn just_started<Tz: TimeZone>(
    now: DateTime<Tz>,
    params: &Params,
    include_duha: bool,
) -> Result<Option<Prayer>, CalcError> {
    let instant = now.with_timezone(&Utc);
    let times = calculate(now.date_naive(), params)?;
    Ok(times
        .entries(include_duha)
        .into_iter()
        .find(|(_, time)| *time <= instant && instant < *time + Duration::seconds(60))
        .map(|(prayer, _)| prayer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn pkt() -> FixedOffset {
        FixedOffset::east_opt(5 * 3600).unwrap()
    }

    fn local(t: DateTime<Utc>) -> String {
        t.with_timezone(&pkt()).format("%H:%M").to_string()
    }

    fn params(latitude: f64, longitude: f64) -> Params {
        Params {
            latitude,
            longitude,
            method: Method::Karachi,
            asr: Asr::Hanafi,
            high_latitude: HighLatitude::NightMiddle,
        }
    }

    // Reference values come from running the GNOME extension's calculation on the same inputs.
    #[test]
    fn lahore_matches_reference() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let t = calculate(date, &params(31.5204, 74.3587)).unwrap();
        assert_eq!(local(t.fajr), "05:19");
        assert_eq!(local(t.sunrise), "06:45");
        assert_eq!(local(t.duha), "07:00");
        assert_eq!(local(t.dhuhr), "11:52");
        assert_eq!(local(t.asr), "15:22");
        assert_eq!(local(t.maghrib), "17:00");
        assert_eq!(local(t.isha), "18:25");
    }

    #[test]
    fn karachi_matches_reference() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let t = calculate(date, &params(24.8607, 67.0011)).unwrap();
        assert_eq!(local(t.fajr), "05:40");
        assert_eq!(local(t.duha), "07:15");
        assert_eq!(local(t.dhuhr), "12:21");
        assert_eq!(local(t.asr), "16:06");
        assert_eq!(local(t.maghrib), "17:43");
        assert_eq!(local(t.isha), "19:03");
    }

    #[test]
    fn just_started_announces_for_one_minute() {
        let p = params(31.5204, 74.3587);
        let at = |h, m, s| pkt().with_ymd_and_hms(2026, 12, 2, h, m, s).unwrap();
        // Asr is 15:22 for these inputs.
        assert_eq!(just_started(at(15, 21, 59), &p, false).unwrap(), None);
        assert_eq!(
            just_started(at(15, 22, 0), &p, false).unwrap(),
            Some(Prayer::Asr)
        );
        assert_eq!(
            just_started(at(15, 22, 59), &p, false).unwrap(),
            Some(Prayer::Asr)
        );
        assert_eq!(just_started(at(15, 23, 0), &p, false).unwrap(), None);
    }

    #[test]
    fn just_started_covers_sunrise_and_hides_duha_when_off() {
        let p = params(31.5204, 74.3587);
        let sunrise = pkt().with_ymd_and_hms(2026, 12, 2, 6, 45, 10).unwrap();
        assert_eq!(
            just_started(sunrise, &p, false).unwrap(),
            Some(Prayer::Sunrise)
        );
        let duha = pkt().with_ymd_and_hms(2026, 12, 2, 7, 0, 10).unwrap();
        assert_eq!(just_started(duha, &p, false).unwrap(), None);
        assert_eq!(just_started(duha, &p, true).unwrap(), Some(Prayer::Duha));
    }

    #[test]
    fn countdown_rounds_partial_minutes_up() {
        let label = |s| countdown_label(Prayer::Isha, Weekday::Mon, s);
        assert_eq!(label(20 * 60), "Isha in 00:20");
        assert_eq!(label(19 * 60 + 1), "Isha in 00:20");
        assert_eq!(label(19 * 60), "Isha in 00:19");
        assert_eq!(label(59), "Isha in 00:01");
        assert_eq!(label(1), "Isha in 00:01");
    }

    #[test]
    fn countdown_crosses_the_hour_and_never_goes_negative() {
        let label = |s| countdown_label(Prayer::Fajr, Weekday::Mon, s);
        assert_eq!(label(60 * 60), "Fajr in 01:00");
        assert_eq!(label(65 * 60), "Fajr in 01:05");
        assert_eq!(label(60 * 60 + 1), "Fajr in 01:01");
        assert_eq!(label(0), "Fajr in 00:00");
        assert_eq!(label(-30), "Fajr in 00:00");
    }

    #[test]
    fn reminder_text_pluralises() {
        assert_eq!(
            reminder_text(Prayer::Isha, Weekday::Mon, 20),
            "Isha in 20 minutes"
        );
        assert_eq!(
            reminder_text(Prayer::Asr, Weekday::Mon, 1),
            "Asr in 1 minute"
        );
        assert_eq!(
            reminder_text(Prayer::Sunrise, Weekday::Mon, 15),
            "Sunrise in 15 minutes"
        );
    }

    #[test]
    fn dhuhr_is_jumaah_only_on_friday() {
        assert_eq!(Prayer::Dhuhr.name_on(Weekday::Fri), "Jumaah");
        assert_eq!(Prayer::Dhuhr.name_on(Weekday::Thu), "Dhuhr");
        assert_eq!(Prayer::Asr.name_on(Weekday::Fri), "Asr");
        assert_eq!(Prayer::Dhuhr.announcement(Weekday::Fri), "Time for Jumaah");
        assert_eq!(
            countdown_label(Prayer::Dhuhr, Weekday::Fri, 600),
            "Jumaah in 00:10"
        );
        assert_eq!(
            reminder_text(Prayer::Dhuhr, Weekday::Fri, 15),
            "Jumaah in 15 minutes"
        );
    }

    #[test]
    fn announcement_text() {
        assert_eq!(Prayer::Asr.announcement(Weekday::Mon), "Time for Asr");
        assert_eq!(
            Prayer::Sunrise.announcement(Weekday::Mon),
            "Fajr time has ended"
        );
    }

    #[test]
    fn next_prayer_picks_following_entry() {
        let p = params(31.5204, 74.3587);
        let now = pkt().with_ymd_and_hms(2026, 12, 2, 13, 0, 0).unwrap();
        let (prayer, time) = next_prayer(now, &p, false).unwrap();
        assert_eq!(prayer, Prayer::Asr);
        assert_eq!(local(time), "15:22");
    }

    #[test]
    fn next_prayer_after_fajr_is_sunrise() {
        let p = params(31.5204, 74.3587);
        let now = pkt().with_ymd_and_hms(2026, 12, 2, 5, 30, 0).unwrap();
        let (prayer, _) = next_prayer(now, &p, true).unwrap();
        assert_eq!(prayer, Prayer::Sunrise);
    }

    #[test]
    fn next_prayer_after_isha_is_tomorrows_fajr() {
        let p = params(31.5204, 74.3587);
        let now = pkt().with_ymd_and_hms(2026, 12, 2, 22, 0, 0).unwrap();
        let (prayer, time) = next_prayer(now, &p, false).unwrap();
        assert_eq!(prayer, Prayer::Fajr);
        assert_eq!(
            time.with_timezone(&pkt()).date_naive(),
            NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()
        );
    }

    #[test]
    fn polar_day_is_an_error() {
        let date = NaiveDate::from_ymd_opt(2026, 6, 21).unwrap();
        assert_eq!(
            calculate(date, &params(80.0, 10.0)),
            Err(CalcError::NoSunriseOrSunset)
        );
    }
}
