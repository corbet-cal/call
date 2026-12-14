//! Contract tests: generic over the interfaces, so every implementation
//! (the stand-in, an adapter to a product, a core of our own) runs the same
//! checks. Each function panics with a message on the first broken rule.
//!
//! An implementation's test suite provides a [`Seed`]: the few setup steps
//! no interface offers (people come from the directory, meeting types from
//! a declaration), and a view of the changes it emitted.

use crate::Error;
use crate::change::{Change, Envelope, Party};
use crate::id::*;
use crate::noun::*;
use crate::slots::a::Agent;
use crate::slots::b::{BookingRequest, Bookings};
use crate::slots::c::Check;
use crate::slots::f::Availability;
use crate::slots::g::{CalendarRef, Carries, Gateway, SyncLink};
use crate::slots::j::Journal;
use crate::slots::n::Notify;
use crate::slots::p::Plan;
use crate::slots::r::Resources;
use crate::slots::s::Sharing;
use crate::slots::u::Directory;
use crate::slots::x::Exchange;
use crate::slots::z::Zones;
use crate::store::CalendarStore;
use crate::time::*;

/// Setup the interfaces do not offer.
pub trait Seed {
    fn seed_person(&self, name: &str, address: &str) -> Person;
    fn seed_meeting_type(
        &self,
        owner: &PersonId,
        lengths: Lengths,
        place: Place,
        needs_approval: bool,
        calendar: &CalendarId,
    ) -> MeetingType;
    /// Every change emitted so far, oldest first.
    fn emitted(&self) -> Vec<Change>;
}

/// Monday 2027-01-04 at `h:m` UTC, plus `day` days.
pub fn at(day: i64, h: i64, m: i64) -> Instant {
    let monday = Date::new(2027, 1, 4)
        .expect("valid date")
        .days_since_epoch();
    Instant::from_unix((monday + day) * 86_400 + h * 3600 + m * 60)
}

fn utc(i: Instant) -> ZonedTime {
    ZonedTime {
        at: i,
        zone: Zone::utc(),
    }
}

fn span(a: Instant, b: Instant) -> Span {
    Span::new(a, b).expect("test span")
}

fn timed(a: Instant, b: Instant) -> When {
    When::timed(utc(a), utc(b)).expect("test time")
}

fn addr(s: &str) -> Address {
    Address::parse(s).expect("test address")
}

/// Monday to Friday 9:00 to 17:00 UTC.
fn office_hours(owner: &PersonId) -> WorkingHours {
    let day = |d| WeeklyWindow {
        day: d,
        from: LocalTime::new(9, 0).expect("time"),
        to: LocalTime::new(17, 0).expect("time"),
    };
    WorkingHours {
        owner: owner.clone(),
        zone: Zone::utc(),
        weekly: [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
        ]
        .into_iter()
        .map(day)
        .collect(),
        overrides: Vec::new(),
    }
}

fn names(changes: &[Change]) -> Vec<&'static str> {
    changes.iter().map(Change::name).collect()
}

