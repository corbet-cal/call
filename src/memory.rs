//! The in-memory stand-in: one value that implements the decided
//! interfaces of the family, FOR TESTS ONLY. It is never deployed: a slot
//! that real data passes through needs a durable implementation.
//!
//! It keeps everything behind one lock and never holds the lock across a
//! call to another family. It knows the rules of only these zones: `UTC`,
//! `Etc/UTC`, `Etc/GMT` and `Etc/GMT+N` / `Etc/GMT-N` (fixed offsets, IANA
//! sign convention: `Etc/GMT-1` is one hour EAST of UTC). Another zone is
//! `unavailable` where rules are needed.
//!
//! Other families are type parameters: a [`PlaceProvider`] (the studio)
//! and a [`MailSend`] (mail). The defaults, [`StandinPlaces`] and
//! [`StandinMail`], answer without emitting anything.

use crate::change::{BookingState, Change};
use crate::contract::Seed;
use crate::convention::agent::{
    Approval, ApprovalId, Context, Decision, Effect, Grant, Manifest, OperationSpec, Preview,
    Refusal,
};
use crate::convention::envelope::{Actor, Cause, Envelope};
use crate::convention::external::External;
use crate::convention::id::AnyId;
use crate::convention::party::Party;
use crate::id::*;
use crate::noun::*;
use crate::slots::a::Agent;
use crate::slots::b::{BookingRequest, Bookings, PlaceGrant, PlaceProvider, PlaceRequest};
use crate::slots::c::{Check, Outcome};
use crate::slots::e::Outbox;
use crate::slots::f::Availability;
use crate::slots::g::{
    Activity, Candidate, Connection, ConnectionState, Direction, Flow, Gateway, Limit, Op, Origin,
    Pair, PairState, Planned, Preview as SyncPreview, Provider,
};
use crate::slots::j::Journal;
use crate::slots::k::{Credential, Keys};
use crate::slots::n::{NewReminder, Reminders};
use crate::slots::p::{Drift, Plan};
use crate::slots::s::Sharing;
use crate::slots::u::{Member, Members};
use crate::slots::x::{Exchange, Mail, MailSend, Outgoing};
use crate::slots::z::Zones;
use crate::store::{CalendarStore, Erasure, PersonalData};
use crate::time::{Date, Instant, Span, Weekday, When, Zone, merge};
use crate::{CONTRACT_MAJOR, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

const DAY: i64 = 86_400_000;
const ADAPTER: Option<&str> = Some("standin");

fn nf<T>(what: &str, id: impl std::fmt::Display) -> Result<T> {
    Err(Refusal::not_found(format!("{what} {id}")))
}

/// Seconds east of UTC for the zones the stand-in knows.
fn fixed_offset(zone: &Zone) -> Option<i32> {
    match zone.as_str() {
        "UTC" | "Etc/UTC" | "Etc/GMT" => Some(0),
        z => {
            let rest = z.strip_prefix("Etc/GMT")?;
            let (sign, n) = rest.split_at(1);
            let hours: i32 = n.parse().ok().filter(|h| (0..=14).contains(h))?;
            match sign {
                "+" => Some(-hours * 3600),
                "-" => Some(hours * 3600),
                _ => None,
            }
        }
    }
}

fn offset_ms(zone: &Zone) -> Result<i64> {
    fixed_offset(zone)
        .map(|s| i64::from(s) * 1000)
        .ok_or_else(|| Refusal::unavailable(format!("stand-in has no rules for zone {zone}")))
}

fn intersect(a: &[Span], b: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    for x in a {
        for y in b {
            if let Ok(span) = Span::new(x.start().max(y.start()), x.end().min(y.end())) {
                out.push(span);
            }
        }
    }
    merge(out)
}

fn subtract(avail: &[Span], busy: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    for a in avail {
        let mut cur = a.start();
        for b in busy.iter().filter(|b| b.overlaps(*a)) {
            if let Ok(s) = Span::new(cur, b.start()) {
                out.push(s);
            }
            cur = cur.max(b.end());
        }
        if let Ok(s) = Span::new(cur, a.end()) {
            out.push(s);
        }
    }
    out
}

fn same_party(p: &Party, whom: &Party) -> bool {
    match (p, whom) {
        (Party::Person(a), Party::Person(b)) => a == b,
        (Party::Unresolved { address: a, .. }, Party::Unresolved { address: b, .. }) => a == b,
        _ => false,
    }
}

/// An iCalendar object for an iMIP mail (stand-in only; the real one comes
/// from the calendar server).
fn ics(method: Method, e: &CalendarEvent, to: &[crate::convention::address::Address]) -> String {
    let basic = |i: Instant| {
        let s = i.to_string();
        format!("{}Z", s[..19].replace(['-', ':'], ""))
    };
    let span = e.when.span(0);
    let method = serde_json::to_value(method).unwrap_or_default();
    let mut out = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//call//standin//EN\r\nMETHOD:{}\r\nBEGIN:VEVENT\r\nUID:{}\r\nSEQUENCE:{}\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:{}\r\n",
        method.as_str().unwrap_or("request").to_uppercase(),
        e.uid,
        e.sequence,
        basic(span.start()),
        basic(span.end()),
        e.title
    );
    if let Some(o) = &e.organizer {
        out += &format!("ORGANIZER:{}\r\n", o.send_to.0.uri());
    }
    for a in to {
        out += &format!("ATTENDEE:{}\r\n", a.uri());
    }
    out + "END:VEVENT\r\nEND:VCALENDAR\r\n"
}

struct Pending {
    reminder: Reminder,
    cause: Cause,
    run: Option<RunId>,
    fired: bool,
}

#[derive(Default)]
struct Inner {
    now: i64,
    members: Vec<Member>,
    calendars: BTreeMap<CalendarId, Calendar>,
    events: BTreeMap<CalendarEventId, CalendarEvent>,
    hours: BTreeMap<PersonId, WorkingHours>,
    types: BTreeMap<MeetingTypeId, MeetingType>,
    offers: BTreeMap<OfferId, Offer>,
    bookings: BTreeMap<BookingId, Booking>,
    reminders: BTreeMap<ReminderId, Pending>,
    shares: Vec<Share>,
    connections: BTreeMap<ConnectionId, Connection>,
    pairs: BTreeMap<PairId, Pair>,
    sync_previews: BTreeMap<PreviewId, SyncPreview>,
    /// What the engine would do next, per connection (seeded by tests).
    plans: BTreeMap<ConnectionId, Vec<Planned>>,
    activity: Vec<Activity>,
    limits: BTreeMap<PersonId, Limit>,
    sent: Vec<Invitation>,
    credentials: BTreeMap<PersonId, Vec<Credential>>,
    approvals: BTreeMap<ApprovalId, Approval>,
    journal: Vec<Envelope>,
    /// (operation, idempotency key) -> (input as JSON text, output)
    keys: BTreeMap<(String, String), (String, Value)>,
}

impl Inner {
    fn now(&self) -> Instant {
        Instant::from_unix_ms(self.now)
    }

    fn emit(&mut self, cx: &Context, change: Change) -> Result<Envelope> {
        let e = change.envelope(cx, self.now(), ADAPTER)?;
        self.journal.push(e.clone());
        Ok(e)
    }

    fn replay<T: DeserializeOwned>(
        &self,
        op: &str,
        cx: &Context,
        input: &impl Serialize,
    ) -> Result<Option<T>> {
        let input = serde_json::to_string(input).expect("plain data");
        match self.keys.get(&(op.to_owned(), cx.key.as_str().to_owned())) {
            Some((seen, out)) if *seen == input => serde_json::from_value(out.clone())
                .map(Some)
                .map_err(|e| Refusal::unavailable(format!("stored answer: {e}"))),
            Some(_) => Err(Refusal::conflict(format!(
                "idempotency key {} was used for other input",
                cx.key.as_str()
            ))),
            None => Ok(None),
        }
    }

    fn remember(&mut self, op: &str, cx: &Context, input: &impl Serialize, out: &impl Serialize) {
        self.keys.insert(
            (op.to_owned(), cx.key.as_str().to_owned()),
            (
                serde_json::to_string(input).expect("plain data"),
                serde_json::to_value(out).expect("plain data"),
            ),
        );
    }

