//! How callers, people and agents use a family's operations.
//!
//! The owner's ruling (`CONVENTIONS.md`):
//! * the manifest is a Model Context Protocol (MCP) `tools/list` result:
//!   each tool has `name`, `description`, `inputSchema` and `outputSchema`
//!   (JSON Schema) and the MCP tool annotations (`readOnlyHint`,
//!   `destructiveHint`, `idempotentHint`, `openWorldHint`); our effect class
//!   has no MCP member and travels in the tool's `_meta` as `effect`;
//! * a refusal is an RFC 9457 problem details object; our codes are its
//!   problem types, the approval id an extension member;
//! * the idempotency key follows the IETF `Idempotency-Key` draft (an opaque
//!   string chosen by the caller; a UUID is recommended).
//!
//! * Each family's `a` slot publishes a [`Manifest`]: operations named
//!   `<family>.<slot>.<verb>`, each with its input and output (JSON Schema)
//!   and an [`Effect`] class.
//! * A caller acts for a person within a [`Grant`]. Every operation that
//!   changes something takes a [`Context`]: the actor, the cause, the
//!   process run and an [`IdempotencyKey`], so it is safe to repeat.
//! * Every refusal has one shape: [`Refusal`].
//! * An operation above `propose` is consequential: it offers a
//!   [`Preview`] that changes nothing.
//! * An approval is a step of its own: the refused call returns
//!   `needs_approval` with an approval id; a person gives or refuses it in a
//!   separate call.

use super::Result;
use super::envelope::{Actor, Cause, EnvelopeId, RunId, check_operation};
use super::id::Id;
use super::party::PersonId;
use super::time::Instant;
use serde::{Deserialize, Serialize};
use std::fmt;

crate::kind!(ApprovalKind, "approval");

/// The id of an approval request.
pub type ApprovalId = Id<ApprovalKind>;

/// What an operation may do, from least to most consequential.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    /// Reads; changes nothing.
    Read,
    /// Writes a proposal that waits for a person; changes nothing else.
    Propose,
    /// Changes our own state.
    Act,
    /// Reaches someone outside (a mail, an invitation, a message).
    SendOutside,
    /// Spends or moves money.
    Spend,
}

impl Effect {
    /// Above `propose`: needs a preview.
    pub fn is_consequential(self) -> bool {
        self > Effect::Propose
    }
}

/// The refusal codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// The caller's grant does not cover this.
    NotAllowed,
    /// A person must approve first; `approval` names the request.
    NeedsApproval,
    /// The input breaks a rule.
    Invalid,
    /// The input names a thing that does not exist.
    NotFound,
    /// Valid, but collides with the current state (a taken time, a stale
    /// sequence, a repeated key with other input).
    Conflict,
    /// The family cannot answer now; repeating later may succeed.
    Unavailable,
}

/// The one refusal shape. JSON: an RFC 9457 problem details object,
/// `{"type": "/problems/<code>", "title", "status", "detail", "approval"?}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Problem", into = "Problem")]
pub struct Refusal {
    pub code: Code,
    pub reason: String,
    pub approval: Option<ApprovalId>,
}

const CODES: [(Code, &str, u16, &str); 6] = [
    (Code::NotAllowed, "not-allowed", 403, "Not allowed"),
    (Code::NeedsApproval, "needs-approval", 403, "Needs approval"),
    (Code::Invalid, "invalid", 422, "Invalid input"),
    (Code::NotFound, "not-found", 404, "Not found"),
    (Code::Conflict, "conflict", 409, "Conflict"),
    (Code::Unavailable, "unavailable", 503, "Unavailable"),
];

/// The problem type URI of a code (a relative reference until the owner
/// names a published base).
pub fn problem_type(code: Code) -> String {
    let (_, slug, _, _) = CODES.iter().find(|c| c.0 == code).expect("every code");
    format!("/problems/{slug}")
}

/// RFC 9457 problem details, with `approval` as an extension member.
#[derive(Serialize, Deserialize)]
struct Problem {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    status: u16,
    detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approval: Option<ApprovalId>,
}

impl From<Refusal> for Problem {
    fn from(r: Refusal) -> Problem {
        let (_, _, status, title) = CODES.iter().find(|c| c.0 == r.code).expect("every code");
        Problem {
            kind: problem_type(r.code),
            title: (*title).to_owned(),
            status: *status,
            detail: r.reason,
            approval: r.approval,
        }
    }
}

impl TryFrom<Problem> for Refusal {
    type Error = Refusal;
    fn try_from(p: Problem) -> Result<Refusal> {
        let Some((code, _, status, _)) = CODES.iter().find(|c| problem_type(c.0) == p.kind) else {
            return Err(Refusal::invalid(format!(
                "unknown problem type {:?}",
                p.kind
            )));
        };
        if *status != p.status {
            return Err(Refusal::invalid(format!(
                "problem type {} has status {status}, not {}",
                p.kind, p.status
            )));
        }
        let r = Refusal {
            code: *code,
            reason: p.detail,
            approval: p.approval,
        };
        r.check()?;
        Ok(r)
    }
}

