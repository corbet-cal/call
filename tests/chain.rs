//! A process across families, run from the family whose outcome it is.
//!
//! The paid, recorded consultation: a guest books a paid meeting type; the
//! booking slot asks the money family for payment; when the money family
//! reports the payment captured, the booking slot confirms, which asks the
//! studio family for a session; the exchange slot invites the guest through
//! the mail family; the notify slot reminds the guest through the mail
//! family; the studio records the meeting on its own.
//!
//! No workflow engine and no new abstraction: plain functions reacting to
//! envelopes. The foreign families are stand-ins that implement the
//! operations the calendar calls and emit their own envelopes. The whole
//! chain is printed as a tree from the envelopes' causes.

use call::Result;
use call::contract::{at, block_on};
use call::convention::address::Address;
use call::convention::agent::{Context, IdempotencyKey, Refusal};
use call::convention::envelope::{Actor, Cause, Envelope, EnvelopeId, RunId, Source};
use call::convention::external::External;
use call::convention::id::AnyId;
use call::convention::party::Party;
use call::id::{BookingId, PersonId};
use call::memory::Memory;
use call::noun::{BookingStatus, Lengths, MeetingType, Place, Trigger, WeeklyWindow, WorkingHours};
use call::slots::b::{
    BookingRequest, Bookings, PaymentRequest, Payments, PlaceGrant, PlaceProvider, PlaceRequest,
};
use call::slots::f::Availability;
use call::slots::h::{Intake, Receipt};
use call::slots::n::{NewReminder, Reminders};
use call::slots::u::Member;
use call::slots::x::{Exchange, Mail, MailSend, Outgoing};
use call::store::CalendarStore;
use call::time::{Instant, LocalTime, Weekday, Zone};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

/// What the foreign stand-ins share: the clock and the envelopes they
/// emitted (their outboxes, delivered by the test).
#[derive(Clone, Default)]
struct World {
    now: Arc<Mutex<i64>>,
    bus: Arc<Mutex<Vec<Envelope>>>,
}

impl World {
    fn now(&self) -> Instant {
        Instant::from_unix_ms(*self.now.lock().unwrap())
    }

    fn emit(
        &self,
        (family, slot, kind): (&str, char, &str),
        subject: AnyId,
        cause: Cause,
        run: Option<RunId>,
        actor: &str,
        data: serde_json::Value,
    ) -> Envelope {
        let e = Envelope {
            id: EnvelopeId::mint().unwrap(),
            at: self.now(),
            source: Source::new(family, slot, Some("standin")),
            kind: kind.into(),
            subject,
            cause,
            run,
            actor: Actor::rule(actor),
            contract: 0,
            data,
        };
        e.check().unwrap();
        self.bus.lock().unwrap().push(e.clone());
        e
    }
}

/// The studio family: opens a session for a booking; later holds and
/// records it.
#[derive(Clone)]
struct Studio {
    world: World,
    sessions: Arc<Mutex<BTreeMap<String, (PlaceGrant, Envelope)>>>,
}

impl PlaceProvider for Studio {
    async fn open_session(&self, cx: &Context, request: PlaceRequest) -> Result<PlaceGrant> {
        let mut s = self.sessions.lock().unwrap();
        if let Some((g, _)) = s.get(cx.key.as_str()) {
            return Ok(g.clone());
        }
        let session = AnyId::mint()?;
        let grant = PlaceGrant {
            session,
            link: format!("https://room.example/{session}"),
        };
        let e = self.world.emit(
            ("cst", 'm', "cst.session.scheduled"),
            session,
            cx.cause.clone(),
            cx.run,
            "cst.m.schedule",
            json!({ "session": session, "booking": request.booking,
                    "start": request.window.start(), "end": request.window.end() }),
        );
        s.insert(cx.key.as_str().to_owned(), (grant.clone(), e));
        Ok(grant)
    }
}