    fn event_span(&self, e: &CalendarEvent) -> Span {
        e.when.span(offset_ms(e.when.zone()).unwrap_or(0))
    }

    fn busy(&self, person: &PersonId, window: Span, skip: Option<&BookingId>) -> Vec<Span> {
        let skip_event = skip
            .and_then(|b| self.bookings.get(b))
            .and_then(|b| b.event);
        let mut spans: Vec<Span> = self
            .events
            .values()
            .filter(|e| {
                self.calendars.get(&e.calendar).map(|c| &c.owner) == Some(person)
                    && e.free_busy_status == FreeBusyStatus::Busy
                    && e.status != EventStatus::Cancelled
                    && Some(e.id) != skip_event
            })
            .map(|e| self.event_span(e))
            .collect();
        spans.extend(
            self.bookings
                .values()
                .filter(|b| &b.host == person && b.status.holds_time() && Some(&b.id) != skip)
                .map(Booking::span),
        );
        intersect(&merge(spans), &[window])
    }

    fn hours_spans(&self, person: &PersonId, window: Span) -> Result<Vec<Span>> {
        let Some(h) = self.hours.get(person) else {
            return nf("working hours of", person);
        };
        let off = offset_ms(&h.time_zone)?;
        let first = (window.start().unix_ms() + off).div_euclid(DAY) - 1;
        let last = (window.end().unix_ms() + off).div_euclid(DAY) + 1;
        let mut out = Vec::new();
        for day in first..=last {
            let date = Date::from_days_since_epoch(day);
            let windows: Vec<DayWindow> = match h.overrides.iter().find(|o| o.date == date) {
                Some(o) => o.windows.clone(),
                None => h
                    .weekly
                    .iter()
                    .filter(|w| w.day == Weekday::of(date))
                    .map(|w| DayWindow {
                        from: w.from,
                        to: w.to,
                    })
                    .collect(),
            };
            for w in windows {
                let base = day * DAY - off;
                let s = Instant::from_unix_ms(base + i64::from(w.from.minutes()) * 60_000);
                let e = Instant::from_unix_ms(base + i64::from(w.to.minutes()) * 60_000);
                if let Ok(span) = Span::new(s, e) {
                    out.push(span);
                }
            }
        }
        Ok(intersect(&merge(out), &[window]))
    }

    fn free(&self, person: &PersonId, window: Span, skip: Option<&BookingId>) -> Result<Vec<Span>> {
        Ok(subtract(
            &self.hours_spans(person, window)?,
            &self.busy(person, window, skip),
        ))
    }

    fn is_free(&self, person: &PersonId, span: Span, skip: Option<&BookingId>) -> Result<bool> {
        Ok(self
            .free(person, span, skip)?
            .iter()
            .any(|f| f.contains(span)))
    }

    fn find_time(&self, people: &[PersonId], window: Span, minutes: u32) -> Result<Vec<Span>> {
        if minutes == 0 {
            return Err(Refusal::invalid("a length is at least one minute"));
        }
        let mut common = vec![window];
        for p in people {
            common = intersect(&common, &self.free(p, window, None)?);
        }
        let len = i64::from(minutes);
        let mut out = Vec::new();
        for span in common {
            let mut s = span.start();
            while s.plus_minutes(len) <= span.end() {
                out.push(Span::new(s, s.plus_minutes(len))?);
                s = s.plus_minutes(len);
            }
        }
        Ok(out)
    }

    fn create_event(
        &mut self,
        cx: &Context,
        calendar: &CalendarId,
        new: NewEvent,
    ) -> Result<CalendarEvent> {
        if !self.calendars.contains_key(calendar) {
            return nf("calendar", calendar);
        }
        let id = CalendarEventId::mint()?;
        let uid = new.uid.unwrap_or_else(|| format!("{id}@standin.invalid"));
        if uid.is_empty() {
            return Err(Refusal::invalid("empty uid"));
        }
        if self
            .events
            .values()
            .any(|e| &e.calendar == calendar && e.uid == uid)
        {
            return Err(Refusal::conflict(format!("uid {uid} exists in {calendar}")));
        }
        let event = CalendarEvent {
            id,
            calendar: *calendar,
            uid,
            sequence: 0,
            title: new.title,
            when: new.when,
            location: new.location,
            description: new.description,
            status: new.status,
            free_busy_status: new.free_busy_status,
            organizer: new.organizer,
            participants: new.participants,
            recurrence_rules: new.recurrence_rules,
        };
        self.events.insert(id, event.clone());
        self.emit(cx, Change::EventCreated(event.clone()))?;
        Ok(event)
    }

    fn update_event(&mut self, cx: &Context, mut event: CalendarEvent) -> Result<CalendarEvent> {
        let Some(old) = self.events.get(&event.id) else {
            return nf("event", event.id);
        };
        if old.calendar != event.calendar || old.uid != event.uid {
            return Err(Refusal::invalid("calendar and uid of an event are fixed"));
        }
        if old.sequence != event.sequence {
            return Err(Refusal::conflict(format!(
                "event {} changed meanwhile (sequence {} is not {})",
                event.id, event.sequence, old.sequence
            )));
        }
        event.sequence += 1;
        self.events.insert(event.id, event.clone());
        self.emit(cx, Change::EventUpdated(event.clone()))?;
        Ok(event)
    }

    fn member_address(&self, person: &PersonId) -> Option<crate::convention::address::Address> {
        self.members
            .iter()
            .find(|m| &m.person == person)
            .map(|m| m.address.clone())
    }

    /// The moves of a booking that becomes confirmed: its place, its event.
    fn confirm(
        &mut self,
        cx: &Context,
        mut b: Booking,
        place: Option<PlaceGrant>,
    ) -> Result<Booking> {
        let Some(ty) = self.types.get(&b.meeting_type).cloned() else {
            return nf("meeting type", b.meeting_type);
        };
        if let Some(p) = place {
            b.place = Place::Session {
                session: p.session,
                link: p.link,
            };
        }
        if b.place == Place::Generated {
            return Err(Refusal::unavailable("no place provider answered"));
        }
        let span = b.span();
        let mut new = NewEvent::simple(
            &ty.title,
            When::timed(span.start(), span.end(), b.booked_in_zone.clone())?,
        );
        new.location = match &b.place {
            Place::Address(s) | Place::Link(s) | Place::Session { link: s, .. } => Some(s.clone()),
            Place::Unset | Place::Generated => None,
        };
        new.organizer = self.member_address(&b.host).map(|a| Participant {
            party: Party::Person(b.host),
            send_to: SendTo(a),
            kind: Some(ParticipantKind::Individual),
            participation_status: ParticipationStatus::Accepted,
        });
        if let Some(Party::Unresolved { address, .. }) = &b.guest {
            new.participants.push(Participant {
                party: b.guest.clone().expect("guest present"),
                send_to: SendTo(address.clone()),
                kind: Some(ParticipantKind::Individual),
                participation_status: ParticipationStatus::Accepted,
            });
        }
        let event = self.create_event(cx, &ty.calendar, new)?;
        b.event = Some(event.id);
        b.status = BookingStatus::Confirmed;
        self.bookings.insert(b.id, b.clone());
        self.emit(cx, Change::BookingConfirmed(BookingState::of(&b)))?;
        Ok(b)
    }

    fn booking_in(&self, id: &BookingId, allowed: &[BookingStatus]) -> Result<Booking> {
        let Some(b) = self.bookings.get(id) else {
            return nf("booking", id);
        };
        if allowed.contains(&b.status) {
            Ok(b.clone())
        } else {
            Err(Refusal::conflict(format!("booking {id} is {:?}", b.status)))
        }
    }
}

/// The default place provider: a link per booking, nothing emitted.
#[derive(Default)]
pub struct StandinPlaces;

impl PlaceProvider for StandinPlaces {
    async fn open_session(&self, cx: &Context, request: PlaceRequest) -> Result<PlaceGrant> {
        let _ = cx;
        let session = AnyId::mint()?;
        Ok(PlaceGrant {
            session,
            link: format!("https://standin.invalid/session/{}", request.booking),
        })
    }
}

