//! The in-memory stand-in: one value that implements every decided
//! interface of the family, for tests and for slots nothing serves yet.
//!
//! It keeps everything in memory behind one lock. It knows the rules of
//! only these zones: `UTC`, `Etc/UTC`, `Etc/GMT` and `Etc/GMT+N` /
//! `Etc/GMT-N` (fixed offsets, the IANA sign convention: `Etc/GMT-1` is one
//! hour EAST of UTC). Any other zone is `Unavailable` where rules are
//! needed. All-day events are read in their calendar owner's zone.

use crate::change::{Change, Envelope, Party};
use crate::id::*;
use crate::noun::*;
use crate::slots::a::{Agent, ToolSpec};
use crate::slots::b::{BookingRequest, Bookings};
use crate::slots::c::{Check, Outcome};
use crate::slots::e::ChangeSink;
use crate::slots::f::Availability;
use crate::slots::g::{CalendarRef, Gateway, SyncLink};
use crate::slots::j::Journal;
use crate::slots::k::{Credential, Keys};
use crate::slots::n::{Due, Notify};
use crate::slots::p::{Drift, Plan};
use crate::slots::r::Resources;
use crate::slots::s::Sharing;
use crate::slots::u::Directory;
use crate::slots::x::Exchange;
use crate::slots::z::Zones;
use crate::store::CalendarStore;
use crate::time::{Date, Instant, Span, When, Zone, ZonedTime, merge};
use crate::{CONTRACT_VERSION, Error, Result};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, MutexGuard};

#[derive(Default)]
struct Inner {
    next: u64,
    now: i64,
    people: BTreeMap<PersonId, Person>,
    calendars: BTreeMap<CalendarId, Calendar>,
    events: BTreeMap<EventId, Event>,
    hours: BTreeMap<PersonId, WorkingHours>,
    types: BTreeMap<MeetingTypeId, MeetingType>,
    bookings: BTreeMap<BookingId, Booking>,
    journal: Vec<Envelope>,
    links: BTreeMap<PersonId, Vec<SyncLink>>,
    reminders: BTreeMap<ReminderId, Reminder>,
    grants: Vec<Grant>,
    resources: Vec<Resource>,
    sent: Vec<Invitation>,
    credentials: BTreeMap<PersonId, Vec<Credential>>,
}

/// The stand-in.
#[derive(Default)]
pub struct Memory {
    inner: Mutex<Inner>,
}