impl Studio {
    /// The meeting takes place and is recorded (the studio's own chain).
    fn hold(&self, session: AnyId) {
        let scheduled = {
            let s = self.sessions.lock().unwrap();
            s.values()
                .find(|(g, _)| g.session == session)
                .map(|(_, e)| e.clone())
                .expect("a scheduled session")
        };
        let started = self.world.emit(
            ("cst", 'm', "cst.session.started"),
            session,
            Cause::Event(scheduled.id),
            scheduled.run,
            "cst.m.run",
            json!({ "session": session }),
        );
        self.world.emit(
            ("cst", 'r', "cst.recording.completed"),
            AnyId::mint().unwrap(),
            Cause::Event(started.id),
            started.run,
            "cst.r.record",
            json!({ "session": session }),
        );
    }
}

/// The money family: asks for a payment; the guest pays at the provider.
struct Money {
    world: World,
    asked: Mutex<BTreeMap<String, (AnyId, BookingId, Envelope)>>,
}

impl Payments for Money {
    async fn request_payment(&self, cx: &Context, request: PaymentRequest) -> Result<AnyId> {
        let mut a = self.asked.lock().unwrap();
        if let Some((p, _, _)) = a.get(cx.key.as_str()) {
            return Ok(*p);
        }
        let payment = AnyId::mint()?;
        let e = self.world.emit(
            ("cfi", 'g', "cfi.payment.requested"),
            payment,
            cx.cause.clone(),
            cx.run,
            "cfi.g.request",
            json!({ "payment": payment, "booking": request.booking }),
        );
        a.insert(cx.key.as_str().to_owned(), (payment, request.booking, e));
        Ok(payment)
    }
}

impl Money {
    /// The provider reports the payment captured.
    fn capture(&self, payment: AnyId) -> Envelope {
        let (booking, requested) = {
            let a = self.asked.lock().unwrap();
            a.values()
                .find(|(p, _, _)| *p == payment)
                .map(|(_, b, e)| (*b, e.clone()))
                .expect("a requested payment")
        };
        self.world.emit(
            ("cfi", 'g', "cfi.payment.captured"),
            payment,
            Cause::Event(requested.id),
            requested.run,
            "cfi.g.capture",
            json!({ "payment": payment, "booking": booking }),
        )
    }
}

/// The mail family: sends a mail, answers its Message-Id.
#[derive(Clone)]
struct MailFamily {
    world: World,
    sent: Arc<Mutex<BTreeMap<String, (Mail, External)>>>,
}

impl MailSend for MailFamily {
    async fn send_mail(&self, cx: &Context, mail: Mail) -> Result<External> {
        let mut s = self.sent.lock().unwrap();
        if let Some((m, id)) = s.get(cx.key.as_str()) {
            return if *m == mail {
                Ok(id.clone())
            } else {
                Err(Refusal::conflict("key used for another mail"))
            };
        }
        let message = AnyId::mint()?;
        let id = External::new(
            "rfc5322",
            "message-id",
            &format!("<{message}@mail.example>"),
        )?;
        self.world.emit(
            ("cml", 'r', "cml.message.sent"),
            message,
            cx.cause.clone(),
            cx.run,
            "cml.r.send",
            json!({ "message": message, "messageId": id.value }),
        );
        s.insert(cx.key.as_str().to_owned(), (mail, id.clone()));
        Ok(id)
    }
}

/// The calendar family with the paid-booking process of slot b, the
/// invitation of slot x and the reminder of slot n.
struct Calendar {
    cal: Memory<Studio, MailFamily>,
    money: Arc<Money>,
    mail: MailFamily,
    seen: Mutex<HashSet<EnvelopeId>>,
}

fn booking_of(e: &Envelope) -> BookingId {
    serde_json::from_value(e.data["booking"].clone()).expect("a booking id in the data")
}

