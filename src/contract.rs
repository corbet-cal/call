//! Contract tests: generic over the interfaces, so every implementation
//! (the stand-in, an adapter to a product, a core of our own) runs the same
//! checks. Each suite is an `async fn` that panics with a message on the
//! first broken rule; an adapter runs them on its own runtime, the
//! stand-in's tests through [`block_on`].
//!
//! An implementation's test suite provides a [`Seed`]: the few setup steps
//! no interface offers (members come from the directory, meeting types from
//! a declaration, time from the clock), and a view of what it emitted.

use crate::Code;
use crate::convention::agent::{Context, Effect, Grant, IdempotencyKey};
use crate::convention::envelope::{Actor, Cause, Envelope};
use crate::convention::external::External;
use crate::convention::party::Party;
use crate::id::*;
use crate::noun::*;
use crate::slots::a::Agent;
use crate::slots::b::{BookingRequest, Bookings};
use crate::slots::c::Check;
use crate::slots::e::Outbox;
use crate::slots::f::Availability;
use crate::slots::g::{
    Candidate, ConnectionState, Direction, Flow, Gateway, Limit, Op, Origin, Pair, PairState,
    Planned, Provider,
};
use crate::slots::h::{Intake, Receipt};
use crate::slots::j::Journal;
use crate::slots::n::{NewReminder, Reminders};
use crate::slots::p::Plan;
use crate::slots::s::Sharing;
use crate::slots::u::Members;
use crate::slots::x::{Exchange, Outgoing};
use crate::slots::z::Zones;
use crate::store::{CalendarStore, PersonalData};
use crate::time::*;
use std::future::Future;
use std::pin::pin;
use std::task::{Context as TaskContext, Poll, Waker};

/// Runs a future that never waits (the stand-in's). Panics if it waits: a
/// stand-in that waits is a bug, and an adapter uses a real runtime.
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = TaskContext::from_waker(Waker::noop());
    match f.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("a stand-in future waited"),
    }
}

/// What a meeting type is seeded with.
pub struct TypeSeed {
    pub owner: PersonId,
    pub lengths: Lengths,
    pub place: Place,
    pub needs_approval: bool,
    pub needs_payment: bool,
    pub calendar: CalendarId,
}

/// Setup the interfaces do not offer.
pub trait Seed {
    /// Adds a member with the address `<name>@example.org`.
    fn seed_member(&self, name: &str) -> PersonId;
    fn seed_meeting_type(&self, ty: TypeSeed) -> MeetingType;
    /// What the engine would do on the next preview or run of a connection.
    fn seed_plan(&self, connection: &ConnectionId, operations: Vec<Planned>);
    /// A pair a declaration sets (`declared`, with its reason), under a
    /// connection that exists.
    fn seed_declared(
        &self,
        connection: &ConnectionId,
        ours: CalendarId,
        theirs: External,
        direction: Direction,
        why: &str,
    ) -> Pair;
    /// Every envelope emitted so far, oldest first.
    fn emitted(&self) -> Vec<Envelope>;
    /// Moves the clock; returns the envelopes that became due.
    fn advance_to(&self, now: Instant) -> Vec<Envelope>;
}

/// A test context: a person outside, an outside cause, the given key.
pub fn cx(key: &str) -> Context {
    let outside = External::new("test", "call", key).expect("external");
    Context {
        actor: Actor::Outside(outside.clone()),
        cause: Cause::Outside(outside),
        run: None,
        key: IdempotencyKey::new(key).expect("key"),
    }
}

/// Monday 2027-01-04 at `h:m` UTC, plus `day` days.
pub fn at(day: i64, h: i64, m: i64) -> Instant {
    let monday = Date::new(2027, 1, 4).expect("date").days_since_epoch();
    Instant::from_unix_ms(((monday + day) * 1440 + h * 60 + m) * 60_000)
}

fn span(a: Instant, b: Instant) -> Span {
    Span::new(a, b).expect("test span")
}

fn timed(a: Instant, b: Instant) -> When {
    When::timed(a, b, Zone::utc()).expect("test time")
}

fn guest(addr: &str) -> Party {
    Party::Unresolved {
        address: crate::convention::address::Address::parse(addr).expect("address"),
        name: Some("Guest Name".into()),
    }
}

fn code<T: std::fmt::Debug>(r: crate::Result<T>) -> Code {
    match r {
        Ok(v) => panic!("expected a refusal, got {v:?}"),
        Err(e) => {
            e.check().expect("a well-formed refusal");
            e.code
        }
    }
}

/// Monday to Friday 9:00 to 17:00 UTC.
fn office_hours(owner: &PersonId) -> WorkingHours {
    let day = |d| WeeklyWindow {
        day: d,
        from: LocalTime::new(9, 0).expect("time"),
        to: LocalTime::new(17, 0).expect("time"),
    };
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
        .map(day)
        .collect(),
        overrides: Vec::new(),
    }
}

fn kinds(envelopes: &[Envelope]) -> Vec<String> {
    envelopes.iter().map(|e| e.kind.clone()).collect()
}

