//! The calendar's time: spans, weekdays, wall-clock times and when an
//! event happens. Instants, zones, dates and zoned times are the house
//! convention's ([`crate::convention::time`]); the rules of a zone (its
//! offsets over the years) belong to slot `z`.

pub use crate::convention::time::{Date, Instant, Zone, ZonedTime};

use crate::Result;
use crate::convention::agent::Refusal;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A stretch of time `[start, end)`. Invariant: `start < end`.
/// JSON: `{"start": <instant>, "end": <instant>}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "SpanWire")]
pub struct Span {
    start: Instant,
    end: Instant,
}

#[derive(Deserialize)]
struct SpanWire {
    start: Instant,
    end: Instant,
}

impl TryFrom<SpanWire> for Span {
    type Error = Refusal;
    fn try_from(w: SpanWire) -> Result<Span> {
        Span::new(w.start, w.end)
    }
}

impl Span {
    pub fn new(start: Instant, end: Instant) -> Result<Self> {
        if start < end {
            Ok(Span { start, end })
        } else {
            Err(Refusal::invalid("a span must end after it starts"))
        }
    }
    pub fn start(self) -> Instant {
        self.start
    }
    pub fn end(self) -> Instant {
        self.end
    }
    pub fn ms(self) -> i64 {
        self.end.unix_ms() - self.start.unix_ms()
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

/// A day of the week. JSON: the JSCalendar `NDay` day, `mo` to `su`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mo,
    Tu,
    We,
    Th,
    Fr,
    Sa,
    Su,
}

impl Weekday {
    pub fn of(date: Date) -> Self {
        [
            Weekday::Mo,
            Weekday::Tu,
            Weekday::We,
            Weekday::Th,
            Weekday::Fr,
            Weekday::Sa,
            Weekday::Su,
        ][usize::from(date.weekday_index())]
    }
}

/// A wall-clock time of day in minutes after midnight, `0..=1440` (1440 is
/// the end of the day, usable as the end of a window). JSON: `"HH:MM"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LocalTime(u16);

impl LocalTime {
    pub fn new(hour: u8, minute: u8) -> Result<Self> {
        if minute >= 60 {
            return Err(Refusal::invalid("minute must be below 60"));
        }
        Self::from_minutes(u16::from(hour) * 60 + u16::from(minute))
    }
    pub fn from_minutes(m: u16) -> Result<Self> {
        if m <= 1440 {
            Ok(LocalTime(m))
        } else {
            Err(Refusal::invalid(format!("time of day {m} minutes")))
        }
    }
    pub fn minutes(self) -> u16 {
        self.0
    }
}

impl fmt::Display for LocalTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

impl From<LocalTime> for String {
    fn from(t: LocalTime) -> String {
        t.to_string()
    }
}

impl TryFrom<String> for LocalTime {
    type Error = Refusal;
    fn try_from(s: String) -> Result<Self> {
        let b = s.as_bytes();
        if b.len() != 5
            || b[2] != b':'
            || !b
                .iter()
                .enumerate()
                .all(|(i, c)| i == 2 || c.is_ascii_digit())
        {
            return Err(Refusal::invalid(format!("time of day {s:?}: HH:MM")));
        }
        LocalTime::new(s[..2].parse().unwrap_or(99), s[3..].parse().unwrap_or(99))
    }
}

/// When an event happens.
///
/// JSON, in JSCalendar / JMAP for Calendars member names:
/// * timed: `{"utcStart", "utcEnd", "timeZone"}`;
/// * whole days: `{"start": "YYYY-MM-DDT00:00:00", "showWithoutTime": true,
///   "duration": "P<n>D", "timeZone"}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "WhenWire", into = "WhenWire")]
pub enum When {
    /// A timed event. Invariant: `end > start`.
    Timed {
        start: Instant,
        end: Instant,
        zone: Zone,
    },
    /// Whole days, counted in a zone (the house convention: a date plus a
    /// zone). Invariant: `days >= 1`.
    AllDay { first: Date, days: u32, zone: Zone },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WhenWire {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    utc_start: Option<Instant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    utc_end: Option<Instant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_without_time: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration: Option<String>,
    time_zone: Zone,
}

impl From<When> for WhenWire {
    fn from(w: When) -> WhenWire {
        match w {
            When::Timed { start, end, zone } => WhenWire {
                utc_start: Some(start),
                utc_end: Some(end),
                start: None,
                show_without_time: None,
                duration: None,
                time_zone: zone,
            },
            When::AllDay { first, days, zone } => WhenWire {
                utc_start: None,
                utc_end: None,
                start: Some(format!("{first}T00:00:00")),
                show_without_time: Some(true),
                duration: Some(format!("P{days}D")),
                time_zone: zone,
            },
        }
    }
}

impl TryFrom<WhenWire> for When {
    type Error = Refusal;
    fn try_from(w: WhenWire) -> Result<When> {
        match w {
            WhenWire {
                utc_start: Some(start),
                utc_end: Some(end),
                start: None,
                show_without_time: None | Some(false),
                duration: None,
                time_zone,
            } => When::timed(start, end, time_zone),
            WhenWire {
                utc_start: None,
                utc_end: None,
                start: Some(s),
                show_without_time: Some(true),
                duration: Some(d),
                time_zone,
            } => {
                let date = s
                    .strip_suffix("T00:00:00")
                    .ok_or_else(|| Refusal::invalid("an all-day start is a date at 00:00:00"))?;
                let days = d
                    .strip_prefix('P')
                    .and_then(|d| d.strip_suffix('D'))
                    .and_then(|n| n.parse().ok())
                    .ok_or_else(|| Refusal::invalid("an all-day duration is P<n>D"))?;
                When::all_day(Date::parse(date)?, days, time_zone)
            }
            _ => Err(Refusal::invalid(
                "a time is utcStart+utcEnd, or start+showWithoutTime+duration",
            )),
        }
    }
}

impl When {
    pub fn timed(start: Instant, end: Instant, zone: Zone) -> Result<Self> {
        if end > start {
            Ok(When::Timed { start, end, zone })
        } else {
            Err(Refusal::invalid("an event must end after it starts"))
        }
    }
    pub fn all_day(first: Date, days: u32, zone: Zone) -> Result<Self> {
        if days >= 1 {
            Ok(When::AllDay { first, days, zone })
        } else {
            Err(Refusal::invalid("an all-day event lasts at least one day"))
        }
    }

    pub fn zone(&self) -> &Zone {
        match self {
            When::Timed { zone, .. } | When::AllDay { zone, .. } => zone,
        }
    }

    /// The span as instants; whole days are read with the zone's offset at
    /// that time, `offset_ms` east of UTC (from slot `z`).
    pub fn span(&self, offset_ms: i64) -> Span {
        match self {
            When::Timed { start, end, .. } => Span {
                start: *start,
                end: *end,
            },
            When::AllDay { first, days, .. } => {
                let s = first.days_since_epoch() * 86_400_000 - offset_ms;
                Span {
                    start: Instant::from_unix_ms(s),
                    end: Instant::from_unix_ms(s + i64::from(*days) * 86_400_000),
                }
            }
        }
    }
}
