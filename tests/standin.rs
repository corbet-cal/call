//! The stand-in passes the contract.

use call::contract::{self, Seed, block_on, cx};
use call::convention::party::Party;
use call::memory::{DeclaredCalendars, Memory};
use call::noun::{Lengths, Place, WeeklyWindow, WorkingHours};
use call::slots::f::Availability;
use call::store::CalendarStore;
use call::time::{Date, LocalTime, Span, Weekday, Zone};
use call::{Slot, Stability};

#[test]
fn store() {
    block_on(contract::store(&Memory::new()));
}
#[test]
fn availability() {
    block_on(contract::availability(&Memory::new()));
}
#[test]
fn booking() {
    block_on(contract::booking(&Memory::new()));
}
#[test]
fn personal() {
    block_on(contract::personal(&Memory::new()));
}
#[test]
fn gateway() {
    block_on(contract::gateway(&Memory::new()));
}
#[test]
fn journal() {
    block_on(contract::journal(&Memory::new()));
}
#[test]
fn reminders() {
    block_on(contract::reminders(&Memory::new()));
}
#[test]
fn sharing() {
    block_on(contract::sharing(&Memory::new()));
}
#[test]
fn exchange() {
    let m = Memory::new();
    block_on(contract::exchange(&m));
    let sent = m.mail().sent();
    assert_eq!(
        sent.len(),
        2,
        "two invitations went through the mail family"
    );
    assert!(
        sent[0]
            .calendar
            .as_deref()
            .is_some_and(|c| c.contains("METHOD:REQUEST"))
    );
}
#[test]
fn zones() {
    block_on(contract::zones(&Memory::new()));
}
#[test]
fn members() {
    block_on(contract::members(&Memory::new()));
}
#[test]
fn check() {
    block_on(contract::check(&Memory::new()));
}
#[test]
fn plan() {
    let m = Memory::new();
    let owner = m.seed_member("planned");
    let d = DeclaredCalendars {
        owner,
        names: vec!["work".into(), "private".into()],
    };
    block_on(contract::plan(&m, &d));
}

#[test]
fn agent() {
    let m = Memory::new();
    let host = m.seed_member("host");
    let cal = block_on(m.create_calendar(&cx("ag0"), &host, "bookings")).unwrap();
    block_on(m.set_working_hours(&cx("ag1"), office(&host))).unwrap();
    let ty = m.seed_meeting_type(contract::TypeSeed {
        owner: host,
        lengths: Lengths::single(30).unwrap(),
        place: Place::Unset,
        needs_approval: false,
        needs_payment: false,
        calendar: cal.id,
    });
    let guest = Party::Unresolved {
        address: call::convention::address::Address::parse("g@example.org").unwrap(),
        name: None,
    };
    let b = block_on(call::slots::b::Bookings::book(
        &m,
        &cx("ag2"),
        call::slots::b::BookingRequest {
            meeting_type: ty.id,
            guest: guest.clone(),
            start: contract::at(0, 10, 0),
            booked_in_zone: Zone::utc(),
            length_minutes: None,
            offer: None,
        },
    ))
    .unwrap();
    let offer = serde_json::json!({
        "meetingType": ty.id, "party": guest, "expires": contract::at(9, 0, 0),
    });
    let cancel = serde_json::json!({ "booking": b.id });
    block_on(contract::agent(
        &m,
        host,
        ("cal.b.offer", offer),
        ("cal.b.cancel", cancel),
    ));
    let after = block_on(call::slots::b::Bookings::booking(&m, &b.id)).unwrap();
    assert_eq!(
        after.status,
        call::noun::BookingStatus::Cancelled,
        "the approved call ran"
    );
    let kinds: Vec<String> = m.envelopes().into_iter().map(|e| e.kind).collect();
    assert!(kinds.contains(&"cal.approval.requested".to_owned()));
    assert!(kinds.contains(&"cal.approval.given".to_owned()));
}

fn office(owner: &call::id::PersonId) -> WorkingHours {
    WorkingHours {
        owner: *owner,
        time_zone: Zone::utc(),
        weekly: [
            Weekday::Mo,
            Weekday::Tu,
            Weekday::We,
            Weekday::Th,
            Weekday::Fr,
        ]
        .into_iter()
        .map(|day| WeeklyWindow {
            day,
            from: LocalTime::new(9, 0).unwrap(),
            to: LocalTime::new(17, 0).unwrap(),
        })
        .collect(),
        overrides: vec![],
    }
}

#[test]
fn slots_have_promises() {
    for s in Slot::ALL {
        assert!(!s.promise().is_empty());
    }
    assert_eq!(Slot::L.stability(), Stability::NoInterface);
    assert_eq!(Slot::R.stability(), Stability::Unstable);
    assert_eq!(Slot::H.stability(), Stability::Draft);
}

#[test]
fn civil_dates_round_trip() {
    let d = Date::new(2027, 1, 4).unwrap();
    assert_eq!(Weekday::of(d), Weekday::Mo);
    assert_eq!(Date::from_days_since_epoch(d.days_since_epoch()), d);
    assert!(Date::new(2027, 2, 29).is_err());
    assert!(Date::new(2028, 2, 29).is_ok());
    for days in [-700_000, -1, 0, 59, 365, 11_016, 2_932_896] {
        assert_eq!(Date::from_days_since_epoch(days).days_since_epoch(), days);
    }
    assert!(LocalTime::new(24, 0).is_ok());
    assert!(LocalTime::new(24, 1).is_err());
}

#[test]
fn hours_in_a_zone_east_of_utc() {
    let m = Memory::new();
    let p = m.seed_member("east");
    block_on(m.set_working_hours(
        &cx("e1"),
        WorkingHours {
            owner: p,
            time_zone: Zone::parse("Etc/GMT-1").unwrap(),
            weekly: vec![WeeklyWindow {
                day: Weekday::Mo,
                from: LocalTime::new(9, 0).unwrap(),
                to: LocalTime::new(10, 0).unwrap(),
            }],
            overrides: vec![],
        },
    ))
    .unwrap();
    let day = Span::new(contract::at(0, 0, 0), contract::at(1, 0, 0)).unwrap();
    let found = block_on(m.find_time(&[p], day, 60)).unwrap();
    assert_eq!(
        found,
        vec![Span::new(contract::at(0, 8, 0), contract::at(0, 9, 0)).unwrap()]
    );
}

#[test]
fn calendar_event_json_uses_jscalendar_names() {
    let m = Memory::new();
    let p = m.seed_member("json");
    let cal = block_on(m.create_calendar(&cx("j1"), &p, "work")).unwrap();
    let new = call::noun::NewEvent::simple(
        "x",
        call::time::When::timed(contract::at(0, 9, 0), contract::at(0, 10, 0), Zone::utc())
            .unwrap(),
    );
    let e = block_on(m.create_event(&cx("j2"), &cal.id, new)).unwrap();
    let v = serde_json::to_value(&e).unwrap();
    for key in [
        "uid",
        "sequence",
        "title",
        "utcStart",
        "utcEnd",
        "timeZone",
        "status",
        "freeBusyStatus",
    ] {
        assert!(v.get(key).is_some(), "member {key}");
    }
    let back: call::noun::CalendarEvent = serde_json::from_value(v).unwrap();
    assert_eq!(back, e);
}