/// The central calendar (letter `l`).
pub async fn store<S: CalendarStore + Seed>(s: &S) {
    let p = s.seed_member("owner");
    let cal = s
        .create_calendar(&cx("l1"), &p, "work")
        .await
        .expect("create calendar");
    assert_eq!(
        s.create_calendar(&cx("l1"), &p, "work")
            .await
            .expect("repeat"),
        cal,
        "the same key creates once"
    );
    assert_eq!(s.calendars(&p).await.expect("list"), vec![cal.clone()]);
    assert_eq!(
        code(s.create_calendar(&cx("l2"), &p, " ").await),
        Code::Invalid
    );
    assert_eq!(
        code(s.create_calendar(&cx("l1"), &p, "other").await),
        Code::Conflict,
        "a key reused with other input"
    );

    let new = NewEvent::simple("one", timed(at(0, 10, 0), at(0, 11, 0)));
    let e = s
        .create_event(&cx("l3"), &cal.id, new.clone())
        .await
        .expect("create event");
    assert_eq!(e.sequence, 0, "a new event starts at sequence 0");
    assert!(!e.uid.is_empty(), "the store assigns a uid");
    assert_eq!(s.event(&e.id).await.expect("read back"), e);
    let again = s
        .create_event(&cx("l3"), &cal.id, new)
        .await
        .expect("repeat");
    assert_eq!(again.id, e.id, "a repeated create makes one event");

    let mut dup = NewEvent::simple("dup", timed(at(0, 12, 0), at(0, 13, 0)));
    dup.uid = Some(e.uid.clone());
    assert_eq!(
        code(s.create_event(&cx("l4"), &cal.id, dup).await),
        Code::Conflict,
        "a uid is unique within its calendar"
    );
    let inside = s
        .events(&cal.id, span(at(0, 10, 30), at(0, 10, 45)))
        .await
        .expect("window");
    assert_eq!(inside.len(), 1, "an overlapping event is in the window");
    let outside = s
        .events(&cal.id, span(at(0, 11, 0), at(0, 12, 0)))
        .await
        .expect("window");
    assert!(outside.is_empty(), "spans are half open");

    let mut changed = e.clone();
    changed.title = "renamed".into();
    let stored = s
        .update_event(&cx("l5"), changed.clone())
        .await
        .expect("update");
    assert_eq!(stored.sequence, 1, "an update raises the sequence");
    assert_eq!(
        code(s.update_event(&cx("l6"), changed).await),
        Code::Conflict,
        "an update from a stale read is refused"
    );
    s.delete_event(&cx("l7"), &e.id).await.expect("delete");
    s.delete_event(&cx("l7"), &e.id)
        .await
        .expect("a repeated delete is fine");
    assert_eq!(code(s.event(&e.id).await), Code::NotFound);
    let k = kinds(&s.emitted());
    for want in [
        "cal.calendar_event.created",
        "cal.calendar_event.updated",
        "cal.calendar_event.deleted",
    ] {
        assert_eq!(
            k.iter().filter(|x| *x == want).count(),
            1,
            "the store emits {want} once"
        );
    }
}

/// Free/busy (`f`).
pub async fn availability<S: Availability + CalendarStore + Seed>(s: &S) {
    let p = s.seed_member("busy");
    let q = s.seed_member("other");
    let cal = s
        .create_calendar(&cx("f1"), &p, "work")
        .await
        .expect("calendar");
    s.set_working_hours(&cx("f2"), office_hours(&p))
        .await
        .expect("hours");
    s.set_working_hours(&cx("f3"), office_hours(&q))
        .await
        .expect("hours");
    assert_eq!(s.working_hours(&p).await.expect("hours"), office_hours(&p));

    s.create_event(
        &cx("f4"),
        &cal.id,
        NewEvent::simple("busy", timed(at(0, 10, 0), at(0, 11, 0))),
    )
    .await
    .expect("busy event");
    let mut free = NewEvent::simple("free", timed(at(0, 12, 0), at(0, 13, 0)));
    free.free_busy_status = FreeBusyStatus::Free;
    s.create_event(&cx("f5"), &cal.id, free)
        .await
        .expect("free event");
    let mut off = NewEvent::simple("off", timed(at(0, 14, 0), at(0, 15, 0)));
    off.status = EventStatus::Cancelled;
    s.create_event(&cx("f6"), &cal.id, off)
        .await
        .expect("cancelled event");

    let day = span(at(0, 0, 0), at(1, 0, 0));
    let fb = s.free_busy(&p, day).await.expect("free busy");
    assert_eq!(
        fb.busy,
        vec![span(at(0, 10, 0), at(0, 11, 0))],
        "only busy, not cancelled events make busy time"
    );
    let found = s.find_time(&[p, q], day, 60).await.expect("find");
    assert!(!found.is_empty(), "a common hour exists");
    for f in &found {
        assert_eq!(f.ms(), 3_600_000, "found times have the asked length");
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
        s.find_time(&[p], saturday, 30)
            .await
            .expect("find")
            .is_empty(),
        "no hours on Saturday"
    );
}