/// The central calendar (letter `l`).
pub fn store<S: CalendarStore + Seed>(s: &S) {
    let p = s.seed_person("Store Owner", "owner@example.org");
    let cal = s.create_calendar(&p.id, "work").expect("create calendar");
    assert!(s.calendars(&p.id).expect("list").contains(&cal));
    assert!(matches!(
        s.create_calendar(&p.id, " "),
        Err(Error::Invalid(_))
    ));

    let e = s
        .create_event(
            &cal.id,
            NewEvent::simple("one", timed(at(0, 10, 0), at(0, 11, 0))),
        )
        .expect("create event");
    assert_eq!(e.sequence, 0, "a new event starts at sequence 0");
    assert!(!e.uid.is_empty(), "the store assigns a uid");
    assert_eq!(s.event(&e.id).expect("read back"), e);

    let mut dup = NewEvent::simple("dup", timed(at(0, 12, 0), at(0, 13, 0)));
    dup.uid = Some(e.uid.clone());
    assert!(
        matches!(s.create_event(&cal.id, dup), Err(Error::Conflict(_))),
        "a uid is unique within its calendar"
    );

    let inside = s
        .events(&cal.id, span(at(0, 10, 30), at(0, 10, 45)))
        .expect("window");
    assert_eq!(inside.len(), 1, "an overlapping event is in the window");
    let outside = s
        .events(&cal.id, span(at(0, 11, 0), at(0, 12, 0)))
        .expect("window");
    assert!(
        outside.is_empty(),
        "spans are half open: an event ending at 11 is not in 11-12"
    );

    let mut changed = e.clone();
    changed.title = "renamed".into();
    let stored = s.update_event(changed.clone()).expect("update");
    assert_eq!(stored.sequence, 1, "an update raises the sequence");
    assert!(
        matches!(s.update_event(changed), Err(Error::Conflict(_))),
        "an update from a stale read is refused"
    );

    s.delete_event(&e.id).expect("delete");
    assert!(matches!(s.event(&e.id), Err(Error::NotFound(_))));
    let n = names(&s.emitted());
    for want in ["event.created", "event.updated", "event.deleted"] {
        assert!(n.contains(&want), "the store emits {want}");
    }
}

/// Free/busy (`f`).
pub fn availability<S: Availability + CalendarStore + Seed>(s: &S) {
    let p = s.seed_person("Busy Person", "busy@example.org");
    let q = s.seed_person("Other Person", "other@example.org");
    let cal = s.create_calendar(&p.id, "work").expect("calendar");
    s.set_working_hours(office_hours(&p.id)).expect("hours");
    s.set_working_hours(office_hours(&q.id)).expect("hours");
    assert_eq!(s.working_hours(&p.id).expect("hours"), office_hours(&p.id));

    s.create_event(
        &cal.id,
        NewEvent::simple("busy", timed(at(0, 10, 0), at(0, 11, 0))),
    )
    .expect("busy event");
    let mut free = NewEvent::simple("free", timed(at(0, 12, 0), at(0, 13, 0)));
    free.transparency = Transparency::Free;
    s.create_event(&cal.id, free).expect("free event");
    let mut cancelled = NewEvent::simple("off", timed(at(0, 14, 0), at(0, 15, 0)));
    cancelled.status = EventStatus::Cancelled;
    s.create_event(&cal.id, cancelled).expect("cancelled event");

    let day = span(at(0, 0, 0), at(1, 0, 0));
    let fb = s.free_busy(&p.id, day).expect("free busy");
    assert_eq!(
        fb.busy,
        vec![span(at(0, 10, 0), at(0, 11, 0))],
        "only busy, not cancelled events make busy time"
    );

    let found = s
        .find_time(&[p.id.clone(), q.id.clone()], day, 60)
        .expect("find");
    assert!(!found.is_empty(), "a common hour exists");
    for f in &found {
        assert_eq!(f.seconds(), 3600, "found times have the asked length");
        assert!(day.contains(*f));
        assert!(
            span(at(0, 9, 0), at(0, 17, 0)).contains(*f),
            "inside working hours"
        );
        assert!(
            !f.overlaps(span(at(0, 10, 0), at(0, 11, 0))),
            "outside busy time"
        );
    }
    let saturday = span(at(5, 0, 0), at(6, 0, 0));
    assert!(
        s.find_time(&[p.id], saturday, 30).expect("find").is_empty(),
        "no hours on Saturday"
    );
}

