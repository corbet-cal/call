//! Time (the owner's ruling: RFC 9557, the RFC 3339 timestamp with the IANA
//! zone name in brackets; plain RFC 3339 where only the instant matters,
//! as in the CloudEvents `time` attribute).
//!
//! * An [`Instant`] is a point in time in UTC with millisecond resolution.
//!   Text form: RFC 3339. Written always in UTC with milliseconds,
//!   `YYYY-MM-DDTHH:MM:SS.mmmZ`; read with `Z` or a numeric offset (which
//!   only locates the instant: an offset is never a zone), a fraction of 0
//!   to 3 digits. Refused: leap seconds (`:60`), finer than milliseconds,
//!   lowercase `t`/`z`.
//! * A [`ZonedTime`] is an instant with the zone it is meant in, written per
//!   RFC 9557.
//! * A [`Zone`] is an IANA zone name (`Europe/Zurich`, `UTC`), used wherever
//!   the wall clock matters. Only the form is checked here; the zone's rules
//!   belong to whoever owns zone data.
//! * A [`Date`] is a civil date (`YYYY-MM-DD`); whole days are a date plus
//!   a zone.

use super::Result;
use super::agent::Refusal;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Milliseconds since 1970-01-01T00:00:00Z (leap seconds not counted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(i64);

const MS_PER_DAY: i64 = 86_400_000;

impl Instant {
    pub const fn from_unix_ms(ms: i64) -> Self {
        Instant(ms)
    }
    pub const fn unix_ms(self) -> i64 {
        self.0
    }
    pub const fn plus_ms(self, ms: i64) -> Self {
        Instant(self.0 + ms)
    }
    pub const fn plus_minutes(self, minutes: i64) -> Self {
        Instant(self.0 + minutes * 60_000)
    }

    /// Reads the RFC 3339 text form with `Z`.
    pub fn parse(text: &str) -> Result<Self> {
        let bad = || {
            Refusal::invalid(format!(
                "instant {text:?}: RFC 3339, YYYY-MM-DDTHH:MM:SS[.f{{1,3}}](Z|+HH:MM|-HH:MM)"
            ))
        };
        let b = text.as_bytes();
        if b.len() < 20 || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
            return Err(bad());
        }
        let date = Date::parse(&text[..10]).map_err(|_| bad())?;
        let num = |r: std::ops::Range<usize>| -> Option<i64> {
            let s = &text[r];
            s.bytes()
                .all(|c| c.is_ascii_digit())
                .then(|| s.parse().ok())
                .flatten()
        };
        let (h, m, s) = (
            num(11..13).ok_or_else(bad)?,
            num(14..16).ok_or_else(bad)?,
            num(17..19).ok_or_else(bad)?,
        );
        if h > 23 || m > 59 || s > 59 {
            return Err(bad());
        }
        let rest = &text[19..];
        let (frac, zone) = match rest.find(['Z', '+', '-']) {
            Some(p) => rest.split_at(p),
            None => return Err(bad()),
        };
        let ms = if frac.is_empty() {
            0
        } else {
            let digits = frac.strip_prefix('.').ok_or_else(bad)?;
            if digits.is_empty() || digits.len() > 3 {
                return Err(bad());
            }
            let v = num(20..20 + digits.len()).ok_or_else(bad)?;
            v * 10_i64.pow(3 - digits.len() as u32)
        };
        let offset_min = match zone {
            "Z" => 0,
            _ => {
                let z = zone.as_bytes();
                let at = 19 + frac.len();
                if z.len() != 6 || z[3] != b':' {
                    return Err(bad());
                }
                let (oh, om) = (
                    num(at + 1..at + 3).ok_or_else(bad)?,
                    num(at + 4..at + 6).ok_or_else(bad)?,
                );
                if oh > 23 || om > 59 {
                    return Err(bad());
                }
                let m = oh * 60 + om;
                if z[0] == b'-' { -m } else { m }
            }
        };
        Ok(Instant(
            date.days_since_epoch() * MS_PER_DAY + ((h * 60 + m) * 60 + s) * 1000 + ms
                - offset_min * 60_000,
        ))
    }

    /// The date and the milliseconds into that date, in UTC.
    pub fn utc_date(self) -> (Date, i64) {
        let days = self.0.div_euclid(MS_PER_DAY);
        (
            Date::from_days_since_epoch(days),
            self.0.rem_euclid(MS_PER_DAY),
        )
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (date, ms) = self.utc_date();
        let (s, ms) = (ms / 1000, ms % 1000);
        write!(
            f,
            "{date}T{:02}:{:02}:{:02}.{ms:03}Z",
            s / 3600,
            s / 60 % 60,
            s % 60
        )
    }
}

