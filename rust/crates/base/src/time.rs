//! `Date` of JavaScript, as far as ksproxy uses it: ISO text, and the local time of a log line.

use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// The parts of a moment, the month from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// Now, in milliseconds since 1970.
pub fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// The moment in UTC.
pub fn utc(ms: i64) -> Broken {
    let days = ms.div_euclid(DAY_MS);
    let of_day = ms.rem_euclid(DAY_MS) / 1000;
    let (year, month, day) = civil_from_days(days);
    let part = |n: i64| u32::try_from(n).unwrap_or_default();
    Broken {
        year,
        month,
        day,
        hour: part(of_day / 3600),
        minute: part(of_day / 60 % 60),
        second: part(of_day % 60),
    }
}

/// The moment in the time zone of this process (`TZ`).
pub fn local(ms: i64) -> Broken {
    // The type is that of `localtime_r`: the name `libc::time_t` is deprecated for musl.
    let seconds = ms.div_euclid(1000) as _;
    // SAFETY: tm is a plain C struct that localtime_r fills; all zeros is a value of it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers name a whole value that lives until the call returns.
    if unsafe { libc::localtime_r(&raw const seconds, &raw mut tm) }.is_null() {
        return utc(ms);
    }
    let part = |n: libc::c_int| u32::try_from(n).unwrap_or_default();
    let year = i64::from(tm.tm_year) + 1900;
    Broken {
        year,
        month: part(tm.tm_mon) + 1,
        day: part(tm.tm_mday),
        hour: part(tm.tm_hour),
        minute: part(tm.tm_min),
        second: part(tm.tm_sec),
    }
}

/// `new Date(ms).toISOString()`.
pub fn iso_string(ms: i64) -> String {
    let at = utc(ms);
    let year = if (0..=9999).contains(&at.year) {
        format!("{:04}", at.year)
    } else {
        format!("{}{:06}", if at.year < 0 { '-' } else { '+' }, at.year.abs())
    };
    let rest = (at.month, at.day, at.hour, at.minute, at.second, ms.rem_euclid(1000));
    format!(
        "{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest.0, rest.1, rest.2, rest.3, rest.4, rest.5
    )
}

/// `new Date(value).getTime()` for what a log holds: a number, a bool, null, or a text in the ISO 8601 form. None is
/// an invalid date.
pub fn date_ms(value: &serde_json::Value) -> Option<i64> {
    match value {
        Value::Null => Some(0),
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number.as_f64().and_then(clipped),
        Value::String(text) => parse_iso(text),
        _ => None,
    }
}

/// The days from 1 January 1970 to a day of the Gregorian calendar.
pub fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    // Howard Hinnant, days_from_civil.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

const DAY_MS: i64 = 86_400_000;

// Howard Hinnant, civil_from_days.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

// A time value of JavaScript: up to 8.64e15 ms either way, the fraction cut off.
fn clipped(ms: f64) -> Option<i64> {
    (ms.abs() <= 8.64e15).then_some(ms.trunc() as i64)
}