impl Calendar {
    /// Slot b's paid-booking rule: a requested booking of a paid type asks
    /// for payment.
    async fn on_booking_requested(&self, e: &Envelope) -> Result<()> {
        let b = self.cal.booking(&booking_of(e)).await?;
        let types = self.cal.meeting_types(&b.host).await?;
        let paid = types
            .iter()
            .any(|t: &MeetingType| t.id == b.meeting_type && t.needs_payment);
        if paid && b.status == BookingStatus::Requested {
            let cx = Context::reacting(Actor::rule("cal.b.paid"), e, "pay");
            let payer = b
                .guest
                .clone()
                .ok_or_else(|| Refusal::conflict("guest erased"))?;
            let payment = self
                .money
                .request_payment(
                    &cx,
                    PaymentRequest {
                        booking: b.id,
                        meeting_type: b.meeting_type,
                        payer,
                    },
                )
                .await?;
            self.cal.set_payment(&b.id, payment)?;
        }
        Ok(())
    }

    /// Slot x and n: a confirmed booking invites the guest and sets a
    /// reminder an hour before.
    async fn on_booking_confirmed(&self, e: &Envelope) -> Result<()> {
        let b = self.cal.booking(&booking_of(e)).await?;
        let (Some(event), Some(guest)) = (b.event, b.guest.clone()) else {
            return Ok(());
        };
        self.cal
            .send(
                &Context::reacting(Actor::rule("cal.x.invite"), e, "invite"),
                Outgoing {
                    method: call::noun::Method::Request,
                    event,
                    to: vec![guest.clone()],
                },
            )
            .await?;
        self.cal
            .add_reminder(
                &Context::reacting(Actor::rule("cal.n.remind"), e, "remind"),
                NewReminder {
                    event,
                    trigger: Trigger::BeforeStart(60),
                    to: guest,
                },
            )
            .await?;
        Ok(())
    }

    /// Slot n: a due reminder is delivered by the mail family.
    async fn on_reminder_due(&self, e: &Envelope) -> Result<()> {
        let cx = Context::reacting(Actor::rule("cal.n.remind"), e, "deliver");
        let event = serde_json::from_value(e.data["event"].clone()).expect("event id");
        let ev = self.cal.event(&event).await?;
        let to: Vec<Party> = ev.participants.iter().map(|p| p.party.clone()).collect();
        self.mail
            .send_mail(
                &cx,
                Mail {
                    to,
                    subject: format!("Reminder: {}", ev.title),
                    text: "Your meeting starts in an hour.".into(),
                    calendar: None,
                },
            )
            .await?;
        Ok(())
    }

    /// The calendar's own reactions to its own envelopes.
    async fn react_own(&self, e: &Envelope) -> Result<()> {
        match e.kind.as_str() {
            "cal.booking.requested" => self.on_booking_requested(e).await,
            "cal.booking.confirmed" => self.on_booking_confirmed(e).await,
            "cal.reminder.due" => self.on_reminder_due(e).await,
            _ => Ok(()),
        }
    }
}

/// Slot h: the other families' envelopes the calendar reacts to.
impl Intake for Calendar {
    fn accepts(&self) -> Vec<String> {
        vec!["cfi.payment.captured".into()]
    }

    async fn receive(&self, e: &Envelope) -> Result<Receipt> {
        e.check()?;
        if !self.accepts().contains(&e.kind) {
            return Ok(Receipt::Ignored);
        }
        if !self.seen.lock().unwrap().insert(e.id) {
            return Ok(Receipt::AlreadySeen);
        }
        // a captured payment confirms the booking it was asked for
        let cx = Context::reacting(Actor::rule("cal.b.paid"), e, "confirm");
        self.cal.confirm(&cx, &booking_of(e)).await?;
        Ok(Receipt::Handled)
    }
}

/// Delivers every envelope not yet delivered, until none is left.
fn pump(c: &Calendar, world: &World, delivered: &mut HashSet<EnvelopeId>) {
    loop {
        let mut all = c.cal.envelopes();
        all.extend(world.bus.lock().unwrap().iter().cloned());
        let fresh: Vec<Envelope> = all
            .into_iter()
            .filter(|e| !delivered.contains(&e.id))
            .collect();
        if fresh.is_empty() {
            return;
        }
        for e in fresh {
            delivered.insert(e.id);
            if e.family() == "cal" {
                block_on(c.react_own(&e)).unwrap();
            } else {
                block_on(c.receive(&e)).unwrap();
            }
        }
    }
}