impl Serialize for Instant {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Instant {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Instant::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// An IANA time zone name.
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
            && s.bytes().next().is_some_and(|c| c.is_ascii_alphabetic())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b));
        if ok {
            Ok(Zone(s.to_owned()))
        } else {
            Err(Refusal::invalid(format!("zone name {s:?}")))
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

impl Serialize for Zone {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Zone {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Zone::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// An instant together with the zone it is meant in.
///
/// Text form: RFC 9557 (an RFC 3339 timestamp with a time zone suffix),
/// written with the UTC instant and the IANA name, for example
/// `2027-01-04T09:00:00.000Z[Europe/Zurich]`. RFC 9557 reads the `Z` as
/// "UTC known, local offset not stated"; the zone name then says how the
/// instant is shown. Writing `Z` instead of the local offset means no zone
/// rules are needed to write or read it. On reading, a numeric offset is
/// accepted too (RFC 9557's usual form); a critical flag
/// (`[!Europe/Zurich]`) is accepted and dropped; any other suffix tag is
/// refused.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZonedTime {
    pub at: Instant,
    pub zone: Zone,
}

impl ZonedTime {
    pub fn parse(text: &str) -> Result<Self> {
        let bad = || {
            Refusal::invalid(format!(
                "zoned time {text:?}: RFC 9557, <instant>Z[<IANA zone>]"
            ))
        };
        let (instant, rest) = text.split_once('[').ok_or_else(bad)?;
        let zone = rest.strip_suffix(']').ok_or_else(bad)?;
        let zone = zone.strip_prefix('!').unwrap_or(zone);
        if zone.contains('[') || zone.contains(']') || zone.contains('=') {
            return Err(bad());
        }
        Ok(ZonedTime {
            at: Instant::parse(instant)?,
            // An offset in the timestamp locates the instant; whether it
            // agrees with the zone's rules is slot z's question.
            zone: Zone::parse(zone)?,
        })
    }
}

impl fmt::Display for ZonedTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}[{}]", self.at, self.zone)
    }
}

impl Serialize for ZonedTime {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ZonedTime {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        ZonedTime::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// A civil date in the proleptic Gregorian calendar, years 0 to 9999.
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
        if (0..=9999).contains(&year) && day >= 1 && day <= days_in {
            Ok(Date { year, month, day })
        } else {
            Err(Refusal::invalid(format!("date {year}-{month}-{day}")))
        }
    }

    /// Reads `YYYY-MM-DD`.
    pub fn parse(s: &str) -> Result<Self> {
        let b = s.as_bytes();
        let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !digits(0..4) {
            return Err(Refusal::invalid(format!("date {s:?}: YYYY-MM-DD")));
        }
        if !digits(5..7) || !digits(8..10) {
            return Err(Refusal::invalid(format!("date {s:?}: YYYY-MM-DD")));
        }
        let n = |r: std::ops::Range<usize>| s[r].parse::<i32>().unwrap_or(-1);
        Date::new(n(0..4), n(5..7) as u8, n(8..10) as u8)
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

    /// Monday is 0, Sunday is 6.
    pub fn weekday_index(self) -> u8 {
        // 1970-01-01 was a Thursday.
        (self.days_since_epoch() + 3).rem_euclid(7) as u8
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Date::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}