/// The default mail sender: remembers the mails, nothing emitted.
#[derive(Default)]
pub struct StandinMail {
    sent: Mutex<BTreeMap<String, (Mail, External)>>,
}

impl StandinMail {
    pub fn sent(&self) -> Vec<Mail> {
        let s = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        s.values().map(|(m, _)| m.clone()).collect()
    }
}

impl MailSend for StandinMail {
    async fn send_mail(&self, cx: &Context, mail: Mail) -> Result<External> {
        let mut s = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((m, id)) = s.get(cx.key.as_str()) {
            return if *m == mail {
                Ok(id.clone())
            } else {
                Err(Refusal::conflict("idempotency key used for another mail"))
            };
        }
        let id = External::new(
            "rfc5322",
            "message-id",
            &format!("<{}@standin.invalid>", AnyId::mint()?),
        )?;
        s.insert(cx.key.as_str().to_owned(), (mail, id.clone()));
        Ok(id)
    }
}

/// The stand-in.
pub struct Memory<P = StandinPlaces, M = StandinMail> {
    inner: Mutex<Inner>,
    places: P,
    mail: M,
}

impl Default for Memory {
    fn default() -> Self {
        Memory::with(StandinPlaces, StandinMail::default())
    }
}

impl Memory {
    pub fn new() -> Self {
        Self::default()
    }
}

impl<P: PlaceProvider, M: MailSend> Memory<P, M> {
    /// A stand-in that calls these implementations of other families.
    pub fn with(places: P, mail: M) -> Self {
        Memory {
            inner: Mutex::new(Inner::default()),
            places,
            mail,
        }
    }

    pub fn places(&self) -> &P {
        &self.places
    }

    pub fn mail(&self) -> &M {
        &self.mail
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets the stand-in's clock; reminders due up to it fire, in order,
    /// each once.
    pub fn advance_to(&self, now: Instant) -> Result<Vec<Envelope>> {
        let mut i = self.lock();
        i.now = now.unix_ms();
        let mut due: Vec<(Instant, ReminderId)> = Vec::new();
        for (id, p) in &i.reminders {
            if p.fired {
                continue;
            }
            let at = match p.reminder.trigger {
                Trigger::At(t) => t,
                Trigger::BeforeStart(m) => match i.events.get(&p.reminder.event) {
                    Some(e) => i.event_span(e).start().plus_minutes(-i64::from(m)),
                    None => continue,
                },
            };
            if at <= now {
                due.push((at, *id));
            }
        }
        due.sort();
        let mut out = Vec::new();
        for (at, id) in due {
            let p = i.reminders.get_mut(&id).expect("listed");
            p.fired = true;
            let (cause, run, event) = (p.cause.clone(), p.run, p.reminder.event);
            let e = Change::ReminderDue {
                reminder: id,
                event,
                at,
            }
            .envelope_with(Actor::rule("cal.n.remind"), cause, run, now, ADAPTER)?;
            i.journal.push(e.clone());
            out.push(e);
        }
        Ok(out)
    }

    /// Adds one of our members (slot `u` reads the directory in a real
    /// system).
    pub fn add_member(&self, member: Member) {
        self.lock().members.push(member);
    }

    /// Adds a meeting type (slot `p` applies them from a declaration in a
    /// real system).
    pub fn add_meeting_type(&self, ty: MeetingType) -> Result<MeetingType> {
        let mut i = self.lock();
        if i.calendars.get(&ty.calendar).map(|c| &c.owner) != Some(&ty.owner) {
            return Err(Refusal::invalid(
                "a meeting type writes into its owner's calendar",
            ));
        }
        i.types.insert(ty.id, ty.clone());
        Ok(ty)
    }

    /// Records a credential state (slot `k` reads it).
    pub fn set_credentials(&self, owner: &PersonId, credentials: Vec<Credential>) {
        self.lock().credentials.insert(*owner, credentials);
    }

    /// Every envelope emitted so far, in order.
    pub fn envelopes(&self) -> Vec<Envelope> {
        self.lock().journal.clone()
    }

    fn manifest_now(&self) -> Manifest {
        let span = json!({"type": "object", "required": ["start", "end"],
            "properties": {"start": {"type": "string", "format": "date-time"},
                           "end": {"type": "string", "format": "date-time"}}});
        Manifest {
            family: "cal".into(),
            contract: CONTRACT_MAJOR,
            operations: vec![
                OperationSpec {
                    name: "cal.f.find_time".into(),
                    summary: "Common free times of members in a window.".into(),
                    effect: Effect::Read,
                    destructive: false,
                    input: json!({"type": "object", "required": ["people", "window", "lengthMinutes"],
                        "properties": {"people": {"type": "array", "items": {"type": "string", "format": "uuid"}},
                                       "window": span, "lengthMinutes": {"type": "integer", "minimum": 1}}}),
                    output: json!({"type": "object", "properties": {"times": {"type": "array", "items": span}}}),
                },
                OperationSpec {
                    name: "cal.b.offer".into(),
                    summary: "A personal booking link for a party.".into(),
                    effect: Effect::Act,
                    destructive: false,
                    input: json!({"type": "object", "required": ["meetingType", "party", "expires"],
                        "properties": {"meetingType": {"type": "string", "format": "uuid"},
                                       "party": {"type": "object"},
                                       "expires": {"type": "string", "format": "date-time"}}}),
                    output: json!({"type": "object"}),
                },
                OperationSpec {
                    name: "cal.b.cancel".into(),
                    summary: "Cancels a booking; the guest is told.".into(),
                    effect: Effect::SendOutside,
                    destructive: true,
                    input: json!({"type": "object", "required": ["booking"],
                        "properties": {"booking": {"type": "string", "format": "uuid"}}}),
                    output: json!({"type": "object"}),
                },
            ],
        }
    }

    async fn run_operation(&self, cx: &Context, op: &str, input: &Value) -> Result<Value> {
        let field = |k: &str| {
            input
                .get(k)
                .cloned()
                .ok_or_else(|| Refusal::invalid(format!("input lacks {k}")))
        };
        let bad = |e: serde_json::Error| Refusal::invalid(format!("input: {e}"));
        match op {
            "cal.f.find_time" => {
                let people: Vec<PersonId> =
                    serde_json::from_value(field("people")?).map_err(bad)?;
                let window: Span = serde_json::from_value(field("window")?).map_err(bad)?;
                let len: u32 = serde_json::from_value(field("lengthMinutes")?).map_err(bad)?;
                let times = self.find_time(&people, window, len).await?;
                Ok(json!({ "times": times }))
            }
            "cal.b.offer" => {
                let ty: MeetingTypeId =
                    serde_json::from_value(field("meetingType")?).map_err(bad)?;
                let party: Party = serde_json::from_value(field("party")?).map_err(bad)?;
                let expires: Instant = serde_json::from_value(field("expires")?).map_err(bad)?;
                let o = self.offer(cx, &ty, party, expires).await?;
                Ok(serde_json::to_value(o).expect("plain data"))
            }
            "cal.b.cancel" => {
                let id: BookingId = serde_json::from_value(field("booking")?).map_err(bad)?;
                let b = self.cancel(cx, &id).await?;
                Ok(serde_json::to_value(b).expect("plain data"))
            }
            _ => nf("operation", op),
        }
    }
}

impl<P: PlaceProvider, M: MailSend> CalendarStore for Memory<P, M> {
    async fn calendars(&self, owner: &PersonId) -> Result<Vec<Calendar>> {
        let i = self.lock();
        Ok(i.calendars
            .values()
            .filter(|c| &c.owner == owner)
            .cloned()
            .collect())
    }

    async fn create_calendar(
        &self,
        cx: &Context,
        owner: &PersonId,
        name: &str,
    ) -> Result<Calendar> {
        let mut i = self.lock();
        let input = (owner, name);
        if let Some(c) = i.replay("cal.l.create_calendar", cx, &input)? {
            return Ok(c);
        }
        if name.trim().is_empty() {
            return Err(Refusal::invalid("a calendar needs a name"));
        }
        let cal = Calendar {
            id: CalendarId::mint()?,
            owner: *owner,
            name: name.to_owned(),
        };
        i.calendars.insert(cal.id, cal.clone());
        i.remember("cal.l.create_calendar", cx, &input, &cal);
        Ok(cal)
    }