/// Booking (`b`).
pub fn booking<S: Bookings + Availability + CalendarStore + Seed>(s: &S) {
    let host = s.seed_person("Host", "host@example.org");
    let cal = s.create_calendar(&host.id, "bookings").expect("calendar");
    s.set_working_hours(office_hours(&host.id)).expect("hours");
    let instant = s.seed_meeting_type(
        &host.id,
        Lengths::new(30, &[60]).expect("lengths"),
        Place::Generated,
        false,
        &cal.id,
    );
    let approval = s.seed_meeting_type(
        &host.id,
        Lengths::single(30).expect("len"),
        Place::Unset,
        true,
        &cal.id,
    );
    assert_eq!(s.meeting_types(&host.id).expect("types").len(), 2);

    let guest = Guest {
        name: "Guest".into(),
        address: addr("guest@example.org"),
        zone: Zone::utc(),
    };
    let ask = |ty: &MeetingType, start, len| BookingRequest {
        meeting_type: ty.id.clone(),
        guest: guest.clone(),
        start: utc(start),
        length_minutes: len,
    };

    let day = span(at(0, 0, 0), at(1, 0, 0));
    let slots = s.slots(&instant.id, day, Some(60)).expect("slots");
    assert!(
        slots.iter().all(|x| x.seconds() == 3600),
        "slots have the chosen length"
    );
    assert!(matches!(
        s.slots(&instant.id, day, Some(45)),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.book(ask(&instant, at(0, 10, 0), Some(45))),
        Err(Error::Invalid(_))
    ));
    assert!(
        matches!(
            s.book(ask(&instant, at(0, 7, 0), None)),
            Err(Error::Conflict(_))
        ),
        "outside working hours is not free"
    );

    let b = s.book(ask(&instant, at(0, 10, 0), Some(60))).expect("book");
    assert_eq!(
        b.status,
        BookingStatus::Confirmed,
        "no approval: confirmed at once"
    );
    assert_eq!(b.length_minutes, 60);
    assert!(
        matches!(b.place, Place::Link(_)),
        "a generated place becomes a link"
    );
    let ev = s
        .event(b.event.as_ref().expect("confirmed booking has an event"))
        .expect("event");
    assert_eq!(ev.calendar, cal.id, "written into the type's calendar");
    assert!(
        matches!(
            s.book(ask(&approval, at(0, 10, 30), None)),
            Err(Error::Conflict(_))
        ),
        "a confirmed booking holds its time"
    );

    let r = s.book(ask(&approval, at(0, 13, 0), None)).expect("request");
    assert_eq!(r.status, BookingStatus::Requested);
    assert!(
        matches!(
            s.book(ask(&instant, at(0, 13, 0), None)),
            Err(Error::Conflict(_))
        ),
        "a request holds its time"
    );
    let c = s.confirm(&r.id).expect("confirm");
    assert_eq!(c.status, BookingStatus::Confirmed);
    assert!(c.event.is_some());
    assert!(
        matches!(s.confirm(&r.id), Err(Error::Conflict(_))),
        "confirm only from requested"
    );

    let d = s.book(ask(&approval, at(0, 15, 0), None)).expect("request");
    assert_eq!(
        s.decline(&d.id).expect("decline").status,
        BookingStatus::Declined
    );
    assert!(matches!(
        s.cancel(&d.id, Party::Guest),
        Err(Error::Conflict(_))
    ));
    s.book(ask(&approval, at(0, 15, 0), None))
        .expect("a declined booking frees its time");

    let moved = s.reschedule(&b.id, utc(at(1, 10, 0))).expect("reschedule");
    assert_eq!(moved.start.at, at(1, 10, 0));
    let ev = s
        .event(moved.event.as_ref().expect("event"))
        .expect("event");
    assert_eq!(
        ev.when.span(0).start(),
        at(1, 10, 0),
        "the event moves with the booking"
    );
    s.reschedule(&b.id, utc(at(1, 10, 30)))
        .expect("may overlap its own old time");

    let x = s.cancel(&b.id, Party::Host).expect("cancel");
    assert_eq!(x.status, BookingStatus::Cancelled);
    let ev = s.event(x.event.as_ref().expect("event")).expect("event");
    assert_eq!(
        ev.status,
        EventStatus::Cancelled,
        "the event is kept, cancelled (iTIP)"
    );
    s.book(ask(&instant, at(1, 10, 30), None))
        .expect("a cancelled booking frees its time");

    let n = names(&s.emitted());
    for want in [
        "booking.requested",
        "booking.confirmed",
        "booking.declined",
        "booking.rescheduled",
        "booking.cancelled",
    ] {
        assert!(n.contains(&want), "booking emits {want}");
    }
}

