# call: the calendar family's contract

`call` is the shared library of the calendar family (`cal` + `l`). It does
not run anything. It holds what every other piece of the family, and
every system built on calendars, agrees on: the nouns, the interfaces, the
change events, and the tests that prove an implementation keeps them.

## The model in one page

```
 Layer 0  standards     iCalendar (RFC 5545), CalDAV (RFC 4791), JMAP for
                        calendars, iTIP/iMIP (RFC 5546/6047), VAVAILABILITY
                        (RFC 7953), IANA time zones
             ^ the nouns map onto them without loss where they carry a concept
 Layer 1  this crate    nouns · CalendarStore · one trait per slot a..z ·
                        change events · in-memory stand-in · contract tests
             ^ every other piece speaks only this
 Layer 2  slot pieces   cala .. calz: each implements or uses its trait.
                        A slot a product serves today has an ADAPTER to it;
                        a slot nothing serves yet uses the stand-in.
             ^ only an adapter speaks to a product, over its network interface
 Layer 3  cores         adopted products behind the adapters (a booking
                        service, a calendar sync app, a mail server with
                        calendars). Replaceable without touching layer 1.
```

Rules:

1. **Our ids everywhere.** Every noun carries an id of ours (`id`). An
   adapter keeps the map to the product's ids. The standards' own id, the
   iCalendar `UID`, is kept as a field because invitations travel on it.
2. **One time form.** A UTC [`Instant`](src/time.rs) plus an IANA zone name.
   All-day events are dates, not instants. The rules of a zone belong to
   slot `z`.
3. **Hooks are change events.** A slot emits `Change`s (`booking.confirmed`,
   `event.updated`, ...) through slot `e`; slot `j` keeps them as our own
   record. Other systems consume these, never a product's webhooks.
4. **Plug-in points are traits too.** The booking slot asks a
   `PlaceProvider` for a meeting link; whoever runs meetings implements it.
5. **Between families only three things cross:** the nouns, the change
   events (`e`) and the agent interface (`a`).
6. **Every interface has contract tests** (`contract`), generic over the
   trait. The stand-in (`memory::Memory`) passes all of them; an adapter
   passes the same ones against its product.

## The slots

| | promise | state |
|---|---|---|
| a | agents use the family through named tools (MCP shape) | draft |
| b | meeting types are booked; bookings move requested → confirmed / declined / expired / cancelled | draft |
| c | checks and canaries prove the family works | draft |
| d | the desktop bar shows what is next | unstable |
| e | changes are published for other systems | draft |
| f | working hours, free/busy, finding a common time | draft |
| g | declared links copy outside calendars in and ours out | draft |
| h | things elsewhere create events | unstable |
| i | calendars come in from files and old systems | unstable |
| j | our own lasting record of changes | draft |
| k | the state of credentials for outside calendars, never values | draft |
| l | this crate: nouns, `CalendarStore`, the contract | no trait of its own |
| m | health and counts | unstable |
| n | reminders reach people | draft |
| o | read-only calendars we publish | unstable |
| p | a declared state is applied, drift reported | draft |
| q | work waits its turn and is retried | unstable |
| r | rooms and equipment as calendar users | draft |
| s | calendars shared at a level of access | draft |
| t | to-dos with dates | unstable |
| u | who the people are | draft |
| v | duplicates and lost invitations are found | unstable |
| w | calendars in a browser | unstable |
| x | invitations to and from outside (iTIP) | draft |
| y | the reasons: prose, not code | no trait |
| z | time zone rules | draft |

*Draft* means the operations exist and are tested but may change before
1.0. *Unstable* means only the promise is written down; such a trait gains
operations when the slot is first used.

## Use

```rust
use call::memory::Memory;
use call::contract;

let m = Memory::new();
contract::booking(&m); // panics on the first broken rule
```

An adapter crate implements the traits on its client type, implements
`contract::Seed` for its test setup, and calls the same `contract::*`
functions in its own tests.

## Not decided yet

The synchronous trait methods, the wire format of change events,
recurrence expansion, floating times, and several fields (meeting type
questions, buffers, notice limits, team hosts, prices) are left out on
purpose until they are decided; a wrong field costs more than a missing one.

## Licence

LGPL-3.0-only WITH LGPL-3.0-linking-exception; see [LICENSE.md](LICENSE.md).