    async fn event(&self, id: &CalendarEventId) -> Result<CalendarEvent> {
        match self.lock().events.get(id) {
            Some(e) => Ok(e.clone()),
            None => nf("event", id),
        }
    }

    async fn events(&self, calendar: &CalendarId, window: Span) -> Result<Vec<CalendarEvent>> {
        let i = self.lock();
        if !i.calendars.contains_key(calendar) {
            return nf("calendar", calendar);
        }
        Ok(i.events
            .values()
            .filter(|e| &e.calendar == calendar && i.event_span(e).overlaps(window))
            .cloned()
            .collect())
    }

    async fn create_event(
        &self,
        cx: &Context,
        calendar: &CalendarId,
        new: NewEvent,
    ) -> Result<CalendarEvent> {
        let mut i = self.lock();
        let input = (calendar, &new);
        if let Some(e) = i.replay("cal.l.create_event", cx, &input)? {
            return Ok(e);
        }
        let e = i.create_event(cx, calendar, new.clone())?;
        i.remember("cal.l.create_event", cx, &(calendar, &new), &e);
        Ok(e)
    }

    async fn update_event(&self, cx: &Context, event: CalendarEvent) -> Result<CalendarEvent> {
        let mut i = self.lock();
        if let Some(e) = i.replay("cal.l.update_event", cx, &event)? {
            return Ok(e);
        }
        let e = i.update_event(cx, event.clone())?;
        i.remember("cal.l.update_event", cx, &event, &e);
        Ok(e)
    }

    async fn delete_event(&self, cx: &Context, id: &CalendarEventId) -> Result<()> {
        let mut i = self.lock();
        if let Some(()) = i.replay("cal.l.delete_event", cx, id)? {
            return Ok(());
        }
        let Some(e) = i.events.remove(id) else {
            return nf("event", id);
        };
        i.emit(
            cx,
            Change::EventDeleted {
                event: e.id,
                calendar: e.calendar,
            },
        )?;
        i.remember("cal.l.delete_event", cx, id, &());
        Ok(())
    }
}

impl<P: PlaceProvider, M: MailSend> PersonalData for Memory<P, M> {
    async fn erase(&self, cx: &Context, whom: &Party) -> Result<Erasure> {
        let mut i = self.lock();
        if let Some(e) = i.replay("cal.l.erase", cx, whom)? {
            return Ok(e);
        }
        let mut out = Erasure {
            erasure: AnyId::mint()?,
            bookings: vec![],
            offers: vec![],
            events: vec![],
            reminders: vec![],
        };
        let hit = |p: &Option<Party>| p.as_ref().is_some_and(|p| same_party(p, whom));
        for b in i.bookings.values_mut().filter(|b| hit(&b.guest)) {
            b.guest = None;
            out.bookings.push(b.id);
        }
        for o in i.offers.values_mut().filter(|o| hit(&o.party)) {
            o.party = None;
            out.offers.push(o.id);
        }
        for p in i.reminders.values_mut().filter(|p| hit(&p.reminder.to)) {
            p.reminder.to = None;
            out.reminders.push(p.reminder.id);
        }
        let addr = whom.address().cloned();
        for e in i.events.values_mut() {
            let before = e.participants.len();
            e.participants
                .retain(|p| !same_party(&p.party, whom) && Some(&p.send_to.0) != addr.as_ref());
            if e.participants.len() != before {
                out.events.push(e.id);
            }
        }
        i.emit(
            cx,
            Change::PersonalErased {
                erasure: out.erasure,
                bookings: out.bookings.len() as u32,
                offers: out.offers.len() as u32,
                events: out.events.len() as u32,
                reminders: out.reminders.len() as u32,
            },
        )?;
        i.remember("cal.l.erase", cx, whom, &out);
        Ok(out)
    }
}

impl<P: PlaceProvider, M: MailSend> Availability for Memory<P, M> {
    async fn working_hours(&self, person: &PersonId) -> Result<WorkingHours> {
        match self.lock().hours.get(person) {
            Some(h) => Ok(h.clone()),
            None => nf("working hours of", person),
        }
    }

    async fn set_working_hours(&self, cx: &Context, hours: WorkingHours) -> Result<()> {
        let mut i = self.lock();
        if let Some(()) = i.replay("cal.f.set_working_hours", cx, &hours)? {
            return Ok(());
        }
        let windows = hours.weekly.iter().map(|w| (w.from, w.to)).chain(
            hours
                .overrides
                .iter()
                .flat_map(|o| o.windows.iter().map(|w| (w.from, w.to))),
        );
        for (from, to) in windows {
            if from >= to {
                return Err(Refusal::invalid(
                    "a working window must end after it starts",
                ));
            }
        }
        i.remember("cal.f.set_working_hours", cx, &hours, &());
        i.hours.insert(hours.owner, hours);
        Ok(())
    }

    async fn free_busy(&self, person: &PersonId, window: Span) -> Result<FreeBusy> {
        let i = self.lock();
        Ok(FreeBusy {
            owner: *person,
            window,
            busy: i.busy(person, window, None),
        })
    }

    async fn find_time(
        &self,
        people: &[PersonId],
        window: Span,
        minutes: u32,
    ) -> Result<Vec<Span>> {
        self.lock().find_time(people, window, minutes)
    }
}

impl<P: PlaceProvider, M: MailSend> Bookings for Memory<P, M> {
    async fn meeting_types(&self, owner: &PersonId) -> Result<Vec<MeetingType>> {
        Ok(self
            .lock()
            .types
            .values()
            .filter(|t| &t.owner == owner)
            .cloned()
            .collect())
    }

    async fn slots(
        &self,
        ty: &MeetingTypeId,
        window: Span,
        minutes: Option<u32>,
    ) -> Result<Vec<Span>> {
        let i = self.lock();
        let Some(t) = i.types.get(ty) else {
            return nf("meeting type", ty);
        };
        let m = minutes.unwrap_or(t.lengths.default_minutes());
        if !t.lengths.offers(m) {
            return Err(Refusal::invalid(format!("length {m} is not offered")));
        }
        i.find_time(std::slice::from_ref(&t.owner), window, m)
    }

    async fn offer(
        &self,
        cx: &Context,
        ty: &MeetingTypeId,
        party: Party,
        expires: Instant,
    ) -> Result<Offer> {
        let mut i = self.lock();
        let input = (ty, &party, expires);
        if let Some(o) = i.replay("cal.b.offer", cx, &input)? {
            return Ok(o);
        }
        if !i.types.contains_key(ty) {
            return nf("meeting type", ty);
        }
        if expires <= i.now() {
            return Err(Refusal::invalid("an offer expires in the future"));
        }
        let o = Offer {
            id: OfferId::mint()?,
            meeting_type: *ty,
            party: Some(party.clone()),
            expires,
            used_by: None,
        };
        i.offers.insert(o.id, o.clone());
        i.emit(cx, Change::OfferCreated(o.clone()))?;
        i.remember("cal.b.offer", cx, &(ty, &party, expires), &o);
        Ok(o)
    }

    async fn book(&self, cx: &Context, req: BookingRequest) -> Result<Booking> {
        let booking = {
            let mut i = self.lock();
            if let Some(b) = i.replay("cal.b.book", cx, &req)? {
                return Ok(b);
            }
            let Some(t) = i.types.get(&req.meeting_type).cloned() else {
                return nf("meeting type", req.meeting_type);
            };
            let m = req.length_minutes.unwrap_or(t.lengths.default_minutes());
            if !t.lengths.offers(m) {
                return Err(Refusal::invalid(format!("length {m} is not offered")));
            }
            if let Some(o) = &req.offer {
                let now = i.now();
                match i.offers.get(o) {
                    None => return nf("offer", o),
                    Some(o) if o.meeting_type != t.id => {
                        return Err(Refusal::invalid("the offer is for another meeting type"));
                    }
                    Some(o) if o.used_by.is_some() || o.expires <= now => {
                        return Err(Refusal::conflict("the offer is used or expired"));
                    }
                    Some(_) => {}
                }
            }
            let b = Booking {
                id: BookingId::mint()?,
                meeting_type: t.id,
                host: t.owner,
                guest: Some(req.guest.clone()),
                booked_in_zone: req.booked_in_zone.clone(),
                start: req.start,
                length_minutes: m,
                status: BookingStatus::Requested,
                place: t.place.clone(),
                event: None,
                offer: req.offer,
                payment: None,
            };
            if !i.is_free(&t.owner, b.span(), None)? {
                return Err(Refusal::conflict("that time is not free"));
            }
            if let Some(o) = &req.offer {
                i.offers.get_mut(o).expect("checked").used_by = Some(b.id);
            }
            i.bookings.insert(b.id, b.clone());
            if t.needs_approval || t.needs_payment {
                i.emit(cx, Change::BookingRequested(BookingState::of(&b)))?;
                i.remember("cal.b.book", cx, &req, &b);
                return Ok(b);
            }
            b
        };
        let b = self.settle(cx, booking).await?;
        self.lock().remember("cal.b.book", cx, &req, &b);
        Ok(b)
    }

