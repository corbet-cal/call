//! The stand-in passes the contract.

use call::contract::{self, Seed};
use call::id::Id;
use call::memory::{DeclaredCalendars, Memory};
use call::noun::Address;
use call::slots::u::Directory;
use call::time::{Date, LocalTime, Span, Weekday, Zone};
use call::{Slot, Stability};

fn fx() -> Memory {
    Memory::new()
}

#[test]
fn store() {
    contract::store(&fx());
}
#[test]
fn availability() {
    contract::availability(&fx());
}
#[test]
fn booking() {
    contract::booking(&fx());
}
#[test]
fn gateway() {
    contract::gateway(&fx());
}
#[test]
fn notify() {
    contract::notify(&fx());
}
#[test]
fn sharing() {
    contract::sharing(&fx());
}
#[test]
fn directory() {
    contract::directory(&fx());
}
#[test]
fn journal() {
    contract::journal(&Memory::new());
}
#[test]
fn exchange() {
    contract::exchange(&Memory::new());
}
#[test]
fn zones() {
    contract::zones(&Memory::new());
}
#[test]
fn resources() {
    contract::resources(&Memory::new());
}
#[test]
fn agent() {
    contract::agent(&Memory::new());
}
#[test]
fn check() {
    contract::check(&Memory::new());
}
#[test]
fn plan() {
    let m = Memory::new();
    let p = m.add_person(
        "Planned",
        Address::parse("plan@example.org").unwrap(),
        Zone::utc(),
    );
    let d = DeclaredCalendars {
        owner: p.id,
        names: vec!["work".into(), "private".into()],
    };
    contract::plan(&m, &d);
}

#[test]
fn ids_and_zones_have_a_form() {
    assert!(Id::<()>::parse("").is_err());
    assert!(Id::<()>::parse("Has-Upper").is_err());
    assert!(Id::<()>::parse("ok_1").is_ok());
    assert!(Zone::parse("Europe/Zurich").is_ok());
    assert!(Zone::parse("America/Argentina/Buenos_Aires").is_ok());
    assert!(Zone::parse("Etc/GMT-14").is_ok());
    assert!(Zone::parse("../etc/passwd").is_err());
    assert!(Zone::parse("Not A Zone").is_err());
    assert!(Address::parse("mailto:a@b.example").is_ok());
    assert!(Address::parse("nobody").is_err());
}

#[test]
fn civil_dates_round_trip() {
    let d = Date::new(2027, 1, 4).unwrap();
    assert_eq!(d.weekday(), Weekday::Mon);
    assert_eq!(Date::from_days_since_epoch(d.days_since_epoch()), d);
    assert_eq!(Date::new(1970, 1, 1).unwrap().days_since_epoch(), 0);
    assert!(Date::new(2027, 2, 29).is_err());
    assert!(Date::new(2028, 2, 29).is_ok());
    for days in [-800_000, -1, 0, 59, 365, 11_016, 2_932_896] {
        assert_eq!(Date::from_days_since_epoch(days).days_since_epoch(), days);
    }
    assert!(LocalTime::new(24, 0).is_ok());
    assert!(LocalTime::new(24, 1).is_err());
    assert!(LocalTime::new(9, 60).is_err());
}

#[test]
fn spans_are_half_open() {
    let a = contract::at(0, 10, 0);
    let b = contract::at(0, 11, 0);
    assert!(Span::new(b, a).is_err());
    assert!(Span::new(a, a).is_err());
    let s = Span::new(a, b).unwrap();
    assert!(!s.overlaps(Span::new(b, b.plus(60)).unwrap()));
}

#[test]
fn hours_in_a_zone_east_of_utc() {
    use call::noun::{WeeklyWindow, WorkingHours};
    use call::slots::f::Availability;
    let m = Memory::new();
    let p = m.add_person(
        "East",
        Address::parse("east@example.org").unwrap(),
        Zone::utc(),
    );
    m.set_working_hours(WorkingHours {
        owner: p.id.clone(),
        zone: Zone::parse("Etc/GMT-1").unwrap(),
        weekly: vec![WeeklyWindow {
            day: Weekday::Mon,
            from: LocalTime::new(9, 0).unwrap(),
            to: LocalTime::new(10, 0).unwrap(),
        }],
        overrides: vec![],
    })
    .unwrap();
    let day = Span::new(contract::at(0, 0, 0), contract::at(1, 0, 0)).unwrap();
    let found = m.find_time(&[p.id], day, 60).unwrap();
    assert_eq!(
        found,
        vec![Span::new(contract::at(0, 8, 0), contract::at(0, 9, 0)).unwrap()]
    );
}

#[test]
fn every_slot_has_a_promise() {
    let mut letters = String::new();
    for s in Slot::ALL {
        letters.push(s.letter());
        assert!(!s.promise().is_empty());
        assert_eq!(s.piece().len(), 4);
    }
    assert_eq!(letters, "abcdefghijklmnopqrstuvwxyz");
    assert_eq!(Slot::L.stability(), Stability::NoInterface);
    assert_eq!(Slot::B.stability(), Stability::Draft);
    assert_eq!(Slot::W.stability(), Stability::Unstable);
}

#[test]
fn directory_lists_seeded_people() {
    let f = fx();
    let p = f.seed_person("Seeded", "seeded@example.org");
    assert_eq!(f.person(&p.id).unwrap(), p);
}