// The ISO 8601 forms of `Date.parse`: a date (UTC), or a date and a time (local without a zone).
fn parse_iso(text: &str) -> Option<i64> {
    let mut rest = text;
    // Exactly `count` digits.
    let digits = |rest: &mut &str, count: usize| {
        let (number, after) = rest.split_at_checked(count)?;
        let number = number
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| number.parse::<i64>().ok())??;
        *rest = after;
        Some(number)
    };
    let take = |rest: &mut &str, signs: &[char]| {
        let found = rest.chars().next().filter(|c| signs.contains(c));
        if let Some(c) = found {
            *rest = &rest[c.len_utf8()..];
        }
        found
    };
    let year = match take(&mut rest, &['+', '-']) {
        Some(sign) => {
            let year = digits(&mut rest, 6)?;
            if sign == '-' && year == 0 {
                return None;
            }
            if sign == '-' { -year } else { year }
        }
        None => digits(&mut rest, 4)?,
    };
    let (mut month, mut day) = (1, 1);
    if take(&mut rest, &['-']).is_some() {
        month = digits(&mut rest, 2)?;
        if take(&mut rest, &['-']).is_some() {
            day = digits(&mut rest, 2)?;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date = days_since_1970(year, month, day) * DAY_MS;
    if take(&mut rest, &['T', 't']).is_none() {
        return rest.is_empty().then_some(date).and_then(|ms| clipped(ms as f64));
    }
    let hour = digits(&mut rest, 2)?;
    take(&mut rest, &[':'])?;
    let minute = digits(&mut rest, 2)?;
    let (mut second, mut milli) = (0, 0);
    if take(&mut rest, &[':']).is_some() {
        second = digits(&mut rest, 2)?;
        if take(&mut rest, &['.']).is_some() {
            let length = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let (fraction, after) = rest.split_at(length);
            if fraction.is_empty() {
                return None;
            }
            milli = format!("{fraction:0<3}").get(..3)?.parse().ok()?;
            rest = after;
        }
    }
    let end_of_day = hour == 24 && minute == 0 && second == 0 && milli == 0;
    if !(hour < 24 || end_of_day) || minute > 59 || second > 59 {
        return None;
    }
    let of_day = ((hour * 60 + minute) * 60 + second) * 1000 + milli;
    let ms = date + of_day;
    let ms = if take(&mut rest, &['Z', 'z']).is_some() {
        ms
    } else if let Some(sign) = take(&mut rest, &['+', '-']) {
        let hours = digits(&mut rest, 2)?;
        take(&mut rest, &[':']);
        let minutes = digits(&mut rest, 2)?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        let offset = (hours * 60 + minutes) * 60_000;
        if sign == '+' { ms - offset } else { ms + offset }
    } else {
        // Without a zone it is the local time.
        from_local(ms)
    };
    rest.is_empty().then_some(ms).and_then(|ms| clipped(ms as f64))
}

/// The moment of a time on the local clock, given as if it were of UTC, as JavaScript reads it: a time that the clock
/// shows twice is the earlier moment, and one that it skips has the offset from before the change.
pub fn from_local(local_ms: i64) -> i64 {
    // The offsets on both sides of a change that may be near.
    let before = offset_ms(local_ms.saturating_sub(DAY_MS));
    let after = offset_ms(local_ms.saturating_add(DAY_MS));
    let fits = |offset: i64| offset_ms(local_ms - offset) == offset;
    local_ms - if !fits(before) && fits(after) { after } else { before }
}

// How far the local time is ahead of UTC at a moment.
fn offset_ms(ms: i64) -> i64 {
    let at = local(ms);
    let days = days_since_1970(at.year, i64::from(at.month), i64::from(at.day));
    let as_utc = days * DAY_MS + i64::from(at.hour * 3600 + at.minute * 60 + at.second) * 1000;
    as_utc - ms.div_euclid(1000) * 1000
}

// The tests start their own helper programs, with the environment that they need.
#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;
    use crate::js;
    use serde_json::{Value, json};

    #[test]
    fn iso_text_and_dates_are_those_of_node() {
        let table = js::parse(include_str!("../tests/data/js-dates.json")).unwrap();
        for row in table.as_array().unwrap() {
            let got = date_ms(&row[0]);
            // The table was made in UTC, and a date with a time and no zone is local time.
            let local_time = row[0].as_str().is_some_and(|text| {
                text.split_once('T')
                    .is_some_and(|(_, t)| !t.contains(['Z', 'z', '+', '-']))
            });
            let want = match row[1].as_i64() {
                Some(ms) if local_time => Value::from(from_local(ms)),
                _ => row[1].clone(),
            };
            assert_eq!(got.map_or(Value::Null, Into::into), want, "{}", row[0]);
            if let Some(ms) = row[1].as_i64() {
                assert_eq!(iso_string(ms), row[2].as_str().unwrap(), "{}", row[0]);
                let at = utc(ms);
                let parts = json!([at.year, at.month, at.day, at.hour, at.minute, at.second]);
                assert_eq!(parts, row[3], "{}", row[0]);
            }
        }
        assert!(now_ms() > 1_700_000_000_000);
    }

    /// Run by the test below in a time zone of its own.
    #[test]
    fn helper_in_a_time_zone() {
        if std::env::var("KSP_TIME_HELPER").is_ok() {
            let at = local(date_ms(&json!("2026-01-02T23:04:05.000Z")).unwrap());
            println!("local {} {} {} {} {}", at.year, at.month, at.day, at.hour, at.minute);
        }
    }

    #[test]
    fn local_time_follows_the_time_zone() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["time::tests::helper_in_a_time_zone", "--exact", "--nocapture"])
            .env("KSP_TIME_HELPER", "1")
            .env("TZ", "Etc/GMT-14")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("local 2026 1 3 13 4"), "{text}");
    }
    // Times without a zone near a change of the clock, with what `Date.parse` of Node gives: a time that the clock
    // shows twice is the earlier moment, and one that it skips has the offset from before the change.
    const NEAR_A_CHANGE: [(&str, &[(&str, &str)]); 2] = [
        (
            "America/New_York",
            &[
                ("2026-03-08T00:30:00", "2026-03-08T05:30:00.000Z"),
                ("2026-03-08T02:30:00", "2026-03-08T07:30:00.000Z"),
                ("2026-03-08T03:30:00", "2026-03-08T07:30:00.000Z"),
                ("2026-03-08T06:30:00", "2026-03-08T10:30:00.000Z"),
                ("2026-11-01T01:30:00", "2026-11-01T05:30:00.000Z"),
                ("2026-11-01T02:30:00", "2026-11-01T07:30:00.000Z"),
                ("2026-11-01T05:30:00", "2026-11-01T10:30:00.000Z"),
            ],
        ),
        (
            "Europe/Paris",
            &[
                ("2026-03-29T01:30:00", "2026-03-29T00:30:00.000Z"),
                ("2026-03-29T02:30:00", "2026-03-29T01:30:00.000Z"),
                ("2026-03-29T03:30:00", "2026-03-29T01:30:00.000Z"),
                ("2026-10-25T01:30:00", "2026-10-24T23:30:00.000Z"),
                ("2026-10-25T02:30:00", "2026-10-25T00:30:00.000Z"),
                ("2026-10-25T03:30:00", "2026-10-25T02:30:00.000Z"),
            ],
        ),
    ];

    /// Run by the test below in the time zones of its table.
    #[test]
    fn helper_near_a_change_of_the_clock() {
        let Ok(zone) = std::env::var("KSP_TIME_ZONE_HELPER") else {
            return;
        };
        let (_, times) = NEAR_A_CHANGE.iter().find(|(name, _)| *name == zone).unwrap();
        for (local, utc) in *times {
            let got = date_ms(&json!(local)).unwrap();
            assert_eq!(iso_string(got), *utc, "{zone} {local}");
        }
        println!("read {}", times.len());
    }

    #[test]
    fn a_time_without_a_zone_near_a_change_of_the_clock_is_read_as_node_reads_it() {
        for (zone, times) in NEAR_A_CHANGE {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "time::tests::helper_near_a_change_of_the_clock",
                    "--exact",
                    "--nocapture",
                ])
                .env("KSP_TIME_ZONE_HELPER", zone)
                .env("TZ", zone)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(text.contains(&format!("read {}", times.len())), "{text}{said}");
        }
    }

    // The offsets that `Date.parse` of Node takes.
    #[test]
    fn an_offset_is_read_as_node_reads_it() {
        let at = |text: &str| date_ms(&serde_json::json!(text));
        let base = at("2026-01-01T00:00:00Z").unwrap();
        assert_eq!(at("2026-01-01T00:00:00+0530"), Some(base - 19_800_000));
        assert_eq!(at("2026-01-01T00:00:00+23:59"), Some(base - 86_340_000));
        for text in [
            "2026-01-01T00:00:00+24:00",
            "2026-01-01T00:00:00+05:60",
            "2026-01-01T00:00:00+05",
        ] {
            assert_eq!(at(text), None, "{text}");
        }
    }

    #[test]
    fn what_is_no_time() {
        for value in [
            serde_json::json!([]),
            serde_json::json!({}),
            serde_json::json!("-000000-01-01"),
            serde_json::json!("2026-01-01T00:00:00."),
        ] {
            assert_eq!(date_ms(&value), None, "{value}");
        }
        // Past what the C library can hold, the time of UTC.
        assert_eq!(local(i64::MAX / 2).month, utc(i64::MAX / 2).month);
    }
}