impl Refusal {
    fn of(code: Code, reason: impl Into<String>) -> Self {
        Refusal {
            code,
            reason: reason.into(),
            approval: None,
        }
    }
    pub fn not_allowed(reason: impl Into<String>) -> Self {
        Self::of(Code::NotAllowed, reason)
    }
    pub fn needs_approval(approval: ApprovalId, reason: impl Into<String>) -> Self {
        Refusal {
            code: Code::NeedsApproval,
            reason: reason.into(),
            approval: Some(approval),
        }
    }
    pub fn invalid(reason: impl Into<String>) -> Self {
        Self::of(Code::Invalid, reason)
    }
    pub fn not_found(reason: impl Into<String>) -> Self {
        Self::of(Code::NotFound, reason)
    }
    pub fn conflict(reason: impl Into<String>) -> Self {
        Self::of(Code::Conflict, reason)
    }
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::of(Code::Unavailable, reason)
    }

    /// An approval id is present exactly when the code is
    /// `needs_approval`; the reason is not blank.
    pub fn check(&self) -> Result<()> {
        if (self.code == Code::NeedsApproval) != self.approval.is_some() {
            return Err(Refusal::invalid(
                "a refusal names an approval exactly when it needs one",
            ));
        }
        if self.reason.trim().is_empty() {
            return Err(Refusal::invalid("a refusal gives a reason"));
        }
        Ok(())
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = serde_json::to_value(self.code).unwrap_or_default();
        write!(f, "{}: {}", code.as_str().unwrap_or("?"), self.reason)
    }
}

impl std::error::Error for Refusal {}

/// The key that makes a call safe to repeat: the same key with the same
/// input gives the same answer and acts once; the same key with other input
/// is a `conflict`. 1 to 128 printable ASCII characters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    pub fn new(s: &str) -> Result<Self> {
        if (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()) {
            Ok(IdempotencyKey(s.to_owned()))
        } else {
            Err(Refusal::invalid(format!(
                "idempotency key {s:?}: 1 to 128 printable ASCII characters"
            )))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// A key for a step taken on behalf of this one (stable on repeat).
    pub fn derive(&self, step: &str) -> Self {
        let s = format!("{}/{step}", self.0);
        IdempotencyKey(s.chars().take(128).collect())
    }
}

impl TryFrom<String> for IdempotencyKey {
    type Error = Refusal;
    fn try_from(s: String) -> Result<Self> {
        IdempotencyKey::new(&s)
    }
}

impl From<IdempotencyKey> for String {
    fn from(k: IdempotencyKey) -> String {
        k.0
    }
}

/// What every changing call carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    pub actor: Actor,
    pub cause: Cause,
    pub run: Option<RunId>,
    pub key: IdempotencyKey,
}

impl Context {
    /// The context of a reaction to an envelope: same run, the envelope as
    /// cause, a key derived from the envelope id so a repeated delivery acts
    /// once.
    pub fn reacting(actor: Actor, to: &super::envelope::Envelope, step: &str) -> Self {
        Context {
            actor,
            cause: Cause::Event(to.id),
            run: to.run,
            key: IdempotencyKey(format!("{}/{step}", to.id)),
        }
    }

    /// The same context for a sub-step (a call to another family made while
    /// serving this one).
    pub fn step(&self, step: &str) -> Self {
        Context {
            key: self.key.derive(step),
            ..self.clone()
        }
    }

    /// The envelope this call reacts to, if any.
    pub fn cause_event(&self) -> Option<&EnvelopeId> {
        match &self.cause {
            Cause::Event(e) => Some(e),
            Cause::Outside(_) => None,
        }
    }
}

/// One operation in a manifest: an MCP tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Tool", into = "Tool")]
pub struct OperationSpec {
    /// `<family>.<slot>.<verb>`.
    pub name: String,
    pub summary: String,
    pub effect: Effect,
    /// The operation may remove or overwrite something (MCP
    /// `destructiveHint`).
    pub destructive: bool,
    /// JSON Schema of the input.
    pub input: serde_json::Value,
    /// JSON Schema of the output.
    pub output: serde_json::Value,
}

/// The MCP tool annotations.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Annotations {
    read_only_hint: bool,
    destructive_hint: bool,
    idempotent_hint: bool,
    open_world_hint: bool,
}

#[derive(Serialize, Deserialize)]
struct ToolMeta {
    effect: Effect,
}

/// An MCP tool definition.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    name: String,
    description: String,
    input_schema: serde_json::Value,
    output_schema: serde_json::Value,
    annotations: Annotations,
    #[serde(rename = "_meta")]
    meta: ToolMeta,
}

impl From<OperationSpec> for Tool {
    fn from(o: OperationSpec) -> Tool {
        Tool {
            name: o.name,
            description: o.summary,
            input_schema: o.input,
            output_schema: o.output,
            annotations: Annotations {
                read_only_hint: o.effect == Effect::Read,
                destructive_hint: o.destructive,
                // every changing call carries an idempotency key
                idempotent_hint: true,
                open_world_hint: matches!(o.effect, Effect::SendOutside | Effect::Spend),
            },
            meta: ToolMeta { effect: o.effect },
        }
    }
}