    async fn booking(&self, id: &BookingId) -> Result<Booking> {
        match self.lock().bookings.get(id) {
            Some(b) => Ok(b.clone()),
            None => nf("booking", id),
        }
    }

    async fn confirm(&self, cx: &Context, id: &BookingId) -> Result<Booking> {
        let b = {
            let i = self.lock();
            if let Some(b) = i.replay("cal.b.confirm", cx, id)? {
                return Ok(b);
            }
            i.booking_in(id, &[BookingStatus::Requested])?
        };
        let b = self.settle(cx, b).await?;
        self.lock().remember("cal.b.confirm", cx, id, &b);
        Ok(b)
    }

    async fn decline(&self, cx: &Context, id: &BookingId) -> Result<Booking> {
        let mut i = self.lock();
        if let Some(b) = i.replay("cal.b.decline", cx, id)? {
            return Ok(b);
        }
        let mut b = i.booking_in(id, &[BookingStatus::Requested])?;
        b.status = BookingStatus::Declined;
        i.bookings.insert(b.id, b.clone());
        i.emit(cx, Change::BookingDeclined(BookingState::of(&b)))?;
        i.remember("cal.b.decline", cx, id, &b);
        Ok(b)
    }

    async fn cancel(&self, cx: &Context, id: &BookingId) -> Result<Booking> {
        let mut i = self.lock();
        if let Some(b) = i.replay("cal.b.cancel", cx, id)? {
            return Ok(b);
        }
        let mut b = i.booking_in(id, &[BookingStatus::Requested, BookingStatus::Confirmed])?;
        b.status = BookingStatus::Cancelled;
        if let Some(e) = b.event.and_then(|e| i.events.get(&e)).cloned() {
            let mut e = e;
            e.status = EventStatus::Cancelled;
            i.update_event(cx, e)?;
        }
        i.bookings.insert(b.id, b.clone());
        i.emit(cx, Change::BookingCancelled(BookingState::of(&b)))?;
        i.remember("cal.b.cancel", cx, id, &b);
        Ok(b)
    }

    async fn reschedule(&self, cx: &Context, id: &BookingId, start: Instant) -> Result<Booking> {
        let mut i = self.lock();
        let input = (id, start);
        if let Some(b) = i.replay("cal.b.reschedule", cx, &input)? {
            return Ok(b);
        }
        let mut b = i.booking_in(id, &[BookingStatus::Requested, BookingStatus::Confirmed])?;
        let previous = b.span();
        b.start = start;
        let span = b.span();
        if !i.is_free(&b.host, span, Some(id))? {
            return Err(Refusal::conflict("that time is not free"));
        }
        if let Some(e) = b.event.and_then(|e| i.events.get(&e)).cloned() {
            let mut e = e;
            e.when = When::timed(span.start(), span.end(), e.when.zone().clone())?;
            i.update_event(cx, e)?;
        }
        i.bookings.insert(b.id, b.clone());
        i.emit(
            cx,
            Change::BookingRescheduled {
                state: BookingState::of(&b),
                previous,
            },
        )?;
        i.remember("cal.b.reschedule", cx, &input, &b);
        Ok(b)
    }
}

impl<P: PlaceProvider, M: MailSend> Memory<P, M> {
    /// Confirms a booking: asks the place provider when the place is
    /// generated (outside the lock), then writes the event.
    async fn settle(&self, cx: &Context, b: Booking) -> Result<Booking> {
        let place = if b.place == Place::Generated {
            let request = PlaceRequest {
                booking: b.id,
                window: b.span(),
                host: b.host,
                guest: b
                    .guest
                    .clone()
                    .ok_or_else(|| Refusal::conflict("the guest was erased"))?,
            };
            Some(self.places.open_session(&cx.step("place"), request).await?)
        } else {
            None
        };
        let mut i = self.lock();
        let current = i.booking_in(&b.id, &[BookingStatus::Requested])?;
        i.confirm(cx, current, place)
    }

    /// Records the payment asked for a booking (the paid-booking reaction
    /// calls this after the money family answered).
    pub fn set_payment(&self, id: &BookingId, payment: AnyId) -> Result<()> {
        let mut i = self.lock();
        match i.bookings.get_mut(id) {
            Some(b) => {
                b.payment = Some(payment);
                Ok(())
            }
            None => nf("booking", id),
        }
    }
}

impl<P: PlaceProvider, M: MailSend> Outbox for Memory<P, M> {
    async fn publish(&self, envelope: &Envelope) -> Result<()> {
        self.append(envelope).await
    }
}

impl<P: PlaceProvider, M: MailSend> Journal for Memory<P, M> {
    async fn append(&self, envelope: &Envelope) -> Result<()> {
        envelope.check()?;
        let mut i = self.lock();
        match i.journal.iter().find(|e| e.id == envelope.id) {
            Some(e) if e == envelope => Ok(()),
            Some(_) => Err(Refusal::conflict(format!(
                "envelope {} exists with other content",
                envelope.id
            ))),
            None => {
                i.journal.push(envelope.clone());
                Ok(())
            }
        }
    }

    async fn read(&self, after: Option<&EnvelopeId>, limit: usize) -> Result<Vec<Envelope>> {
        let i = self.lock();
        let start = match after {
            None => 0,
            Some(id) => match i.journal.iter().position(|e| &e.id == id) {
                Some(p) => p + 1,
                None => return nf("envelope", id),
            },
        };
        Ok(i.journal.iter().skip(start).take(limit).cloned().collect())
    }
}

impl Inner {
    fn connection(&self, id: &ConnectionId) -> Result<&Connection> {
        match self.connections.get(id) {
            Some(c) => Ok(c),
            None => nf("connection", id),
        }
    }

    /// Runs `ops` of a connection: only the operations of its live pairs
    /// are executed (a pair beyond `limit` is held first).
    fn run_ops(
        &mut self,
        cx: &Context,
        connection: &ConnectionId,
        ops: Vec<Planned>,
        limit: Option<Limit>,
    ) -> Result<Vec<Activity>> {
        let person = self.connection(connection)?.person;
        if let Some(limit) = limit {
            for p in self.pairs.values_mut() {
                let removals = ops
                    .iter()
                    .filter(|o| o.pair == p.id && o.op == Op::Remove && o.flow == Flow::In)
                    .count();
                if p.state == PairState::Live && removals > limit.removals as usize {
                    p.state = PairState::Held;
                }
            }
        }
        let run = RunId::mint()?;
        let at = self.now();
        let mut rows = Vec::new();
        for o in ops {
            let live = self
                .pairs
                .get(&o.pair)
                .is_some_and(|p| &p.connection == connection && p.state == PairState::Live);
            if live {
                rows.push(Activity {
                    id: ActivityId::mint()?,
                    at,
                    run,
                    pair: o.pair,
                    uid: o.uid,
                    flow: o.flow,
                    op: o.op,
                    title: o.title,
                    detail: o.detail,
                });
            }
        }
        let copied = rows
            .iter()
            .filter(|r| matches!(r.op, Op::Add | Op::Change | Op::Remove))
            .count() as u32;
        self.emit(
            cx,
            Change::SyncRan {
                owner: person,
                ok: true,
                copied,
            },
        )?;
        self.activity.extend(rows.iter().cloned());
        Ok(rows)
    }