fn tree(envelopes: &[Envelope]) -> String {
    let mut children: BTreeMap<EnvelopeId, Vec<&Envelope>> = BTreeMap::new();
    let mut roots = Vec::new();
    for e in envelopes {
        match &e.cause {
            Cause::Event(c) => children.entry(*c).or_default().push(e),
            Cause::Outside(_) => roots.push(e),
        }
    }
    fn walk(
        e: &Envelope,
        prefix: &str,
        last: bool,
        top: bool,
        children: &BTreeMap<EnvelopeId, Vec<&Envelope>>,
        out: &mut String,
    ) {
        let (branch, next) = match (top, last) {
            (true, _) => ("", String::new()),
            (false, true) => ("└─ ", format!("{prefix}   ")),
            (false, false) => ("├─ ", format!("{prefix}│  ")),
        };
        let origin = match &e.cause {
            Cause::Outside(x) => format!("  <- outside {}/{}", x.system, x.kind),
            Cause::Event(_) => String::new(),
        };
        out.push_str(&format!(
            "{prefix}{branch}{}  [{}/{}, {}]{origin}\n",
            e.kind,
            e.source.family,
            e.source.slot,
            e.actor.text().split('/').next().unwrap_or("?").to_owned()
                + match &e.actor {
                    Actor::Rule(r) => format!(" {r}"),
                    _ => String::new(),
                }
                .as_str()
        ));
        let kids = children.get(&e.id).cloned().unwrap_or_default();
        for (i, k) in kids.iter().enumerate() {
            walk(k, &next, i + 1 == kids.len(), false, children, out);
        }
    }
    let mut out = String::new();
    for r in roots {
        walk(r, "", true, true, &children, &mut out);
    }
    out
}