/// Booking (`b`).
pub async fn booking<S: Bookings + Availability + CalendarStore + Seed>(s: &S) {
    let host = s.seed_member("host");
    let cal = s
        .create_calendar(&cx("b0"), &host, "bookings")
        .await
        .expect("calendar");
    s.set_working_hours(&cx("b1"), office_hours(&host))
        .await
        .expect("hours");
    let instant = s.seed_meeting_type(TypeSeed {
        owner: host,
        lengths: Lengths::new(30, &[60]).expect("lengths"),
        place: Place::Generated,
        needs_approval: false,
        needs_payment: false,
        calendar: cal.id,
    });
    let approval = s.seed_meeting_type(TypeSeed {
        owner: host,
        lengths: Lengths::single(30).expect("lengths"),
        place: Place::Unset,
        needs_approval: true,
        needs_payment: false,
        calendar: cal.id,
    });
    assert_eq!(s.meeting_types(&host).await.expect("types").len(), 2);

    let ask = |ty: &MeetingType, start, len| BookingRequest {
        meeting_type: ty.id,
        guest: guest("guest@example.org"),
        start,
        booked_in_zone: Zone::utc(),
        length_minutes: len,
        offer: None,
    };
    let day = span(at(0, 0, 0), at(1, 0, 0));
    let slots = s.slots(&instant.id, day, Some(60)).await.expect("slots");
    assert!(
        slots.iter().all(|x| x.ms() == 3_600_000),
        "slots have the chosen length"
    );
    assert_eq!(
        code(s.slots(&instant.id, day, Some(45)).await),
        Code::Invalid
    );
    assert_eq!(
        code(
            s.book(&cx("b2"), ask(&instant, at(0, 10, 0), Some(45)))
                .await
        ),
        Code::Invalid
    );
    assert_eq!(
        code(s.book(&cx("b3"), ask(&instant, at(0, 7, 0), None)).await),
        Code::Conflict,
        "outside working hours is not free"
    );

    let b = s
        .book(&cx("b4"), ask(&instant, at(0, 10, 0), Some(60)))
        .await
        .expect("book");
    assert_eq!(
        b.status,
        BookingStatus::Confirmed,
        "no approval: confirmed at once"
    );
    assert!(
        matches!(b.place, Place::Session { .. }),
        "a generated place becomes a session"
    );
    let again = s
        .book(&cx("b4"), ask(&instant, at(0, 10, 0), Some(60)))
        .await
        .expect("repeat");
    assert_eq!(again, b, "the same key books once");
    let ev = s
        .event(&b.event.expect("confirmed booking has an event"))
        .await
        .expect("event");
    assert_eq!(ev.calendar, cal.id, "written into the type's calendar");
    assert_eq!(
        code(s.book(&cx("b5"), ask(&approval, at(0, 10, 30), None)).await),
        Code::Conflict,
        "a confirmed booking holds its time"
    );

    let r = s
        .book(&cx("b6"), ask(&approval, at(0, 13, 0), None))
        .await
        .expect("request");
    assert_eq!(r.status, BookingStatus::Requested);
    assert_eq!(
        code(s.book(&cx("b7"), ask(&instant, at(0, 13, 0), None)).await),
        Code::Conflict,
        "a request holds its time"
    );
    let c = s.confirm(&cx("b8"), &r.id).await.expect("confirm");
    assert_eq!(c.status, BookingStatus::Confirmed);
    assert!(c.event.is_some());
    assert_eq!(
        code(s.confirm(&cx("b9"), &r.id).await),
        Code::Conflict,
        "confirm only from requested"
    );

    let d = s
        .book(&cx("b10"), ask(&approval, at(0, 15, 0), None))
        .await
        .expect("request");
    assert_eq!(
        s.decline(&cx("b11"), &d.id).await.expect("decline").status,
        BookingStatus::Declined
    );
    assert_eq!(code(s.cancel(&cx("b12"), &d.id).await), Code::Conflict);
    s.book(&cx("b13"), ask(&approval, at(0, 15, 0), None))
        .await
        .expect("a declined booking frees its time");

    let moved = s
        .reschedule(&cx("b14"), &b.id, at(1, 10, 0))
        .await
        .expect("reschedule");
    assert_eq!(moved.start, at(1, 10, 0));
    let ev = s.event(&moved.event.expect("event")).await.expect("event");
    assert_eq!(
        ev.when.span(0).start(),
        at(1, 10, 0),
        "the event moves with the booking"
    );
    s.reschedule(&cx("b15"), &b.id, at(1, 10, 30))
        .await
        .expect("may overlap its own old time");
    let x = s.cancel(&cx("b16"), &b.id).await.expect("cancel");
    assert_eq!(x.status, BookingStatus::Cancelled);
    let ev = s.event(&x.event.expect("event")).await.expect("event");
    assert_eq!(
        ev.status,
        EventStatus::Cancelled,
        "the event is kept, cancelled (iTIP)"
    );
    s.book(&cx("b17"), ask(&instant, at(1, 10, 30), None))
        .await
        .expect("a cancelled booking frees its time");

    // offers
    let o = s
        .offer(
            &cx("b18"),
            &approval.id,
            guest("offered@example.org"),
            at(7, 0, 0),
        )
        .await
        .expect("offer");
    let mut through = ask(&approval, at(2, 9, 0), None);
    through.offer = Some(o.id);
    let ob = s
        .book(&cx("b19"), through.clone())
        .await
        .expect("book through the offer");
    assert_eq!(ob.offer, Some(o.id));
    through.start = at(2, 11, 0);
    assert_eq!(
        code(s.book(&cx("b20"), through).await),
        Code::Conflict,
        "an offer is used once"
    );

    let k = kinds(&s.emitted());
    for want in [
        "cal.offer.created",
        "cal.booking.requested",
        "cal.booking.confirmed",
        "cal.booking.declined",
        "cal.booking.rescheduled",
        "cal.booking.cancelled",
    ] {
        assert!(k.iter().any(|x| x == want), "booking emits {want}");
    }
    for e in s.emitted() {
        let text = serde_json::to_string(&e).expect("json");
        assert!(
            !text.contains("guest@example.org") && !text.contains("Guest Name"),
            "{} carries a guest's personal field",
            e.kind
        );
    }
}