    /// Stops a connection: its live and held pairs stop and every preview
    /// of it is void. Nothing is removed anywhere.
    fn stop(&mut self, id: &ConnectionId) -> Result<Connection> {
        let c = self.connection(id)?.clone();
        self.sync_previews.retain(|_, p| &p.connection != id);
        if c.state == ConnectionState::Stopped {
            return Ok(c);
        }
        for p in self.pairs.values_mut().filter(|p| &p.connection == id) {
            if matches!(p.state, PairState::Live | PairState::Held) {
                p.state = PairState::Stopped;
            }
        }
        let c = self.connections.get_mut(id).expect("found above");
        c.state = ConnectionState::Stopped;
        Ok(c.clone())
    }

    fn preview(&mut self, id: &ConnectionId) -> Result<SyncPreview> {
        let operations = self.plans.remove(id).unwrap_or_default();
        let preview = SyncPreview {
            id: PreviewId::mint()?,
            connection: *id,
            operations,
        };
        self.sync_previews.insert(preview.id, preview.clone());
        Ok(preview)
    }

    fn has_held(&self, id: &ConnectionId) -> bool {
        self.pairs
            .values()
            .any(|p| &p.connection == id && p.state == PairState::Held)
    }
}

impl<P: PlaceProvider, M: MailSend> Gateway for Memory<P, M> {
    async fn connections(&self, person: &PersonId) -> Result<Vec<Connection>> {
        let i = self.lock();
        Ok(i.connections
            .values()
            .filter(|c| &c.person == person)
            .cloned()
            .collect())
    }

    async fn pairs(&self, person: &PersonId) -> Result<Vec<Pair>> {
        let i = self.lock();
        Ok(i.pairs
            .values()
            .filter(|p| i.connections.get(&p.connection).map(|c| &c.person) == Some(person))
            .cloned()
            .collect())
    }

    async fn propose(
        &self,
        cx: &Context,
        person: &PersonId,
        provider: Provider,
        login: &str,
        credential: Option<External>,
        candidates: Vec<Candidate>,
    ) -> Result<Connection> {
        let mut i = self.lock();
        let input = (person, provider, login, &credential, &candidates);
        if let Some(c) = i.replay("cal.g.propose", cx, &input)? {
            return Ok(c);
        }
        if login.trim().is_empty() {
            return Err(Refusal::invalid("a connection needs a login"));
        }
        if let Some(c) = &credential {
            c.check()?;
        }
        if i.connections
            .values()
            .any(|c| &c.person == person && c.provider == provider && c.login == login)
        {
            return Err(Refusal::conflict(format!(
                "a connection for {login} at that provider exists"
            )));
        }
        for (n, c) in candidates.iter().enumerate() {
            c.theirs.check()?;
            if i.calendars.get(&c.ours).map(|c| &c.owner) != Some(person) {
                return Err(Refusal::invalid(format!(
                    "calendar {} is not the person's",
                    c.ours
                )));
            }
            let again = candidates[..n]
                .iter()
                .any(|d| d.ours == c.ours || d.theirs == c.theirs);
            if again || i.pairs.values().any(|p| p.theirs == c.theirs) {
                return Err(Refusal::conflict("a pair per calendar of theirs and ours"));
            }
        }
        let conn = Connection {
            id: ConnectionId::mint()?,
            person: *person,
            provider,
            login: login.to_owned(),
            state: ConnectionState::Proposed,
            credential: credential.clone(),
        };
        for c in candidates.iter().cloned() {
            let pair = Pair {
                id: PairId::mint()?,
                connection: conn.id,
                ours: c.ours,
                theirs: c.theirs,
                direction: Direction::Both,
                origin: Origin::Proposed,
                state: PairState::Proposed,
                why: None,
            };
            i.pairs.insert(pair.id, pair);
        }
        i.connections.insert(conn.id, conn.clone());
        i.remember("cal.g.propose", cx, &input, &conn);
        Ok(conn)
    }

    async fn confirm(&self, cx: &Context, connection: &ConnectionId) -> Result<SyncPreview> {
        let mut i = self.lock();
        if let Some(p) = i.replay("cal.g.confirm", cx, connection)? {
            return Ok(p);
        }
        if i.connection(connection)?.state != ConnectionState::Proposed {
            return Err(Refusal::conflict("only a proposed connection is confirmed"));
        }
        let preview = i.preview(connection)?;
        i.remember("cal.g.confirm", cx, connection, &preview);
        Ok(preview)
    }

    async fn execute(&self, cx: &Context, preview: &PreviewId) -> Result<Vec<Activity>> {
        let mut i = self.lock();
        if let Some(rows) = i.replay("cal.g.execute", cx, preview)? {
            return Ok(rows);
        }
        let Some(p) = i.sync_previews.remove(preview) else {
            return nf("preview", preview);
        };
        let was = i.connection(&p.connection)?.state;
        if was == ConnectionState::Live && !i.has_held(&p.connection) {
            return Err(Refusal::conflict("the connection is live already"));
        }
        i.connections
            .get_mut(&p.connection)
            .expect("found above")
            .state = ConnectionState::Live;
        for pair in i
            .pairs
            .values_mut()
            .filter(|x| x.connection == p.connection)
        {
            let from_proposal =
                pair.state == PairState::Proposed && was == ConnectionState::Proposed;
            if from_proposal || matches!(pair.state, PairState::Stopped | PairState::Held) {
                pair.state = PairState::Live;
            }
        }
        let rows = i.run_ops(cx, &p.connection, p.operations, None)?;
        i.remember("cal.g.execute", cx, preview, &rows);
        Ok(rows)
    }

    async fn stop(&self, cx: &Context, connection: &ConnectionId) -> Result<Connection> {
        let mut i = self.lock();
        if let Some(c) = i.replay("cal.g.stop", cx, connection)? {
            return Ok(c);
        }
        let c = i.stop(connection)?;
        i.remember("cal.g.stop", cx, connection, &c);
        Ok(c)
    }

    async fn stop_all(&self, cx: &Context, person: &PersonId) -> Result<Vec<Connection>> {
        let mut i = self.lock();
        if let Some(c) = i.replay("cal.g.stop_all", cx, person)? {
            return Ok(c);
        }
        let ids: Vec<ConnectionId> = i
            .connections
            .values()
            .filter(|c| &c.person == person)
            .map(|c| c.id)
            .collect();
        let mut stopped = Vec::new();
        for id in &ids {
            stopped.push(i.stop(id)?);
        }
        i.remember("cal.g.stop_all", cx, person, &stopped);
        Ok(stopped)
    }

    async fn resume(&self, cx: &Context, connection: &ConnectionId) -> Result<SyncPreview> {
        let mut i = self.lock();
        if let Some(p) = i.replay("cal.g.resume", cx, connection)? {
            return Ok(p);
        }
        let stopped = i.connection(connection)?.state == ConnectionState::Stopped;
        if !stopped && !i.has_held(connection) {
            return Err(Refusal::conflict(
                "only a stopped connection or one with held pairs is resumed",
            ));
        }
        let preview = i.preview(connection)?;
        i.remember("cal.g.resume", cx, connection, &preview);
        Ok(preview)
    }

    async fn tick(&self, cx: &Context, pair: &PairId, direction: Direction) -> Result<Pair> {
        let mut i = self.lock();
        let input = (pair, direction);
        if let Some(p) = i.replay("cal.g.tick", cx, &input)? {
            return Ok(p);
        }
        let Some(p) = i.pairs.get(pair) else {
            return nf("pair", pair);
        };
        if p.origin == Origin::Declared {
            return Err(Refusal::not_allowed(
                "a declared pair cannot be changed in the page",
            ));
        }
        let conn = i.connection(&p.connection)?.state;
        let p = i.pairs.get_mut(pair).expect("found above");
        p.direction = direction;
        p.origin = Origin::Ticked;
        p.state = match (direction, p.state) {
            (Direction::Off, _) => PairState::Off,
            (Direction::Both, PairState::Off | PairState::Proposed) => match conn {
                ConnectionState::Proposed => PairState::Proposed,
                ConnectionState::Live => PairState::Live,
                ConnectionState::Stopped => PairState::Stopped,
            },
            (Direction::Both, state) => state,
        };
        let p = p.clone();
        i.remember("cal.g.tick", cx, &input, &p);
        Ok(p)
    }