/// Gateway (`g`).
pub fn gateway<S: Gateway + CalendarStore + Seed>(s: &S) {
    let p = s.seed_person("Linked", "linked@example.org");
    let own = s.create_calendar(&p.id, "own").expect("calendar");
    let copies = s.create_calendar(&p.id, "copies").expect("calendar");
    let outside = |n: &str| CalendarRef::Outside {
        provider: "caldav".into(),
        name: n.into(),
    };
    let all = Carries {
        title: true,
        description: true,
        location: true,
    };
    let link = |from, to| SyncLink {
        from,
        to,
        carries: all,
    };
    let good = vec![
        link(outside("phone"), CalendarRef::Ours(copies.id.clone())),
        link(CalendarRef::Ours(own.id.clone()), outside("ours")),
    ];
    s.set_links(&p.id, good.clone()).expect("set links");
    assert_eq!(s.links(&p.id).expect("links"), good);
    s.set_links(&p.id, good[..1].to_vec()).expect("replace");
    assert_eq!(
        s.links(&p.id).expect("links").len(),
        1,
        "set_links replaces the whole list"
    );

    let echo = vec![
        link(outside("phone"), CalendarRef::Ours(copies.id.clone())),
        link(CalendarRef::Ours(copies.id.clone()), outside("phone")),
    ];
    assert!(
        matches!(s.set_links(&p.id, echo), Err(Error::Invalid(_))),
        "no copy of a copy"
    );
    let me = CalendarRef::Ours(own.id.clone());
    assert!(matches!(
        s.set_links(&p.id, vec![link(me.clone(), me)]),
        Err(Error::Invalid(_))
    ));
}

/// Journal (`j`).
pub fn journal<J: Journal>(j: &J) {
    let env = |id: &str, items| Envelope {
        id: Id::parse(id).expect("id"),
        version: 0,
        at: at(0, 0, 0),
        change: Change::DriftFound { items },
    };
    let before = j.read(None, usize::MAX).expect("read").len();
    j.append(&env("contract_a", 1)).expect("append");
    j.append(&env("contract_a", 1))
        .expect("the same envelope twice is fine");
    assert!(matches!(
        j.append(&env("contract_a", 2)),
        Err(Error::Conflict(_))
    ));
    j.append(&env("contract_b", 1)).expect("append");
    let all = j.read(None, usize::MAX).expect("read");
    assert_eq!(all.len(), before + 2, "a repeated envelope is kept once");
    let after = j
        .read(Some(&Id::parse("contract_a").expect("id")), 10)
        .expect("read");
    assert_eq!(
        after.first().map(|e| e.id.as_str()),
        Some("contract_b"),
        "append order"
    );
}

/// Notify (`n`).
pub fn notify<S: Notify + CalendarStore + Seed>(s: &S) {
    let p = s.seed_person("Reminded", "reminded@example.org");
    let cal = s.create_calendar(&p.id, "work").expect("calendar");
    let e = s
        .create_event(
            &cal.id,
            NewEvent::simple("call", timed(at(0, 10, 0), at(0, 11, 0))),
        )
        .expect("event");
    let r = Reminder {
        id: Id::parse("contract_r").expect("id"),
        event: e.id.clone(),
        trigger: Trigger::BeforeStart(900),
        action: ReminderAction::Email,
        to: p.address.clone(),
    };
    s.add_reminder(r.clone()).expect("add");
    let due = s.due(span(at(0, 9, 0), at(0, 10, 0))).expect("due");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].at, at(0, 9, 45), "counted from the event's start");
    assert!(
        s.due(span(at(0, 9, 46), at(0, 10, 0)))
            .expect("due")
            .is_empty()
    );
    let mut lost = r.clone();
    lost.event = Id::parse("no_such_event").expect("id");
    assert!(matches!(s.add_reminder(lost), Err(Error::NotFound(_))));
    s.remove_reminder(&r.id).expect("remove");
    assert!(
        s.due(span(at(0, 9, 0), at(0, 10, 0)))
            .expect("due")
            .is_empty()
    );
}