#[test]
fn paid_recorded_consultation() {
    let world = World::default();
    *world.now.lock().unwrap() = at(0, 8, 0).unix_ms();
    let studio = Studio {
        world: world.clone(),
        sessions: Arc::default(),
    };
    let mail = MailFamily {
        world: world.clone(),
        sent: Arc::default(),
    };
    let money = Arc::new(Money {
        world: world.clone(),
        asked: Mutex::default(),
    });
    let c = Calendar {
        cal: Memory::with(studio.clone(), mail.clone()),
        money: money.clone(),
        mail: mail.clone(),
        seen: Mutex::default(),
    };
    c.cal.advance_to(at(0, 8, 0)).unwrap();

    // setup: the host is a member with office hours and a paid meeting type
    let host = PersonId::mint().unwrap();
    c.cal.add_member(Member {
        person: host,
        account: External::new("directory", "user", "host").unwrap(),
        address: Address::parse("host@example.org").unwrap(),
    });
    let setup = call::contract::cx("setup");
    let cal = block_on(c.cal.create_calendar(&setup, &host, "consultations")).unwrap();
    block_on(c.cal.set_working_hours(
        &call::contract::cx("hours"),
        WorkingHours {
            owner: host,
            time_zone: Zone::utc(),
            weekly: vec![WeeklyWindow {
                day: Weekday::Mo,
                from: LocalTime::new(9, 0).unwrap(),
                to: LocalTime::new(17, 0).unwrap(),
            }],
            overrides: vec![],
        },
    ))
    .unwrap();
    let ty = c
        .cal
        .add_meeting_type(MeetingType {
            id: call::id::MeetingTypeId::mint().unwrap(),
            owner: host,
            title: "Paid consultation".into(),
            lengths: Lengths::single(60).unwrap(),
            place: Place::Generated,
            needs_approval: false,
            needs_payment: true,
            calendar: cal.id,
        })
        .unwrap();
    let setup_count = c.cal.envelopes().len();

    // 1. a guest books on the web page: the outside stimulus starts the run
    let guest = Party::Unresolved {
        address: Address::parse("guest@example.org").unwrap(),
        name: Some("Guest Name".into()),
    };
    let web = External::new("web", "request", "req-1").unwrap();
    let run = RunId::mint().unwrap();
    let start = Context {
        actor: Actor::Outside(External::new("web", "visitor", "v-1").unwrap()),
        cause: Cause::Outside(web),
        run: Some(run),
        key: IdempotencyKey::new("req-1").unwrap(),
    };
    let booking = block_on(c.cal.book(
        &start,
        BookingRequest {
            meeting_type: ty.id,
            guest: guest.clone(),
            start: at(0, 10, 0),
            booked_in_zone: Zone::parse("Etc/GMT-1").unwrap(),
            length_minutes: None,
            offer: None,
        },
    ))
    .unwrap();
    assert_eq!(
        booking.status,
        BookingStatus::Requested,
        "a paid type waits"
    );
    let mut delivered: HashSet<EnvelopeId> = c.cal.envelopes()[..setup_count]
        .iter()
        .map(|e| e.id)
        .collect();
    pump(&c, &world, &mut delivered);

    // 2. the guest pays at the provider
    let payment = block_on(c.cal.booking(&booking.id))
        .unwrap()
        .payment
        .expect("payment asked");
    let captured = money.capture(payment);
    pump(&c, &world, &mut delivered);
    assert_eq!(
        block_on(c.receive(&captured)).unwrap(),
        Receipt::AlreadySeen,
        "a second delivery acts nothing"
    );

    let b = block_on(c.cal.booking(&booking.id)).unwrap();
    assert_eq!(b.status, BookingStatus::Confirmed);
    let Place::Session { session, .. } = b.place else {
        panic!("the studio's session is the place")
    };
    let inv = block_on(
        c.cal
            .history(&block_on(c.cal.event(&b.event.unwrap())).unwrap().uid),
    )
    .unwrap();
    assert!(
        inv[0].carried_by.is_some(),
        "the invitation records its mail"
    );

    // 3. an hour before, the reminder fires
    *world.now.lock().unwrap() = at(0, 9, 0).unix_ms();
    c.cal.advance_to(at(0, 9, 0)).unwrap();
    pump(&c, &world, &mut delivered);

    // 4. the meeting is held and recorded (the studio's own chain)
    *world.now.lock().unwrap() = at(0, 11, 0).unix_ms();
    studio.hold(session);
    pump(&c, &world, &mut delivered);

    // the chain
    let mut chain: Vec<Envelope> = c.cal.envelopes()[setup_count..].to_vec();
    chain.extend(world.bus.lock().unwrap().iter().cloned());
    chain.sort_by_key(|e| e.at);
    let printed = tree(&chain);
    println!("{printed}");

    let roots = chain
        .iter()
        .filter(|e| matches!(e.cause, Cause::Outside(_)))
        .count();
    assert_eq!(roots, 1, "one outside stimulus starts the whole chain");
    assert!(
        chain.iter().all(|e| e.run == Some(run)),
        "every envelope carries the run"
    );
    let ids: HashSet<EnvelopeId> = chain.iter().map(|e| e.id).collect();
    for e in &chain {
        e.check().unwrap();
        if let Cause::Event(c) = &e.cause {
            assert!(ids.contains(c), "{} names a cause in the chain", e.kind);
        }
        let text = serde_json::to_string(e).unwrap();
        let back: Envelope = serde_json::from_str(&text).unwrap();
        assert_eq!(&back, e, "CloudEvents JSON round trip");
        if e.family() == "cal" {
            assert!(
                !text.contains("guest@example.org") && !text.contains("Guest Name"),
                "{} carries no personal field",
                e.kind
            );
        }
    }
    for want in [
        "cal.booking.requested",
        "cfi.payment.requested",
        "cfi.payment.captured",
        "cst.session.scheduled",
        "cal.calendar_event.created",
        "cal.booking.confirmed",
        "cml.message.sent",
        "cal.invitation.sent",
        "cal.reminder.due",
        "cst.session.started",
        "cst.recording.completed",
    ] {
        assert!(printed.contains(want), "the chain holds {want}");
    }
    assert_eq!(
        chain
            .iter()
            .filter(|e| e.kind == "cml.message.sent")
            .count(),
        2,
        "two mails: the invitation and the reminder"
    );
}