/// Personal data (`l`).
pub async fn personal<S: PersonalData + Bookings + Availability + CalendarStore + Seed>(s: &S) {
    let host = s.seed_member("eraser");
    let cal = s
        .create_calendar(&cx("p0"), &host, "bookings")
        .await
        .expect("calendar");
    s.set_working_hours(&cx("p1"), office_hours(&host))
        .await
        .expect("hours");
    let ty = s.seed_meeting_type(TypeSeed {
        owner: host,
        lengths: Lengths::single(30).expect("lengths"),
        place: Place::Unset,
        needs_approval: false,
        needs_payment: false,
        calendar: cal.id,
    });
    let g = guest("forget@example.org");
    let b = s
        .book(
            &cx("p2"),
            BookingRequest {
                meeting_type: ty.id,
                guest: g.clone(),
                start: at(0, 10, 0),
                booked_in_zone: Zone::utc(),
                length_minutes: None,
                offer: None,
            },
        )
        .await
        .expect("book");
    let erased = s.erase(&cx("p3"), &g).await.expect("erase");
    assert_eq!(erased.bookings, vec![b.id]);
    assert_eq!(
        s.booking(&b.id).await.expect("booking").guest,
        None,
        "the guest is gone"
    );
    assert_eq!(
        s.booking(&b.id).await.expect("booking").status,
        BookingStatus::Confirmed,
        "state stays"
    );
    let ev = s.event(&b.event.expect("event")).await.expect("event");
    assert!(ev.participants.is_empty(), "the participant is gone");
    let second = s.erase(&cx("p4"), &g).await.expect("erase again");
    assert!(
        second.bookings.is_empty() && second.events.is_empty(),
        "nothing left to erase"
    );
    assert!(
        kinds(&s.emitted())
            .iter()
            .any(|k| k == "cal.personal.erased")
    );
}

async fn state<S: Gateway>(s: &S, person: &PersonId, id: &ConnectionId) -> ConnectionState {
    let all = s.connections(person).await.expect("connections");
    all.iter().find(|c| &c.id == id).expect("connection").state
}