impl TryFrom<Tool> for OperationSpec {
    type Error = Refusal;
    fn try_from(t: Tool) -> Result<OperationSpec> {
        let a = &t.annotations;
        let e = t.meta.effect;
        if a.read_only_hint != (e == Effect::Read)
            || a.open_world_hint != matches!(e, Effect::SendOutside | Effect::Spend)
            || (e == Effect::Read && a.destructive_hint)
        {
            return Err(Refusal::invalid(format!(
                "tool {}: the annotations contradict the effect class",
                t.name
            )));
        }
        Ok(OperationSpec {
            name: t.name,
            summary: t.description,
            effect: e,
            destructive: a.destructive_hint,
            input: t.input_schema,
            output: t.output_schema,
        })
    }
}

/// What a family's `a` slot offers: an MCP `tools/list` result, with the
/// family and its contract version in `_meta`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ToolList", into = "ToolList")]
pub struct Manifest {
    pub family: String,
    /// The major version of the family's contract.
    pub contract: u16,
    pub operations: Vec<OperationSpec>,
}

#[derive(Serialize, Deserialize)]
struct ListMeta {
    family: String,
    contract: u16,
}

#[derive(Serialize, Deserialize)]
struct ToolList {
    tools: Vec<OperationSpec>,
    #[serde(rename = "_meta")]
    meta: ListMeta,
}

impl From<Manifest> for ToolList {
    fn from(m: Manifest) -> ToolList {
        ToolList {
            tools: m.operations,
            meta: ListMeta {
                family: m.family,
                contract: m.contract,
            },
        }
    }
}

impl TryFrom<ToolList> for Manifest {
    type Error = Refusal;
    fn try_from(t: ToolList) -> Result<Manifest> {
        let m = Manifest {
            family: t.meta.family,
            contract: t.meta.contract,
            operations: t.tools,
        };
        m.check()?;
        Ok(m)
    }
}

impl Manifest {
    /// Names well formed, of this family, unique; summaries not blank.
    pub fn check(&self) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for op in &self.operations {
            check_operation(&op.name)?;
            if op.name.split('.').next() != Some(self.family.as_str()) {
                return Err(Refusal::invalid(format!(
                    "operation {} is not of family {}",
                    op.name, self.family
                )));
            }
            if !seen.insert(op.name.as_str()) {
                return Err(Refusal::invalid(format!("operation {} twice", op.name)));
            }
            if op.summary.trim().is_empty() {
                return Err(Refusal::invalid(format!(
                    "operation {} has no summary",
                    op.name
                )));
            }
        }
        Ok(())
    }

    pub fn operation(&self, name: &str) -> Option<&OperationSpec> {
        self.operations.iter().find(|o| o.name == name)
    }
}

/// What a caller may do for a person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    #[serde(rename = "for")]
    pub for_person: PersonId,
    /// The effect classes granted.
    pub effects: Vec<Effect>,
    /// Only these operations, when given; else every operation of a granted
    /// effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operations: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Instant>,
}

/// What a grant says about one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    /// Not granted, but a person may approve this one call.
    NeedsApproval,
    NotAllowed,
}

impl Grant {
    /// Decides a call. The actor must act for the grant's person. An
    /// ungranted `send-outside` or `spend` needs approval; any other
    /// ungranted effect, a listed-out operation or an expired grant is not
    /// allowed.
    pub fn decide(&self, actor: &Actor, op: &OperationSpec, now: Instant) -> Decision {
        if actor.for_person() != Some(&self.for_person) {
            return Decision::NotAllowed;
        }
        if self.until.is_some_and(|u| now >= u) {
            return Decision::NotAllowed;
        }
        if let Some(ops) = &self.operations
            && !ops.iter().any(|o| o == &op.name)
        {
            return Decision::NotAllowed;
        }
        if self.effects.contains(&op.effect) {
            Decision::Allowed
        } else if matches!(op.effect, Effect::SendOutside | Effect::Spend) {
            Decision::NeedsApproval
        } else {
            Decision::NotAllowed
        }
    }
}

/// What a consequential call would do; producing it changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub operation: String,
    pub effect: Effect,
    /// One line for a person.
    pub summary: String,
    /// What would change, one line each, ids and state only.
    pub changes: Vec<String>,
    /// What the grant says: `allowed`, `needs_approval` or `not_allowed`.
    pub decision: String,
}

/// A parked call that waits for a person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub id: ApprovalId,
    pub operation: String,
    pub input: serde_json::Value,
    /// The person who must give or refuse it.
    #[serde(rename = "for")]
    pub for_person: PersonId,
    pub asked_by: Actor,
    pub preview: Preview,
    /// The envelope id of the request, the cause of the later call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_in: Option<EnvelopeId>,
}
