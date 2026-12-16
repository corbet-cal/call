# call: the calendar family's contract

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

`call` is the library piece of the calendar family (`cal` + `l`). It runs
nothing. It holds what every other piece of the family, and every system
built on calendars, agrees on: the house convention as this family
implements it, the nouns, the operations of each slot, the events, and the
tests that prove an implementation keeps them.

## The model in one page

```
 Layer 0  standards     UUIDv7 · RFC 9557 time · addr-spec / E.164 · JSCalendar
                        and JMAP for Calendars · CloudEvents · RFC 9457 ·
                        MCP · JSON Schema   (CONVENTIONS.md)
             ^ every form below is one of these, or an extension of one
 Layer 1  this crate    convention modules · nouns · CalendarStore ·
                        one module per slot a..z · events · stand-in ·
                        contract tests
             ^ every other piece speaks only this
 Layer 2  slot pieces   cala .. calz: each implements or uses its operations.
                        A slot a product serves has an ADAPTER to it, with a
                        durable id map.
             ^ only an adapter speaks to a product
 Layer 3  products      adopted products behind the adapters. Replaceable
                        without touching layer 1.
```

Rules:

1. **Families share a convention, not a library.** `CONVENTIONS.md` and the
   example files in `conventions/examples/` are the shared thing. This
   crate implements them in `src/convention/` and tests itself against the
   examples; another family implements them again in its own library piece.
2. **No Person noun.** A person belongs to the relationships family. The
   calendar holds a person id or a party (a person id, or an address and
   name as given). Personal fields never enter events and are erasable by
   person or address (`store::PersonalData`).
3. **Families call each other's published operations and react to each
   other's events.** The booking slot calls a `PlaceProvider` (the studio)
   and `Payments` (the money family); the exchange slot sends through
   `MailSend` (the mail family). Their events arrive through slot `h`.
4. **A process lives in the family whose outcome it is.** It is plain
   functions reacting to envelopes; `tests/chain.rs` runs a paid, recorded
   consultation from the booking slot and prints the chain from the
   envelopes' causes.
5. **Every operation is a useful primitive**: small, safe to repeat (an
   idempotency key), refusing in one shape, previewable when consequential.
6. **Every interface has contract tests** (`contract`), generic over the
   trait and async. The stand-in (`memory::Memory`, tests only) passes all
   of them; an adapter passes the same ones against its product.

## The slots

| | promise | state |
|---|---|---|
| a | agents and people use the family's operations through one MCP manifest, within a grant, with previews and approvals | draft |
| b | meeting types are booked, directly or through an offer; bookings move requested → confirmed / declined / expired / cancelled | draft |
| c | checks and canaries prove the family works | draft |
| d | the desktop bar shows what is next | unstable |
| e | the outbox: every envelope is published once | draft |
| f | working hours, free/busy, finding a common time | draft |
| g | declared links copy outside calendars in and ours out | draft |
| h | other families' envelopes arrive and are handled once each | draft |
| i | calendars come in from files and old systems | unstable |
| j | our own lasting record of the envelopes | draft |
| k | the state of credentials for outside calendars, never values | draft |
| l | this crate: the convention, nouns, `CalendarStore`, erasure | no trait of its own |
| m | health and counts | unstable |
| n | reminders reach people (delivered by the mail family) | draft |
| o | read-only calendars we publish | unstable |
| p | a declared state is applied, drift reported | draft |
| q | work waits its turn and is retried | unstable |
| r | rooms and equipment as calendar users | unstable |
| s | calendars shared at a level of access | draft |
| t | to-dos with dates | unstable |
| u | which of our members get which calendars and rights | draft |
| v | duplicates and lost invitations are found | unstable |
| w | calendars in a browser | unstable |
| x | invitations to and from outside (iTIP), carried by the mail family | draft |
| y | the reasons: prose, not code | no trait |
| z | time zone rules | draft |

*Draft* means the operations exist and are tested but may change before
1.0. *Unstable* means only the promise is written down; operations are
written when something first needs them.

## Use

```rust
use call::contract::{self, block_on};
use call::memory::Memory;

block_on(contract::booking(&Memory::new())); // panics on the first broken rule
```

An adapter crate implements the traits on its client type, implements
`contract::Seed` for its test setup, and awaits the same `contract::*`
suites on its own runtime.

## Dependencies

| Crate | Why |
|---|---|
| `serde` | the wire format of the contract is JSON |
| `serde_json` | the same; envelope data and agent inputs are JSON values |
| `getrandom` | the random bits of the UUIDs we mint |

## Licence

LGPL-3.0-only WITH LGPL-3.0-linking-exception; see [LICENSE.md](LICENSE.md).