/// Gateway (`g`).
pub async fn gateway<S: Gateway + CalendarStore + Seed>(s: &S) {
    fn find(pairs: &[Pair], theirs: &str) -> PairId {
        pairs
            .iter()
            .find(|p| p.theirs.value == theirs)
            .expect("pair")
            .id
    }
    fn plan(pair: PairId, uid: &str, flow: Flow, op: Op) -> Planned {
        Planned {
            pair,
            uid: uid.into(),
            flow,
            op,
            title: format!("title of {uid}"),
            detail: String::new(),
        }
    }
    let them = |n: &str| External::new("caldav", "calendar", n).expect("external");
    let secret = External::new("openbao", "secret", "icloud/linked").expect("external");
    let p = s.seed_member("linked");
    let q = s.seed_member("other");
    let mut ours = Vec::new();
    for (n, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
        let c = s
            .create_calendar(&cx(&format!("g0{n}")), &p, name)
            .await
            .expect("calendar");
        ours.push(c.id);
    }
    let theirs_q = s
        .create_calendar(&cx("g0q"), &q, "q")
        .await
        .expect("calendar")
        .id;
    let cand = |ours: CalendarId, n: &str| Candidate {
        ours,
        theirs: them(n),
    };

    // propose: proposed connection, proposed pairs, a reference, no run
    let conn = s
        .propose(
            &cx("g1"),
            &p,
            Provider::Icloud,
            "linked@icloud.example",
            Some(secret.clone()),
            vec![cand(ours[0], "phone"), cand(ours[1], "work")],
        )
        .await
        .expect("propose");
    assert_eq!(conn.state, ConnectionState::Proposed);
    assert_eq!(conn.credential, Some(secret.clone()), "a reference only");
    let again = s
        .propose(
            &cx("g1"),
            &p,
            Provider::Icloud,
            "linked@icloud.example",
            Some(secret.clone()),
            vec![cand(ours[0], "phone"), cand(ours[1], "work")],
        )
        .await
        .expect("same key, same answer");
    assert_eq!(again, conn, "a repeated key acts once");
    let pairs = s.pairs(&p).await.expect("pairs");
    assert_eq!(pairs.len(), 2);
    assert!(pairs.iter().all(|x| x.connection == conn.id
        && x.direction == Direction::Both
        && x.origin == Origin::Proposed
        && x.state == PairState::Proposed
        && x.why.is_none()));
    assert_eq!(
        s.connections(&p).await.expect("connections"),
        vec![conn.clone()]
    );
    assert!(s.connections(&q).await.expect("connections").is_empty());
    let (phone, work) = (find(&pairs, "phone"), find(&pairs, "work"));

    // uniqueness: per (person, provider, login), (connection, ours), theirs
    assert_eq!(
        code(
            s.propose(
                &cx("g2"),
                &p,
                Provider::Icloud,
                "linked@icloud.example",
                None,
                vec![]
            )
            .await
        ),
        Code::Conflict,
        "a connection is unique per person, provider and login"
    );
    s.propose(
        &cx("g3"),
        &p,
        Provider::Fastmail,
        "linked@icloud.example",
        None,
        vec![],
    )
    .await
    .expect("another provider is another connection");
    assert_eq!(
        code(
            s.propose(
                &cx("g4"),
                &p,
                Provider::Caldav,
                "x",
                None,
                vec![cand(ours[2], "n1"), cand(ours[2], "n2")]
            )
            .await
        ),
        Code::Conflict,
        "unique (connection, ours)"
    );
    assert_eq!(
        code(
            s.propose(
                &cx("g5"),
                &p,
                Provider::Caldav,
                "x",
                None,
                vec![cand(ours[2], "phone")]
            )
            .await
        ),
        Code::Conflict,
        "unique theirs"
    );
    assert_eq!(
        code(
            s.propose(
                &cx("g6"),
                &p,
                Provider::Caldav,
                "x",
                None,
                vec![cand(theirs_q, "n3")]
            )
            .await
        ),
        Code::Invalid,
        "ours is the person's own"
    );

    // nothing runs before confirm
    assert_eq!(code(s.run(&cx("g7"), &conn.id).await), Code::Conflict);
    s.seed_plan(
        &conn.id,
        vec![
            plan(phone, "u1", Flow::In, Op::Add),
            plan(work, "u2", Flow::Out, Op::Add),
            plan(work, "u3", Flow::In, Op::Conflict),
        ],
    );
    let preview = s.confirm(&cx("g8"), &conn.id).await.expect("confirm");
    assert_eq!(preview.connection, conn.id);
    assert_eq!(
        preview.operations.len(),
        3,
        "the plan, per direction, with conflicts"
    );
    assert_eq!(
        state(s, &p, &conn.id).await,
        ConnectionState::Proposed,
        "a preview changes nothing"
    );
    assert!(
        s.activity(&p, None, 100)
            .await
            .expect("activity")
            .is_empty()
    );
    assert!(s.emitted().iter().all(|e| e.kind != "cal.sync.ran"));
    let rows = s.execute(&cx("g9"), &preview.id).await.expect("execute");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].op, Op::Conflict);
    assert!(rows.iter().all(|r| r.run == rows[0].run));
    let pairs = s.pairs(&p).await.expect("pairs");
    assert!(
        pairs
            .iter()
            .filter(|x| x.connection == conn.id)
            .all(|x| x.state == PairState::Live)
    );
    assert_eq!(s.activity(&p, None, 100).await.expect("activity"), rows);
    assert_eq!(
        s.activity(&p, Some(&rows[0].id), 100).await.expect("after"),
        rows[1..]
    );
    assert_eq!(
        code(
            s.activity(&p, Some(&ActivityId::mint().expect("mint")), 1)
                .await
        ),
        Code::NotFound
    );
    assert!(
        s.activity(&q, None, 100)
            .await
            .expect("activity")
            .is_empty()
    );
    assert_eq!(
        kinds(&s.emitted())
            .iter()
            .filter(|k| *k == "cal.sync.ran")
            .count(),
        1
    );
    assert_eq!(
        code(s.execute(&cx("g10"), &preview.id).await),
        Code::NotFound,
        "a preview executes once"
    );
    assert_eq!(code(s.confirm(&cx("g11"), &conn.id).await), Code::Conflict);

    // ticks: off, back on, declared pairs are locked
    let off = s
        .tick(&cx("g12"), &work, Direction::Off)
        .await
        .expect("tick");
    assert_eq!((off.state, off.origin), (PairState::Off, Origin::Ticked));
    s.seed_plan(&conn.id, vec![plan(work, "u4", Flow::Out, Op::Add)]);
    assert!(
        s.run(&cx("g13"), &conn.id).await.expect("run").is_empty(),
        "an off pair runs nothing"
    );
    let on = s
        .tick(&cx("g14"), &work, Direction::Both)
        .await
        .expect("tick");
    assert_eq!(on.state, PairState::Live);
    let decl = s.seed_declared(
        &conn.id,
        ours[2],
        them("declared"),
        Direction::Both,
        "the owner declared it",
    );
    assert_eq!(
        (decl.origin, decl.state),
        (Origin::Declared, PairState::Live)
    );
    assert_eq!(
        code(s.tick(&cx("g15"), &decl.id, Direction::Off).await),
        Code::NotAllowed,
        "a declared pair cannot be ticked"
    );
    assert_eq!(
        code(
            s.tick(&cx("g16"), &PairId::mint().expect("mint"), Direction::Off)
                .await
        ),
        Code::NotFound
    );

    // Stop removes nothing and stops all runs
    let event = s
        .create_event(
            &cx("g17"),
            &ours[0],
            NewEvent::simple("kept", timed(at(0, 10, 0), at(0, 11, 0))),
        )
        .await
        .expect("event");
    let calendars = s.calendars(&p).await.expect("calendars");
    let stopped = s.stop(&cx("g18"), &conn.id).await.expect("stop");
    assert_eq!(stopped.state, ConnectionState::Stopped);
    assert_eq!(s.calendars(&p).await.expect("calendars"), calendars);
    assert_eq!(
        s.event(&event.id).await.expect("event"),
        event,
        "stop removes nothing"
    );
    assert!(
        s.pairs(&p)
            .await
            .expect("pairs")
            .iter()
            .filter(|x| x.connection == conn.id)
            .all(|x| !matches!(x.state, PairState::Live | PairState::Held)),
        "a pair is live only under a live connection"
    );
    s.seed_plan(&conn.id, vec![plan(phone, "u5", Flow::In, Op::Add)]);
    assert_eq!(
        code(s.run(&cx("g19"), &conn.id).await),
        Code::Conflict,
        "stopped runs nothing"
    );
    assert_eq!(
        s.stop(&cx("g20"), &conn.id)
            .await
            .expect("stop again")
            .state,
        ConnectionState::Stopped
    );

    // resume goes through a preview
    let preview = s.resume(&cx("g21"), &conn.id).await.expect("resume");
    assert_eq!(preview.operations.len(), 1);
    assert_eq!(
        state(s, &p, &conn.id).await,
        ConnectionState::Stopped,
        "resume changes nothing before execute"
    );
    s.stop(&cx("g22"), &conn.id).await.expect("stop");
    assert_eq!(
        code(s.execute(&cx("g23"), &preview.id).await),
        Code::NotFound,
        "a stop voids the previews"
    );
    let preview = s.resume(&cx("g24"), &conn.id).await.expect("resume");
    s.execute(&cx("g25"), &preview.id).await.expect("execute");
    assert_eq!(state(s, &p, &conn.id).await, ConnectionState::Live);
    assert_eq!(code(s.resume(&cx("g26"), &conn.id).await), Code::Conflict);

    // STOP ALL stops every connection of the person, and only theirs
    let second = s
        .propose(
            &cx("g27"),
            &p,
            Provider::Caldav,
            "second",
            None,
            vec![cand(ours[3], "d1")],
        )
        .await
        .expect("propose");
    let preview = s.confirm(&cx("g28"), &second.id).await.expect("confirm");
    s.execute(&cx("g29"), &preview.id).await.expect("execute");
    let qc = s
        .propose(
            &cx("g30"),
            &q,
            Provider::Caldav,
            "q",
            None,
            vec![cand(theirs_q, "q1")],
        )
        .await
        .expect("propose");
    let preview = s.confirm(&cx("g31"), &qc.id).await.expect("confirm");
    s.execute(&cx("g32"), &preview.id).await.expect("execute");
    let all = s.stop_all(&cx("g33"), &p).await.expect("stop all");
    assert!(all.len() == 3 && all.iter().all(|c| c.state == ConnectionState::Stopped));
    assert!(
        s.connections(&p)
            .await
            .expect("connections")
            .iter()
            .all(|c| c.state == ConnectionState::Stopped)
    );
    assert_eq!(state(s, &q, &qc.id).await, ConnectionState::Live);

    // a removal beyond the limit holds the pair
    assert_eq!(s.limit(&p).await.expect("limit"), Limit { removals: 10 });
    s.set_limit(&cx("g34"), &p, Limit { removals: 1 })
        .await
        .expect("limit");
    assert_eq!(s.limit(&p).await.expect("limit").removals, 1);
    let preview = s.resume(&cx("g35"), &conn.id).await.expect("resume");
    s.execute(&cx("g36"), &preview.id).await.expect("execute");
    s.seed_plan(
        &conn.id,
        vec![
            plan(phone, "r1", Flow::In, Op::Remove),
            plan(phone, "r2", Flow::In, Op::Remove),
            plan(phone, "r3", Flow::Out, Op::Remove),
            plan(work, "a1", Flow::In, Op::Add),
        ],
    );
    let rows = s.run(&cx("g37"), &conn.id).await.expect("run");
    assert_eq!(rows.len(), 1, "the held pair executes nothing");
    assert_eq!(rows[0].pair, work);
    let held = s.pairs(&p).await.expect("pairs");
    assert_eq!(
        held.iter().find(|x| x.id == phone).expect("pair").state,
        PairState::Held
    );
    assert_eq!(
        held.iter().find(|x| x.id == work).expect("pair").state,
        PairState::Live
    );
    s.seed_plan(&conn.id, vec![plan(phone, "r4", Flow::Out, Op::Add)]);
    assert!(s.run(&cx("g38"), &conn.id).await.expect("run").is_empty());
    s.seed_plan(&conn.id, vec![plan(phone, "r1", Flow::In, Op::Remove)]);
    let preview = s
        .resume(&cx("g39"), &conn.id)
        .await
        .expect("a held pair resumes by preview");
    assert_eq!(preview.operations.len(), 1);
    s.execute(&cx("g40"), &preview.id).await.expect("execute");
    let held = s.pairs(&p).await.expect("pairs");
    assert_eq!(
        held.iter().find(|x| x.id == phone).expect("pair").state,
        PairState::Live
    );
}

