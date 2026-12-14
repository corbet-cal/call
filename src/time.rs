//! Our time form: a UTC instant plus an IANA zone name.
//!
//! An [`Instant`] is the only thing compared and stored as "when". The
//! [`Zone`] says in which zone a person thinks about that instant; it decides
//! how the instant is shown and how "every Monday 9:00" is computed. The rules
//! of a zone (its offsets over the years) are not in this crate: they belong
//! to slot `z` ([`crate::slots::z::Zones`]).

use crate::{Error, Result};
use std::fmt;

/// A point in time: whole seconds since 1970-01-01T00:00:00Z (POSIX time,
/// leap seconds not counted). Seconds are the resolution of iCalendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(i64);

impl Instant {
    pub const fn from_unix(seconds: i64) -> Self {
        Instant(seconds)
    }
    pub const fn unix(self) -> i64 {
        self.0
    }
    pub const fn plus(self, seconds: i64) -> Self {
        Instant(self.0 + seconds)
    }
}

/// An IANA time zone name such as `Europe/Zurich` or `UTC`.
///
/// Only the form is checked here; whether the zone exists is the question
/// of slot `z`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Zone(String);

impl Zone {
    pub fn parse(s: &str) -> Result<Self> {
        let ok = !s.is_empty()
            && s.len() <= 64
            && !s.starts_with('/')
            && !s.ends_with('/')
            && !s.contains("//")
            && !s.contains("..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b));
        if ok {
            Ok(Zone(s.to_owned()))
        } else {
            Err(Error::Invalid(format!("zone name {s:?}")))
        }
    }
    pub fn utc() -> Self {
        Zone("UTC".to_owned())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An instant together with the zone it is meant in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZonedTime {
    pub at: Instant,
    pub zone: Zone,
}

/// A stretch of time `[start, end)`. Invariant: `start < end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    start: Instant,
    end: Instant,
}

impl Span {
    pub fn new(start: Instant, end: Instant) -> Result<Self> {
        if start < end {
            Ok(Span { start, end })
        } else {
            Err(Error::Invalid("a span must end after it starts".into()))
        }
    }
    pub fn start(self) -> Instant {
        self.start
    }
    pub fn end(self) -> Instant {
        self.end
    }
    pub fn seconds(self) -> i64 {
        self.end.0 - self.start.0
    }
    pub fn overlaps(self, other: Span) -> bool {
        self.start < other.end && other.start < self.end
    }
    pub fn contains(self, other: Span) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// Merges spans into a sorted list without overlaps or touching neighbours.
pub fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort();
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        match out.last_mut() {
            Some(last) if s.start <= last.end => {
                if s.end > last.end {
                    last.end = s.end;
                }
            }
            _ => out.push(s),
        }
    }
    out
}

/// A day of the week (iCalendar `MO` to `SU`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// A civil date in the proleptic Gregorian calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: i32,
    month: u8,
    day: u8,
}

impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Result<Self> {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let days_in = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => 0,
        };
        if day >= 1 && day <= days_in {
            Ok(Date { year, month, day })
        } else {
            Err(Error::Invalid(format!("date {year}-{month}-{day}")))
        }
    }
    pub fn year(self) -> i32 {
        self.year
    }
    pub fn month(self) -> u8 {
        self.month
    }
    pub fn day(self) -> u8 {
        self.day
    }

    /// Days since 1970-01-01 (H. Hinnant's civil algorithm).
    pub fn days_since_epoch(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The date a number of days after 1970-01-01.
    pub fn from_days_since_epoch(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Date { year, month, day }
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        match (self.days_since_epoch() + 3).rem_euclid(7) {
            0 => Weekday::Mon,
            1 => Weekday::Tue,
            2 => Weekday::Wed,
            3 => Weekday::Thu,
            4 => Weekday::Fri,
            5 => Weekday::Sat,
            _ => Weekday::Sun,
        }
    }
}

/// A wall-clock time of day in minutes after midnight, `0..=1440`
/// (1440 is the end of the day, usable as the end of a window).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalTime(u16);

impl LocalTime {
    pub fn new(hour: u8, minute: u8) -> Result<Self> {
        Self::from_minutes(u16::from(hour) * 60 + u16::from(minute)).and_then(|t| {
            if minute < 60 {
                Ok(t)
            } else {
                Err(Error::Invalid("minute must be below 60".into()))
            }
        })
    }
    pub fn from_minutes(m: u16) -> Result<Self> {
        if m <= 1440 {
            Ok(LocalTime(m))
        } else {
            Err(Error::Invalid(format!("time of day {m} minutes")))
        }
    }
    pub fn minutes(self) -> u16 {
        self.0
    }
}

/// When an event happens.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum When {
    /// A timed event. Invariant: `end.at > start.at`. Start and end may be
    /// meant in different zones (iCalendar allows it).
    Timed { start: ZonedTime, end: ZonedTime },
    /// Whole days, the same dates in every zone (iCalendar `VALUE=DATE`).
    /// Invariant: `days >= 1`.
    AllDay { first: Date, days: u32 },
}

impl When {
    pub fn timed(start: ZonedTime, end: ZonedTime) -> Result<Self> {
        if end.at > start.at {
            Ok(When::Timed { start, end })
        } else {
            Err(Error::Invalid("an event must end after it starts".into()))
        }
    }
    pub fn all_day(first: Date, days: u32) -> Result<Self> {
        if days >= 1 {
            Ok(When::AllDay { first, days })
        } else {
            Err(Error::Invalid(
                "an all-day event lasts at least one day".into(),
            ))
        }
    }

    /// The span as instants, with all-day dates read in the zone whose
    /// offset at that time is `offset_seconds` (east of UTC is positive).
    pub fn span(&self, offset_seconds: i64) -> Span {
        match self {
            When::Timed { start, end } => Span {
                start: start.at,
                end: end.at,
            },
            When::AllDay { first, days } => {
                let s = first.days_since_epoch() * 86_400 - offset_seconds;
                Span {
                    start: Instant(s),
                    end: Instant(s + i64::from(*days) * 86_400),
                }
            }
        }
    }
}