    async fn run(&self, cx: &Context, connection: &ConnectionId) -> Result<Vec<Activity>> {
        let mut i = self.lock();
        if let Some(rows) = i.replay("cal.g.run", cx, connection)? {
            return Ok(rows);
        }
        let c = i.connection(connection)?;
        if c.state != ConnectionState::Live {
            return Err(Refusal::conflict("only a live connection runs"));
        }
        let limit = i.limits.get(&c.person).copied().unwrap_or_default();
        let ops = i.plans.remove(connection).unwrap_or_default();
        let rows = i.run_ops(cx, connection, ops, Some(limit))?;
        i.remember("cal.g.run", cx, connection, &rows);
        Ok(rows)
    }

    async fn activity(
        &self,
        person: &PersonId,
        after: Option<&ActivityId>,
        limit: usize,
    ) -> Result<Vec<Activity>> {
        let i = self.lock();
        let mine: Vec<&Activity> = i
            .activity
            .iter()
            .filter(|a| {
                i.pairs
                    .get(&a.pair)
                    .and_then(|p| i.connections.get(&p.connection))
                    .map(|c| &c.person)
                    == Some(person)
            })
            .collect();
        let start = match after {
            None => 0,
            Some(id) => match mine.iter().position(|a| &a.id == id) {
                Some(p) => p + 1,
                None => return nf("activity", id),
            },
        };
        Ok(mine.into_iter().skip(start).take(limit).cloned().collect())
    }

    async fn limit(&self, person: &PersonId) -> Result<Limit> {
        Ok(self.lock().limits.get(person).copied().unwrap_or_default())
    }

    async fn set_limit(&self, cx: &Context, person: &PersonId, limit: Limit) -> Result<()> {
        let mut i = self.lock();
        let input = (person, limit);
        if let Some(()) = i.replay("cal.g.set_limit", cx, &input)? {
            return Ok(());
        }
        i.remember("cal.g.set_limit", cx, &input, &());
        i.limits.insert(*person, limit);
        Ok(())
    }
}

impl<P: PlaceProvider, M: MailSend> Keys for Memory<P, M> {
    async fn credentials(&self, owner: &PersonId) -> Result<Vec<Credential>> {
        Ok(self
            .lock()
            .credentials
            .get(owner)
            .cloned()
            .unwrap_or_default())
    }
}

impl<P: PlaceProvider, M: MailSend> Reminders for Memory<P, M> {
    async fn add_reminder(&self, cx: &Context, new: NewReminder) -> Result<Reminder> {
        let mut i = self.lock();
        if let Some(r) = i.replay("cal.n.add_reminder", cx, &new)? {
            return Ok(r);
        }
        if !i.events.contains_key(&new.event) {
            return nf("event", new.event);
        }
        let r = Reminder {
            id: ReminderId::mint()?,
            event: new.event,
            trigger: new.trigger,
            to: Some(new.to.clone()),
        };
        i.reminders.insert(
            r.id,
            Pending {
                reminder: r.clone(),
                cause: cx.cause.clone(),
                run: cx.run,
                fired: false,
            },
        );
        i.remember("cal.n.add_reminder", cx, &new, &r);
        Ok(r)
    }

    async fn remove_reminder(&self, cx: &Context, id: &ReminderId) -> Result<()> {
        let mut i = self.lock();
        if let Some(()) = i.replay("cal.n.remove_reminder", cx, id)? {
            return Ok(());
        }
        if i.reminders.remove(id).is_none() {
            return nf("reminder", id);
        }
        i.remember("cal.n.remove_reminder", cx, id, &());
        Ok(())
    }
}

/// The stand-in's declaration for slot `p`: the calendars one person must
/// have, by name. Calendars it does not name are left alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredCalendars {
    pub owner: PersonId,
    pub names: Vec<String>,
}

impl<P: PlaceProvider, M: MailSend> Plan for Memory<P, M> {
    type Declaration = DeclaredCalendars;

    async fn drift(&self, d: &DeclaredCalendars) -> Result<Vec<Drift>> {
        let have: Vec<String> = self
            .calendars(&d.owner)
            .await?
            .into_iter()
            .map(|c| c.name)
            .collect();
        Ok(d.names
            .iter()
            .filter(|n| !have.contains(n))
            .map(|n| Drift {
                path: format!("calendars/{}/{n}", d.owner),
                declared: Some(n.clone()),
                live: None,
            })
            .collect())
    }

    async fn apply(&self, cx: &Context, d: &DeclaredCalendars) -> Result<Vec<Drift>> {
        let drift = self.drift(d).await?;
        for item in &drift {
            if let Some(name) = &item.declared {
                self.create_calendar(&cx.step(name), &d.owner, name).await?;
            }
        }
        Ok(drift)
    }
}

impl<P: PlaceProvider, M: MailSend> Sharing for Memory<P, M> {
    async fn shares(&self, calendar: &CalendarId) -> Result<Vec<Share>> {
        let i = self.lock();
        if !i.calendars.contains_key(calendar) {
            return nf("calendar", calendar);
        }
        Ok(i.shares
            .iter()
            .filter(|g| &g.calendar == calendar)
            .cloned()
            .collect())
    }

    async fn share(&self, cx: &Context, share: Share) -> Result<()> {
        let mut i = self.lock();
        if let Some(()) = i.replay("cal.s.share", cx, &share)? {
            return Ok(());
        }
        let Some(cal) = i.calendars.get(&share.calendar) else {
            return nf("calendar", share.calendar);
        };
        if cal.owner == share.person {
            return Err(Refusal::invalid("the owner needs no share"));
        }
        i.shares
            .retain(|g| !(g.calendar == share.calendar && g.person == share.person));
        i.shares.push(share.clone());
        i.emit(
            cx,
            Change::ShareChanged {
                calendar: share.calendar,
                person: share.person,
                access: Some(share.access),
            },
        )?;
        i.remember("cal.s.share", cx, &share, &());
        Ok(())
    }

    async fn unshare(&self, cx: &Context, calendar: &CalendarId, person: &PersonId) -> Result<()> {
        let mut i = self.lock();
        let input = (calendar, person);
        if let Some(()) = i.replay("cal.s.unshare", cx, &input)? {
            return Ok(());
        }
        let before = i.shares.len();
        i.shares
            .retain(|g| !(&g.calendar == calendar && &g.person == person));
        if i.shares.len() == before {
            return nf("share for", person);
        }
        i.emit(
            cx,
            Change::ShareChanged {
                calendar: *calendar,
                person: *person,
                access: None,
            },
        )?;
        i.remember("cal.s.unshare", cx, &(calendar, person), &());
        Ok(())
    }
}

impl<P: PlaceProvider, M: MailSend> Members for Memory<P, M> {
    async fn members(&self) -> Result<Vec<Member>> {
        Ok(self.lock().members.clone())
    }
}