fn sample(kind: &str) -> Envelope {
    let id = EnvelopeId::mint().expect("mint");
    Envelope {
        id,
        at: at(0, 0, 0),
        source: crate::convention::envelope::Source::new(
            kind.split('.').next().expect("family"),
            'e',
            None,
        ),
        kind: kind.into(),
        subject: AnyId::mint().expect("mint"),
        cause: Cause::Outside(External::new("test", "call", "sample").expect("external")),
        run: None,
        actor: Actor::rule("cal.e.test"),
        contract: 0,
        data: serde_json::json!({}),
    }
}

/// Journal (`j`) and outbox (`e`).
pub async fn journal<J: Journal + Outbox>(j: &J) {
    let a = sample("cal.test.happened");
    let b = sample("cal.test.happened");
    let before = j.read(None, usize::MAX).await.expect("read").len();
    j.publish(&a).await.expect("publish");
    j.append(&a).await.expect("the same envelope twice is fine");
    let mut other = a.clone();
    other.data = serde_json::json!({"other": true});
    assert_eq!(code(j.append(&other).await), Code::Conflict);
    j.append(&b).await.expect("append");
    let all = j.read(None, usize::MAX).await.expect("read");
    assert_eq!(all.len(), before + 2, "a repeated envelope is kept once");
    let after = j.read(Some(&a.id), 10).await.expect("read");
    assert_eq!(after.first().map(|e| e.id), Some(b.id), "append order");
}