/// Plan (`p`).
pub fn plan<P: Plan>(p: &P, declared: &P::Declaration) {
    p.apply(declared).expect("apply");
    assert!(
        p.drift(declared).expect("drift").is_empty(),
        "no drift after apply"
    );
    assert!(
        p.apply(declared).expect("apply").is_empty(),
        "a second apply changes nothing"
    );
}

/// Sharing (`s`).
pub fn sharing<S: Sharing + CalendarStore + Seed>(s: &S) {
    let owner = s.seed_person("Sharer", "sharer@example.org");
    let friend = s.seed_person("Friend", "friend@example.org");
    let cal = s.create_calendar(&owner.id, "shared").expect("calendar");
    let g = |person: &PersonId, access| Grant {
        calendar: cal.id.clone(),
        person: person.clone(),
        access,
    };
    s.grant(g(&friend.id, Access::Read)).expect("grant");
    s.grant(g(&friend.id, Access::Write)).expect("regrant");
    assert_eq!(
        s.grants(&cal.id).expect("grants"),
        vec![g(&friend.id, Access::Write)]
    );
    assert!(matches!(
        s.grant(g(&owner.id, Access::Read)),
        Err(Error::Invalid(_))
    ));
    s.revoke(&cal.id, &friend.id).expect("revoke");
    assert!(matches!(
        s.revoke(&cal.id, &friend.id),
        Err(Error::NotFound(_))
    ));
    assert!(names(&s.emitted()).contains(&"sharing.changed"));
}

/// Exchange (`x`).
pub fn exchange<X: Exchange>(x: &X) {
    let inv = |seq, to: Vec<Address>| Invitation {
        id: Id::parse(&format!("contract_i{seq}")).expect("id"),
        method: Method::Request,
        uid: "contract-uid@example.org".into(),
        sequence: seq,
        from: addr("organizer@example.org"),
        to,
        reply: None,
    };
    let to = vec![addr("attendee@example.org")];
    assert!(matches!(x.send(&inv(0, vec![])), Err(Error::Invalid(_))));
    x.send(&inv(1, to.clone())).expect("send");
    x.send(&inv(2, to.clone())).expect("a newer sequence");
    assert!(
        matches!(x.send(&inv(1, to)), Err(Error::Conflict(_))),
        "a stale sequence"
    );
    assert_eq!(
        x.history("contract-uid@example.org")
            .expect("history")
            .len(),
        2
    );
}

/// Zones (`z`).
pub fn zones<Z: Zones>(z: &Z) {
    assert_eq!(z.offset(&Zone::utc(), at(0, 0, 0)).expect("utc"), 0);
    let mars = Zone::parse("Mars/Olympus_Mons").expect("well formed");
    assert!(matches!(
        z.offset(&mars, at(0, 0, 0)),
        Err(Error::NotFound(_))
    ));
}

/// Directory (`u`).
pub fn directory<D: Directory + Seed>(d: &D) {
    let p = d.seed_person("Listed", "listed@example.org");
    assert!(d.people().expect("people").contains(&p));
    assert_eq!(d.person(&p.id).expect("person"), p);
    assert!(matches!(
        d.person(&Id::parse("nobody").expect("id")),
        Err(Error::NotFound(_))
    ));
}

/// Resources (`r`).
pub fn resources<R: Resources>(r: &R) {
    let room = r
        .add_resource("Room", ResourceKind::Room, addr("room@example.org"))
        .expect("add");
    assert!(r.resources().expect("list").contains(&room));
    assert!(matches!(
        r.add_resource("Again", ResourceKind::Room, addr("room@example.org")),
        Err(Error::Conflict(_))
    ));
}

/// Agent (`a`).
pub fn agent<A: Agent>(a: &A) {
    let tools = a.tools().expect("tools");
    let mut seen = std::collections::HashSet::new();
    for t in &tools {
        assert!(
            !t.name.is_empty() && seen.insert(t.name.clone()),
            "tool names unique"
        );
    }
    assert!(matches!(
        a.call("no_such_tool", "{}"),
        Err(Error::NotFound(_))
    ));
}

/// Checks (`c`).
pub fn check<C: Check>(c: &C) {
    assert!(!c.name().is_empty());
    let _ = c.run();
}