impl<P: PlaceProvider, M: MailSend> Exchange for Memory<P, M> {
    async fn send(&self, cx: &Context, out: Outgoing) -> Result<Invitation> {
        let (mut inv, mail) = {
            let i = self.lock();
            if let Some(inv) = i.replay("cal.x.send", cx, &out)? {
                return Ok(inv);
            }
            let Some(e) = i.events.get(&out.event) else {
                return nf("event", out.event);
            };
            let from = e
                .organizer
                .as_ref()
                .map(|o| o.send_to.0.clone())
                .ok_or_else(|| Refusal::invalid("the event has no organizer to send from"))?;
            let mut to = Vec::new();
            for p in &out.to {
                let addr = match p {
                    Party::Unresolved { address, .. } => Some(address.clone()),
                    Party::Person(id) => e
                        .participants
                        .iter()
                        .find(|x| x.party == *p)
                        .map(|x| x.send_to.0.clone())
                        .or_else(|| i.member_address(id)),
                };
                to.push(addr.ok_or_else(|| Refusal::invalid("a recipient has no address"))?);
            }
            if to.is_empty() {
                return Err(Refusal::invalid("an invitation needs a recipient"));
            }
            if let Some(max) = i
                .sent
                .iter()
                .filter(|s| s.uid == e.uid)
                .map(|s| s.sequence)
                .max()
                && e.sequence < max
            {
                return Err(Refusal::conflict(format!(
                    "sequence {} is older than {max}",
                    e.sequence
                )));
            }
            let inv = Invitation {
                id: InvitationId::mint()?,
                method: out.method,
                uid: e.uid.clone(),
                sequence: e.sequence,
                from,
                to: to.clone(),
                reply: None,
                carried_by: None,
            };
            let mail = Mail {
                to: out.to.clone(),
                subject: e.title.clone(),
                text: "An invitation is attached.".into(),
                calendar: Some(ics(out.method, e, &to)),
            };
            (inv, mail)
        };
        inv.carried_by = Some(self.mail.send_mail(&cx.step("mail"), mail).await?);
        let mut i = self.lock();
        i.sent.push(inv.clone());
        i.emit(
            cx,
            Change::InvitationSent {
                invitation: inv.id,
                method: inv.method,
                uid: inv.uid.clone(),
                sequence: inv.sequence,
                carried_by: inv.carried_by.clone(),
            },
        )?;
        i.remember("cal.x.send", cx, &out, &inv);
        Ok(inv)
    }

    async fn history(&self, uid: &str) -> Result<Vec<Invitation>> {
        Ok(self
            .lock()
            .sent
            .iter()
            .filter(|s| s.uid == uid)
            .cloned()
            .collect())
    }
}

impl<P: PlaceProvider, M: MailSend> Zones for Memory<P, M> {
    async fn offset(&self, zone: &Zone, _at: Instant) -> Result<i32> {
        match fixed_offset(zone) {
            Some(o) => Ok(o),
            None => nf("zone", zone),
        }
    }
}

impl<P: PlaceProvider, M: MailSend> Agent for Memory<P, M> {
    async fn manifest(&self) -> Result<Manifest> {
        Ok(self.manifest_now())
    }

    async fn preview(
        &self,
        cx: &Context,
        grant: &Grant,
        op: &str,
        input: &Value,
    ) -> Result<Preview> {
        let m = self.manifest_now();
        let Some(spec) = m.operation(op) else {
            return nf("operation", op);
        };
        let decision = grant.decide(&cx.actor, spec, self.lock().now());
        let changes = match op {
            "cal.b.cancel" => vec![format!(
                "booking {} becomes cancelled; its event is cancelled; the guest is told",
                input.get("booking").and_then(Value::as_str).unwrap_or("?")
            )],
            "cal.b.offer" => vec!["one offer is created".into()],
            _ => vec![],
        };
        Ok(Preview {
            operation: op.to_owned(),
            effect: spec.effect,
            summary: spec.summary.clone(),
            changes,
            decision: match decision {
                Decision::Allowed => "allowed",
                Decision::NeedsApproval => "needs_approval",
                Decision::NotAllowed => "not_allowed",
            }
            .into(),
        })
    }

    async fn call(&self, cx: &Context, grant: &Grant, op: &str, input: &Value) -> Result<Value> {
        let m = self.manifest_now();
        let Some(spec) = m.operation(op).cloned() else {
            return nf("operation", op);
        };
        let now = self.lock().now();
        match grant.decide(&cx.actor, &spec, now) {
            Decision::Allowed => self.run_operation(cx, op, input).await,
            Decision::NotAllowed => Err(Refusal::not_allowed(format!(
                "the grant does not cover {op}"
            ))),
            Decision::NeedsApproval => {
                let preview = self.preview(cx, grant, op, input).await?;
                let mut i = self.lock();
                let key_input = (op, input);
                let approval: ApprovalId = match i.replay("cal.a.call", cx, &key_input)? {
                    Some(a) => a,
                    None => {
                        let id = ApprovalId::mint()?;
                        let env = i.emit(
                            cx,
                            Change::ApprovalRequested {
                                approval: id,
                                operation: op.to_owned(),
                                for_person: grant.for_person,
                            },
                        )?;
                        i.approvals.insert(
                            id,
                            Approval {
                                id,
                                operation: op.to_owned(),
                                input: input.clone(),
                                for_person: grant.for_person,
                                asked_by: cx.actor.clone(),
                                preview,
                                requested_in: Some(env.id),
                            },
                        );
                        i.remember("cal.a.call", cx, &key_input, &id);
                        id
                    }
                };
                Err(Refusal::needs_approval(
                    approval,
                    format!("{op} reaches outside; the person must approve it"),
                ))
            }
        }
    }

    async fn decide(&self, cx: &Context, approval: &ApprovalId, give: bool) -> Result<Value> {
        let (a, decided) = {
            let mut i = self.lock();
            if let Some(v) = i.replay("cal.a.decide", cx, &(approval, give))? {
                return Ok(v);
            }
            let Some(a) = i.approvals.get(approval).cloned() else {
                return nf("approval", approval);
            };
            if cx.actor != Actor::Person(a.for_person) {
                return Err(Refusal::not_allowed(
                    "only the person the approval names decides it",
                ));
            }
            i.approvals.remove(approval);
            let env = i.emit(
                cx,
                Change::ApprovalDecided {
                    approval: *approval,
                    given: give,
                },
            )?;
            (a, env)
        };
        let out = if give {
            let run_cx = Context {
                actor: a.asked_by.clone(),
                cause: Cause::Event(decided.id),
                run: cx.run,
                key: cx.key.derive("run"),
            };
            self.run_operation(&run_cx, &a.operation, &a.input).await?
        } else {
            Value::Null
        };
        self.lock()
            .remember("cal.a.decide", cx, &(approval, give), &out);
        Ok(out)
    }
}

impl<P: PlaceProvider, M: MailSend> Check for Memory<P, M> {
    fn name(&self) -> &str {
        "standin"
    }

    async fn run(&self) -> Outcome {
        match self.manifest_now().check() {
            Ok(()) => Outcome::Pass,
            Err(r) => Outcome::Fail(r.to_string()),
        }
    }
}

impl<P: PlaceProvider, M: MailSend> Seed for Memory<P, M> {
    fn seed_member(&self, name: &str) -> PersonId {
        let person = PersonId::mint().expect("mint");
        self.add_member(Member {
            person,
            account: External::new("directory", "user", name).expect("external"),
            address: crate::convention::address::Address::parse(&format!("{name}@example.org"))
                .expect("address"),
        });
        person
    }

    fn seed_meeting_type(&self, ty: crate::contract::TypeSeed) -> MeetingType {
        self.add_meeting_type(MeetingType {
            id: MeetingTypeId::mint().expect("mint"),
            owner: ty.owner,
            title: "Talk".into(),
            lengths: ty.lengths,
            place: ty.place,
            needs_approval: ty.needs_approval,
            needs_payment: ty.needs_payment,
            calendar: ty.calendar,
        })
        .expect("seed meeting type")
    }

    fn emitted(&self) -> Vec<Envelope> {
        self.envelopes()
    }

    fn seed_plan(&self, connection: &ConnectionId, operations: Vec<Planned>) {
        self.lock().plans.insert(*connection, operations);
    }

    fn seed_declared(
        &self,
        connection: &ConnectionId,
        ours: CalendarId,
        theirs: External,
        direction: Direction,
        why: &str,
    ) -> Pair {
        let mut i = self.lock();
        let state = match (
            direction,
            i.connection(connection).expect("connection").state,
        ) {
            (Direction::Off, _) => PairState::Off,
            (_, ConnectionState::Proposed) => PairState::Proposed,
            (_, ConnectionState::Live) => PairState::Live,
            (_, ConnectionState::Stopped) => PairState::Stopped,
        };
        let pair = Pair {
            id: PairId::mint().expect("mint"),
            connection: *connection,
            ours,
            theirs,
            direction,
            origin: Origin::Declared,
            state,
            why: Some(why.to_owned()),
        };
        i.pairs.insert(pair.id, pair.clone());
        pair
    }

    fn advance_to(&self, now: Instant) -> Vec<Envelope> {
        Memory::advance_to(self, now).expect("advance")
    }
}