/// Hooks (`h`): `accepted` is an envelope of a type the receiver accepts.
pub async fn intake<I: Intake>(i: &I, accepted: &Envelope) {
    assert!(
        i.accepts().contains(&accepted.kind),
        "the sample is of an accepted type"
    );
    assert_eq!(
        i.receive(accepted).await.expect("receive"),
        Receipt::Handled
    );
    assert_eq!(
        i.receive(accepted).await.expect("receive again"),
        Receipt::AlreadySeen,
        "each envelope id is handled once"
    );
    let stranger = sample("zzz.thing.happened");
    assert_eq!(
        i.receive(&stranger).await.expect("receive"),
        Receipt::Ignored
    );
    let mut broken = sample(&accepted.kind);
    broken.data = serde_json::json!([]);
    assert_eq!(code(i.receive(&broken).await), Code::Invalid);
}

/// Reminders (`n`).
pub async fn reminders<S: Reminders + CalendarStore + Seed>(s: &S) {
    let p = s.seed_member("reminded");
    let cal = s
        .create_calendar(&cx("n0"), &p, "work")
        .await
        .expect("calendar");
    let e = s
        .create_event(
            &cx("n1"),
            &cal.id,
            NewEvent::simple("call", timed(at(0, 10, 0), at(0, 11, 0))),
        )
        .await
        .expect("event");
    let new = NewReminder {
        event: e.id,
        trigger: Trigger::BeforeStart(15),
        to: Party::Person(p),
    };
    let r = s.add_reminder(&cx("n2"), new.clone()).await.expect("add");
    let gone = s
        .add_reminder(&cx("n3"), new.clone())
        .await
        .expect("add another");
    s.remove_reminder(&cx("n4"), &gone.id)
        .await
        .expect("remove");
    let mut lost = new;
    lost.event = CalendarEventId::mint().expect("mint");
    assert_eq!(code(s.add_reminder(&cx("n5"), lost).await), Code::NotFound);
    assert!(s.advance_to(at(0, 9, 44)).is_empty(), "not yet");
    let due = s.advance_to(at(0, 9, 45));
    assert_eq!(due.len(), 1, "one reminder fires; the removed one never");
    assert_eq!(due[0].kind, "cal.reminder.due");
    assert_eq!(due[0].subject, r.id.any());
    assert_eq!(due[0].cause, cx("n2").cause, "caused by what added it");
    assert!(
        s.advance_to(at(0, 12, 0)).is_empty(),
        "each reminder fires once"
    );
}

/// Plan (`p`).
pub async fn plan<P: Plan>(p: &P, declared: &P::Declaration) {
    p.apply(&cx("p1"), declared).await.expect("apply");
    assert!(
        p.drift(declared).await.expect("drift").is_empty(),
        "no drift after apply"
    );
    assert!(
        p.apply(&cx("p2"), declared)
            .await
            .expect("apply")
            .is_empty(),
        "a second apply changes nothing"
    );
}

/// Sharing (`s`).
pub async fn sharing<S: Sharing + CalendarStore + Seed>(s: &S) {
    let owner = s.seed_member("sharer");
    let friend = s.seed_member("friend");
    let cal = s
        .create_calendar(&cx("s0"), &owner, "shared")
        .await
        .expect("calendar");
    let g = |person: &PersonId, access| Share {
        calendar: cal.id,
        person: *person,
        access,
    };
    s.share(&cx("s1"), g(&friend, Access::Read))
        .await
        .expect("share");
    s.share(&cx("s2"), g(&friend, Access::Write))
        .await
        .expect("share again");
    assert_eq!(
        s.shares(&cal.id).await.expect("shares"),
        vec![g(&friend, Access::Write)]
    );
    assert_eq!(
        code(s.share(&cx("s3"), g(&owner, Access::Read)).await),
        Code::Invalid
    );
    s.unshare(&cx("s4"), &cal.id, &friend)
        .await
        .expect("unshare");
    assert_eq!(
        code(s.unshare(&cx("s5"), &cal.id, &friend).await),
        Code::NotFound
    );
    assert!(kinds(&s.emitted()).iter().any(|k| k == "cal.share.changed"));
}