fn nf<T>(what: &str, id: impl std::fmt::Display) -> Result<T> {
    Err(Error::NotFound(format!("{what} {id}")))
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

fn offset_or_unavailable(zone: &Zone) -> Result<i64> {
    fixed_offset(zone)
        .map(i64::from)
        .ok_or_else(|| Error::Unavailable(format!("stand-in has no rules for zone {zone}")))
}

fn intersect(a: &[Span], b: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    for x in a {
        for y in b {
            let s = x.start().max(y.start());
            let e = x.end().min(y.end());
            if let Ok(span) = Span::new(s, e) {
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

impl Inner {
    fn id<K>(&mut self, prefix: &str) -> Id<K> {
        self.next += 1;
        Id::parse(&format!("{prefix}{}", self.next)).expect("generated ids are valid")
    }

    fn emit(&mut self, change: Change) {
        let id = self.id("c");
        let at = Instant::from_unix(self.now);
        self.journal.push(Envelope {
            id,
            version: 0,
            at,
            change,
        });
    }

    fn owner_offset(&self, calendar: &CalendarId) -> i64 {
        self.calendars
            .get(calendar)
            .and_then(|c| self.people.get(&c.owner))
            .and_then(|p| fixed_offset(&p.zone))
            .map_or(0, i64::from)
    }

    fn event_span(&self, e: &Event) -> Span {
        e.when.span(self.owner_offset(&e.calendar))
    }

    fn busy(&self, person: &PersonId, window: Span, skip: Option<&BookingId>) -> Vec<Span> {
        let skip_event = skip
            .and_then(|b| self.bookings.get(b))
            .and_then(|b| b.event.clone());
        let mut spans: Vec<Span> = self
            .events
            .values()
            .filter(|e| {
                self.calendars.get(&e.calendar).map(|c| &c.owner) == Some(person)
                    && e.transparency == Transparency::Busy
                    && e.status != EventStatus::Cancelled
                    && Some(&e.id) != skip_event.as_ref()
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
        let off = offset_or_unavailable(&h.zone)?;
        let first = (window.start().unix() + off).div_euclid(86_400) - 1;
        let last = (window.end().unix() + off).div_euclid(86_400) + 1;
        let mut out = Vec::new();
        for day in first..=last {
            let date = Date::from_days_since_epoch(day);
            let windows: Vec<_> = match h.overrides.iter().find(|o| o.date == date) {
                Some(o) => o.windows.clone(),
                None => h
                    .weekly
                    .iter()
                    .filter(|w| w.day == date.weekday())
                    .map(|w| (w.from, w.to))
                    .collect(),
            };
            for (from, to) in windows {
                let base = day * 86_400 - off;
                let s = Instant::from_unix(base + i64::from(from.minutes()) * 60);
                let e = Instant::from_unix(base + i64::from(to.minutes()) * 60);
                if let Ok(span) = Span::new(s, e) {
                    out.push(span);
                }
            }
        }
        Ok(intersect(&merge(out), &[window]))
    }

    fn free(&self, person: &PersonId, window: Span, skip: Option<&BookingId>) -> Result<Vec<Span>> {
        let hours = self.hours_spans(person, window)?;
        Ok(subtract(&hours, &self.busy(person, window, skip)))
    }

    fn find_time(&self, people: &[PersonId], window: Span, minutes: u32) -> Result<Vec<Span>> {
        if minutes == 0 {
            return Err(Error::Invalid("length must be at least one minute".into()));
        }
        let mut common = vec![window];
        for p in people {
            common = intersect(&common, &self.free(p, window, None)?);
        }
        let len = i64::from(minutes) * 60;
        let mut out = Vec::new();
        for span in common {
            let mut s = span.start();
            while s.plus(len) <= span.end() {
                out.push(Span::new(s, s.plus(len)).expect("positive length"));
                s = s.plus(len);
            }
        }
        Ok(out)
    }

    fn create_event(&mut self, calendar: &CalendarId, new: NewEvent) -> Result<Event> {
        if !self.calendars.contains_key(calendar) {
            return nf("calendar", calendar);
        }
        let id: EventId = self.id("e");
        let uid = new.uid.unwrap_or_else(|| format!("{id}@standin.invalid"));
        if uid.is_empty() {
            return Err(Error::Invalid("empty uid".into()));
        }
        if self
            .events
            .values()
            .any(|e| &e.calendar == calendar && e.uid == uid)
        {
            return Err(Error::Conflict(format!("uid {uid} exists in {calendar}")));
        }
        let event = Event {
            id: id.clone(),
            calendar: calendar.clone(),
            uid,
            sequence: 0,
            title: new.title,
            when: new.when,
            location: new.location,
            description: new.description,
            status: new.status,
            transparency: new.transparency,
            organizer: new.organizer,
            participants: new.participants,
            recurrence: new.recurrence,
        };
        self.events.insert(id, event.clone());
        self.emit(Change::EventCreated {
            event: event.clone(),
        });
        Ok(event)
    }

    fn update_event(&mut self, mut event: Event) -> Result<Event> {
        let Some(old) = self.events.get(&event.id) else {
            return nf("event", &event.id);
        };
        if old.calendar != event.calendar || old.uid != event.uid {
            return Err(Error::Invalid(
                "calendar and uid of an event are fixed".into(),
            ));
        }
        if old.sequence != event.sequence {
            return Err(Error::Conflict(format!(
                "event {} changed meanwhile (sequence {} is not {})",
                event.id, event.sequence, old.sequence
            )));
        }
        event.sequence += 1;
        self.events.insert(event.id.clone(), event.clone());
        self.emit(Change::EventUpdated {
            event: event.clone(),
        });
        Ok(event)
    }

    /// The moves of a booking that becomes confirmed: its place and event.
    fn settle(&mut self, booking: &mut Booking) -> Result<()> {
        let ty = self.types.get(&booking.meeting_type).cloned();
        let Some(ty) = ty else {
            return nf("meeting type", &booking.meeting_type);
        };
        if booking.place == Place::Generated {
            booking.place = Place::Link(format!("https://standin.invalid/place/{}", booking.id));
        }
        let location = match &booking.place {
            Place::Address(s) | Place::Link(s) => Some(s.clone()),
            Place::Unset | Place::Generated => None,
        };
        let organizer = self.people.get(&booking.host).map(|p| p.address.clone());
        let span = booking.span();
        let mut new = NewEvent::simple(
            &format!("{} with {}", ty.title, booking.guest.name),
            When::timed(
                booking.start.clone(),
                ZonedTime {
                    at: span.end(),
                    zone: booking.start.zone.clone(),
                },
            )?,
        );
        new.location = location;
        new.organizer = organizer;
        new.participants = vec![Participant {
            address: booking.guest.address.clone(),
            name: Some(booking.guest.name.clone()),
            kind: UserKind::Individual,
            status: PartStat::Accepted,
        }];
        let event = self.create_event(&ty.calendar, new)?;
        booking.event = Some(event.id);
        booking.status = BookingStatus::Confirmed;
        Ok(())
    }

    fn booking_in(&self, id: &BookingId, allowed: &[BookingStatus]) -> Result<Booking> {
        let Some(b) = self.bookings.get(id) else {
            return nf("booking", id);
        };
        if allowed.contains(&b.status) {
            Ok(b.clone())
        } else {
            Err(Error::Conflict(format!("booking {id} is {:?}", b.status)))
        }
    }
}

impl Memory {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets the stand-in's clock (the time stamped on change envelopes).
    pub fn set_now(&self, now: Instant) {
        self.lock().now = now.unix();
    }

    /// Adds a person (in a real system, slot `u` derives people from the
    /// directory).
    pub fn add_person(&self, name: &str, address: Address, zone: Zone) -> Person {
        let mut i = self.lock();
        let person = Person {
            id: i.id("p"),
            name: name.to_owned(),
            address,
            zone,
        };
        i.people.insert(person.id.clone(), person.clone());
        person
    }

    /// Adds a meeting type (in a real system, slot `p` applies them from a
    /// declaration).
    pub fn add_meeting_type(
        &self,
        owner: &PersonId,
        title: &str,
        lengths: Lengths,
        place: Place,
        needs_approval: bool,
        calendar: &CalendarId,
    ) -> Result<MeetingType> {
        let mut i = self.lock();
        if !i.people.contains_key(owner) {
            return nf("person", owner);
        }
        if i.calendars.get(calendar).map(|c| &c.owner) != Some(owner) {
            return Err(Error::Invalid(
                "a meeting type writes into its owner's calendar".into(),
            ));
        }
        let ty = MeetingType {
            id: i.id("t"),
            owner: owner.clone(),
            title: title.to_owned(),
            lengths,
            place,
            needs_approval,
            calendar: calendar.clone(),
        };
        i.types.insert(ty.id.clone(), ty.clone());
        Ok(ty)
    }

    /// Records a credential state (slot `k` reads it).
    pub fn set_credentials(&self, owner: &PersonId, credentials: Vec<Credential>) {
        self.lock().credentials.insert(owner.clone(), credentials);
    }

    /// Every change emitted so far, in order.
    pub fn changes(&self) -> Vec<Change> {
        self.lock()
            .journal
            .iter()
            .map(|e| e.change.clone())
            .collect()
    }
}

impl CalendarStore for Memory {
    fn calendars(&self, owner: &PersonId) -> Result<Vec<Calendar>> {
        let i = self.lock();
        if !i.people.contains_key(owner) {
            return nf("person", owner);
        }
        Ok(i.calendars
            .values()
            .filter(|c| &c.owner == owner)
            .cloned()
            .collect())
    }

    fn create_calendar(&self, owner: &PersonId, name: &str) -> Result<Calendar> {
        let mut i = self.lock();
        if !i.people.contains_key(owner) {
            return nf("person", owner);
        }
        if name.trim().is_empty() {
            return Err(Error::Invalid("a calendar needs a name".into()));
        }
        let cal = Calendar {
            id: i.id("k"),
            owner: owner.clone(),
            name: name.to_owned(),
        };
        i.calendars.insert(cal.id.clone(), cal.clone());
        Ok(cal)
    }

    fn event(&self, id: &EventId) -> Result<Event> {
        match self.lock().events.get(id) {
            Some(e) => Ok(e.clone()),
            None => nf("event", id),
        }
    }

    fn events(&self, calendar: &CalendarId, window: Span) -> Result<Vec<Event>> {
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

    fn create_event(&self, calendar: &CalendarId, new: NewEvent) -> Result<Event> {
        self.lock().create_event(calendar, new)
    }

    fn update_event(&self, event: Event) -> Result<Event> {
        self.lock().update_event(event)
    }

    fn delete_event(&self, id: &EventId) -> Result<()> {
        let mut i = self.lock();
        let Some(e) = i.events.remove(id) else {
            return nf("event", id);
        };
        i.emit(Change::EventDeleted {
            event: e.id,
            calendar: e.calendar,
        });
        Ok(())
    }
}

impl Availability for Memory {
    fn working_hours(&self, person: &PersonId) -> Result<WorkingHours> {
        match self.lock().hours.get(person) {
            Some(h) => Ok(h.clone()),
            None => nf("working hours of", person),
        }
    }

    fn set_working_hours(&self, hours: WorkingHours) -> Result<()> {
        let mut i = self.lock();
        if !i.people.contains_key(&hours.owner) {
            return nf("person", &hours.owner);
        }
        let windows = hours.weekly.iter().map(|w| (w.from, w.to)).chain(
            hours
                .overrides
                .iter()
                .flat_map(|o| o.windows.iter().copied()),
        );
        for (from, to) in windows {
            if from >= to {
                return Err(Error::Invalid(
                    "a working window must end after it starts".into(),
                ));
            }
        }
        i.hours.insert(hours.owner.clone(), hours);
        Ok(())
    }

    fn free_busy(&self, person: &PersonId, window: Span) -> Result<FreeBusy> {
        let i = self.lock();
        if !i.people.contains_key(person) {
            return nf("person", person);
        }
        Ok(FreeBusy {
            owner: person.clone(),
            window,
            busy: i.busy(person, window, None),
        })
    }

    fn find_time(&self, people: &[PersonId], window: Span, minutes: u32) -> Result<Vec<Span>> {
        self.lock().find_time(people, window, minutes)
    }
}

impl Bookings for Memory {
    fn meeting_types(&self, owner: &PersonId) -> Result<Vec<MeetingType>> {
        Ok(self
            .lock()
            .types
            .values()
            .filter(|t| &t.owner == owner)
            .cloned()
            .collect())
    }

    fn slots(&self, ty: &MeetingTypeId, window: Span, minutes: Option<u32>) -> Result<Vec<Span>> {
        let i = self.lock();
        let Some(t) = i.types.get(ty) else {
            return nf("meeting type", ty);
        };
        let m = minutes.unwrap_or(t.lengths.default_minutes());
        if !t.lengths.offers(m) {
            return Err(Error::Invalid(format!("length {m} is not offered")));
        }
        i.find_time(std::slice::from_ref(&t.owner), window, m)
    }

    fn book(&self, req: BookingRequest) -> Result<Booking> {
        let mut i = self.lock();
        let Some(t) = i.types.get(&req.meeting_type).cloned() else {
            return nf("meeting type", &req.meeting_type);
        };
        let m = req.length_minutes.unwrap_or(t.lengths.default_minutes());
        if !t.lengths.offers(m) {
            return Err(Error::Invalid(format!("length {m} is not offered")));
        }
        let mut booking = Booking {
            id: i.id("b"),
            meeting_type: t.id.clone(),
            host: t.owner.clone(),
            guest: req.guest,
            start: req.start,
            length_minutes: m,
            status: BookingStatus::Requested,
            place: t.place.clone(),
            event: None,
        };
        let span = booking.span();
        if !i
            .free(&t.owner, span, None)?
            .iter()
            .any(|f| f.contains(span))
        {
            return Err(Error::Conflict("that time is not free".into()));
        }
        if t.needs_approval {
            i.bookings.insert(booking.id.clone(), booking.clone());
            i.emit(Change::BookingRequested {
                booking: booking.clone(),
            });
        } else {
            i.settle(&mut booking)?;
            i.bookings.insert(booking.id.clone(), booking.clone());
            i.emit(Change::BookingConfirmed {
                booking: booking.clone(),
            });
        }
        Ok(booking)
    }

    fn booking(&self, id: &BookingId) -> Result<Booking> {
        match self.lock().bookings.get(id) {
            Some(b) => Ok(b.clone()),
            None => nf("booking", id),
        }
    }

    fn confirm(&self, id: &BookingId) -> Result<Booking> {
        let mut i = self.lock();
        let mut b = i.booking_in(id, &[BookingStatus::Requested])?;
        i.settle(&mut b)?;
        i.bookings.insert(b.id.clone(), b.clone());
        i.emit(Change::BookingConfirmed { booking: b.clone() });
        Ok(b)
    }

    fn decline(&self, id: &BookingId) -> Result<Booking> {
        let mut i = self.lock();
        let mut b = i.booking_in(id, &[BookingStatus::Requested])?;
        b.status = BookingStatus::Declined;
        i.bookings.insert(b.id.clone(), b.clone());
        i.emit(Change::BookingDeclined { booking: b.clone() });
        Ok(b)
    }

    fn cancel(&self, id: &BookingId, by: Party) -> Result<Booking> {
        let mut i = self.lock();
        let mut b = i.booking_in(id, &[BookingStatus::Requested, BookingStatus::Confirmed])?;
        b.status = BookingStatus::Cancelled;
        if let Some(e) = b.event.as_ref().and_then(|e| i.events.get(e)).cloned() {
            let mut e = e;
            e.status = EventStatus::Cancelled;
            i.update_event(e)?;
        }
        i.bookings.insert(b.id.clone(), b.clone());
        i.emit(Change::BookingCancelled {
            booking: b.clone(),
            by,
        });
        Ok(b)
    }

    fn reschedule(&self, id: &BookingId, start: ZonedTime) -> Result<Booking> {
        let mut i = self.lock();
        let mut b = i.booking_in(id, &[BookingStatus::Requested, BookingStatus::Confirmed])?;
        let previous = b.span();
        b.start = start;
        let span = b.span();
        if !i
            .free(&b.host, span, Some(id))?
            .iter()
            .any(|f| f.contains(span))
        {
            return Err(Error::Conflict("that time is not free".into()));
        }
        if let Some(e) = b.event.as_ref().and_then(|e| i.events.get(e)).cloned() {
            let mut e = e;
            e.when = When::timed(
                b.start.clone(),
                ZonedTime {
                    at: span.end(),
                    zone: b.start.zone.clone(),
                },
            )?;
            i.update_event(e)?;
        }
        i.bookings.insert(b.id.clone(), b.clone());
        i.emit(Change::BookingRescheduled {
            booking: b.clone(),
            previous,
        });
        Ok(b)
    }
}

impl ChangeSink for Memory {
    fn publish(&self, envelope: &Envelope) -> Result<()> {
        self.append(envelope)
    }
}

impl Journal for Memory {
    fn append(&self, envelope: &Envelope) -> Result<()> {
        let mut i = self.lock();
        match i.journal.iter().find(|e| e.id == envelope.id) {
            Some(e) if e == envelope => Ok(()),
            Some(_) => Err(Error::Conflict(format!(
                "change {} exists with other content",
                envelope.id
            ))),
            None => {
                i.journal.push(envelope.clone());
                Ok(())
            }
        }
    }

    fn read(&self, after: Option<&ChangeId>, limit: usize) -> Result<Vec<Envelope>> {
        let i = self.lock();
        let start = match after {
            None => 0,
            Some(id) => match i.journal.iter().position(|e| &e.id == id) {
                Some(p) => p + 1,
                None => return nf("change", id),
            },
        };
        Ok(i.journal.iter().skip(start).take(limit).cloned().collect())
    }
}

impl Gateway for Memory {
    fn links(&self, owner: &PersonId) -> Result<Vec<SyncLink>> {
        Ok(self.lock().links.get(owner).cloned().unwrap_or_default())
    }

    fn set_links(&self, owner: &PersonId, links: Vec<SyncLink>) -> Result<()> {
        let mut i = self.lock();
        if !i.people.contains_key(owner) {
            return nf("person", owner);
        }
        let sources: HashSet<&CalendarRef> = links.iter().map(|l| &l.from).collect();
        for l in &links {
            if l.from == l.to {
                return Err(Error::Invalid(
                    "a link may not copy a calendar into itself".into(),
                ));
            }
            if sources.contains(&l.to) {
                return Err(Error::Invalid(
                    "a destination may not also be a source (copy of a copy)".into(),
                ));
            }
            if let CalendarRef::Ours(c) = &l.from
                && i.calendars.get(c).map(|c| &c.owner) != Some(owner)
            {
                return Err(Error::Invalid(format!("calendar {c} is not the owner's")));
            }
        }
        i.links.insert(owner.clone(), links);
        Ok(())
    }
}

impl Keys for Memory {
    fn credentials(&self, owner: &PersonId) -> Result<Vec<Credential>> {
        Ok(self
            .lock()
            .credentials
            .get(owner)
            .cloned()
            .unwrap_or_default())
    }
}

impl Notify for Memory {
    fn add_reminder(&self, reminder: Reminder) -> Result<()> {
        let mut i = self.lock();
        if !i.events.contains_key(&reminder.event) {
            return nf("event", &reminder.event);
        }
        i.reminders.insert(reminder.id.clone(), reminder);
        Ok(())
    }

    fn remove_reminder(&self, id: &ReminderId) -> Result<()> {
        match self.lock().reminders.remove(id) {
            Some(_) => Ok(()),
            None => nf("reminder", id),
        }
    }

    fn due(&self, window: Span) -> Result<Vec<Due>> {
        let i = self.lock();
        let mut out = Vec::new();
        for r in i.reminders.values() {
            let at = match r.trigger {
                Trigger::At(t) => t,
                Trigger::BeforeStart(s) => match i.events.get(&r.event) {
                    Some(e) => i.event_span(e).start().plus(-i64::from(s)),
                    None => continue,
                },
            };
            if window.start() <= at && at < window.end() {
                out.push(Due {
                    reminder: r.clone(),
                    at,
                });
            }
        }
        out.sort_by_key(|d| d.at);
        Ok(out)
    }
}

/// The stand-in's declaration for slot `p`: the calendars one person must
/// have, by name. Calendars it does not name are left alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredCalendars {
    pub owner: PersonId,
    pub names: Vec<String>,
}

impl Plan for Memory {
    type Declaration = DeclaredCalendars;

    fn drift(&self, d: &DeclaredCalendars) -> Result<Vec<Drift>> {
        let have: Vec<String> = self
            .calendars(&d.owner)?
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

    fn apply(&self, d: &DeclaredCalendars) -> Result<Vec<Drift>> {
        let drift = self.drift(d)?;
        for item in &drift {
            if let Some(name) = &item.declared {
                self.create_calendar(&d.owner, name)?;
            }
        }
        Ok(drift)
    }
}

impl Resources for Memory {
    fn resources(&self) -> Result<Vec<Resource>> {
        Ok(self.lock().resources.clone())
    }

    fn add_resource(&self, name: &str, kind: ResourceKind, address: Address) -> Result<Resource> {
        let mut i = self.lock();
        if i.resources.iter().any(|r| r.address == address) {
            return Err(Error::Conflict(format!(
                "address {} is taken",
                address.as_str()
            )));
        }
        let r = Resource {
            id: i.id("r"),
            name: name.to_owned(),
            kind,
            address,
        };
        i.resources.push(r.clone());
        Ok(r)
    }
}

impl Sharing for Memory {
    fn grants(&self, calendar: &CalendarId) -> Result<Vec<Grant>> {
        let i = self.lock();
        if !i.calendars.contains_key(calendar) {
            return nf("calendar", calendar);
        }
        Ok(i.grants
            .iter()
            .filter(|g| &g.calendar == calendar)
            .cloned()
            .collect())
    }

    fn grant(&self, grant: Grant) -> Result<()> {
        let mut i = self.lock();
        let Some(cal) = i.calendars.get(&grant.calendar) else {
            return nf("calendar", &grant.calendar);
        };
        if cal.owner == grant.person {
            return Err(Error::Invalid("the owner needs no grant".into()));
        }
        if !i.people.contains_key(&grant.person) {
            return nf("person", &grant.person);
        }
        i.grants
            .retain(|g| !(g.calendar == grant.calendar && g.person == grant.person));
        i.grants.push(grant.clone());
        i.emit(Change::SharingChanged {
            calendar: grant.calendar,
            person: grant.person,
            access: Some(grant.access),
        });
        Ok(())
    }

    fn revoke(&self, calendar: &CalendarId, person: &PersonId) -> Result<()> {
        let mut i = self.lock();
        let before = i.grants.len();
        i.grants
            .retain(|g| !(&g.calendar == calendar && &g.person == person));
        if i.grants.len() == before {
            return nf("grant for", person);
        }
        i.emit(Change::SharingChanged {
            calendar: calendar.clone(),
            person: person.clone(),
            access: None,
        });
        Ok(())
    }
}

impl Directory for Memory {
    fn people(&self) -> Result<Vec<Person>> {
        Ok(self.lock().people.values().cloned().collect())
    }

    fn person(&self, id: &PersonId) -> Result<Person> {
        match self.lock().people.get(id) {
            Some(p) => Ok(p.clone()),
            None => nf("person", id),
        }
    }
}

impl Exchange for Memory {
    fn send(&self, inv: &Invitation) -> Result<()> {
        let mut i = self.lock();
        if inv.to.is_empty() {
            return Err(Error::Invalid("an invitation needs a recipient".into()));
        }
        if let Some(max) = i
            .sent
            .iter()
            .filter(|s| s.uid == inv.uid)
            .map(|s| s.sequence)
            .max()
            && inv.sequence < max
        {
            return Err(Error::Conflict(format!(
                "sequence {} is older than {max}",
                inv.sequence
            )));
        }
        i.sent.push(inv.clone());
        i.emit(Change::InvitationSent {
            invitation: inv.clone(),
        });
        Ok(())
    }

    fn history(&self, uid: &str) -> Result<Vec<Invitation>> {
        Ok(self
            .lock()
            .sent
            .iter()
            .filter(|s| s.uid == uid)
            .cloned()
            .collect())
    }
}

impl Zones for Memory {
    fn offset(&self, zone: &Zone, _at: Instant) -> Result<i32> {
        match fixed_offset(zone) {
            Some(o) => Ok(o),
            None => nf("zone", zone),
        }
    }
}

impl Agent for Memory {
    fn tools(&self) -> Result<Vec<ToolSpec>> {
        Ok(vec![ToolSpec {
            name: "contract_version".into(),
            description: "The calendar contract version this implementation passes.".into(),
            input_schema: r#"{"type":"object"}"#.into(),
        }])
    }

    fn call(&self, tool: &str, _input: &str) -> Result<String> {
        match tool {
            "contract_version" => Ok(format!(r#"{{"version":"{CONTRACT_VERSION}"}}"#)),
            _ => nf("tool", tool),
        }
    }
}

impl Check for Memory {
    fn name(&self) -> &str {
        "standin"
    }

    fn run(&self) -> Outcome {
        Outcome::Pass
    }
}

impl crate::contract::Seed for Memory {
    fn seed_person(&self, name: &str, address: &str) -> Person {
        let address = Address::parse(address).expect("seed address");
        self.add_person(name, address, Zone::utc())
    }

    fn seed_meeting_type(
        &self,
        owner: &PersonId,
        lengths: Lengths,
        place: Place,
        needs_approval: bool,
        calendar: &CalendarId,
    ) -> MeetingType {
        self.add_meeting_type(owner, "Talk", lengths, place, needs_approval, calendar)
            .expect("seed meeting type")
    }

    fn emitted(&self) -> Vec<Change> {
        self.changes()
    }
}