/// Exchange (`x`): sends through the mail family.
pub async fn exchange<X: Exchange + CalendarStore + Seed>(x: &X) {
    let host = x.seed_member("organizer");
    let cal = x
        .create_calendar(&cx("x0"), &host, "work")
        .await
        .expect("calendar");
    let address =
        crate::convention::address::Address::parse("organizer@example.org").expect("address");
    let mut new = NewEvent::simple("meeting", timed(at(0, 10, 0), at(0, 11, 0)));
    new.organizer = Some(Participant {
        party: Party::Person(host),
        send_to: SendTo(address),
        kind: None,
        participation_status: ParticipationStatus::Accepted,
    });
    let e = x
        .create_event(&cx("x1"), &cal.id, new)
        .await
        .expect("event");
    let out = |to| Outgoing {
        method: Method::Request,
        event: e.id,
        to,
    };
    assert_eq!(code(x.send(&cx("x2"), out(vec![])).await), Code::Invalid);
    let inv = x
        .send(&cx("x3"), out(vec![guest("attendee@example.org")]))
        .await
        .expect("send");
    assert!(inv.carried_by.is_some(), "the carrying mail is recorded");
    let again = x
        .send(&cx("x3"), out(vec![guest("attendee@example.org")]))
        .await
        .expect("repeat");
    assert_eq!(again, inv, "the same key sends once");
    let mut changed = x.event(&e.id).await.expect("event");
    changed.title = "moved".into();
    x.update_event(&cx("x4"), changed).await.expect("update");
    x.send(&cx("x5"), out(vec![guest("attendee@example.org")]))
        .await
        .expect("a newer sequence");
    assert_eq!(x.history(&e.uid).await.expect("history").len(), 2);
    assert!(
        kinds(&x.emitted())
            .iter()
            .any(|k| k == "cal.invitation.sent")
    );
}

/// Zones (`z`).
pub async fn zones<Z: Zones>(z: &Z) {
    assert_eq!(z.offset(&Zone::utc(), at(0, 0, 0)).await.expect("utc"), 0);
    let mars = Zone::parse("Mars/Olympus_Mons").expect("well formed");
    assert_eq!(code(z.offset(&mars, at(0, 0, 0)).await), Code::NotFound);
}

/// Members (`u`).
pub async fn members<M: Members + Seed>(m: &M) {
    let p = m.seed_member("listed");
    assert!(
        m.members()
            .await
            .expect("members")
            .iter()
            .any(|x| x.person == p)
    );
}

/// Agent (`a`): `act_op` is an `act` operation the implementation offers
/// with `act_input`; `outside_op` a `send-outside` one with `outside_input`.
pub async fn agent<A: Agent>(
    a: &A,
    person: PersonId,
    act: (&str, serde_json::Value),
    outside: (&str, serde_json::Value),
) {
    let m = a.manifest().await.expect("manifest");
    m.check().expect("a well-formed manifest");
    let json = serde_json::to_value(&m).expect("json");
    assert!(json["tools"].is_array(), "an MCP tools/list result");
    let agent_cx = |key: &str| Context {
        actor: Actor::Agent {
            name: "contract".into(),
            for_person: person,
        },
        ..cx(key)
    };
    let grant = Grant {
        for_person: person,
        effects: vec![Effect::Read, Effect::Act],
        operations: None,
        until: None,
    };
    assert_eq!(
        code(
            a.call(&agent_cx("a1"), &grant, "cal.z.no_such", &act.1)
                .await
        ),
        Code::NotFound
    );
    let stranger = Grant {
        for_person: PersonId::mint().expect("mint"),
        ..grant.clone()
    };
    assert_eq!(
        code(a.call(&agent_cx("a2"), &stranger, act.0, &act.1).await),
        Code::NotAllowed,
        "an agent acts only for its grant's person"
    );
    let first = a
        .call(&agent_cx("a3"), &grant, act.0, &act.1)
        .await
        .expect("act");
    let again = a
        .call(&agent_cx("a3"), &grant, act.0, &act.1)
        .await
        .expect("repeat");
    assert_eq!(first, again, "the same key acts once");

    let preview = a
        .preview(&agent_cx("a4"), &grant, outside.0, &outside.1)
        .await
        .expect("preview");
    assert_eq!(preview.decision, "needs_approval");
    let refused = a.call(&agent_cx("a5"), &grant, outside.0, &outside.1).await;
    let Err(r) = refused else {
        panic!("send-outside without the grant must wait for approval")
    };
    assert_eq!(r.code, Code::NeedsApproval);
    let approval = r.approval.expect("an approval id");
    assert_eq!(
        code(a.decide(&agent_cx("a6"), &approval, true).await),
        Code::NotAllowed,
        "the agent cannot approve its own request"
    );
    let person_cx = Context {
        actor: Actor::Person(person),
        ..cx("a7")
    };
    a.decide(&person_cx, &approval, true)
        .await
        .expect("the person approves");
}

/// Checks (`c`).
pub async fn check<C: Check>(c: &C) {
    assert!(!c.name().is_empty());
    let _ = c.run().await;
}
