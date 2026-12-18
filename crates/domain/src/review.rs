//! Review rules (Plan 4): the comment lifecycle and its words per audience, anchors, who may
//! send and approve, round counting, the review state of a version, the automatic status of a
//! review milestone, feedback due dates and the release gate.
//!
//! Nothing here touches a database or the clock: callers pass facts, so every rule is
//! unit-tested. The anchor rules are shared with the web through
//! `tests/fixtures/anchor_cases.json`, which both test suites read.

use std::collections::HashSet;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::can::can;
use crate::capability::Cap;
use crate::ids::{CommentId, FileId, MilestoneId, ProjectId, RenditionId, SlotId, VersionId};
use crate::media::{Fps, MediaKind};
use crate::planning::{MilestoneKind, WorkStatus, text_enum};
use crate::principal::{Principal, Side};

// ---------------------------------------------------------------------------------------------
// Lifecycle (D14)
// ---------------------------------------------------------------------------------------------

text_enum!(
    /// Whose comment it is: the client's feedback (drafts, sent and logged comments) or the
    /// studio's internal note.
    CommentSide { Client = "client", Studio = "studio" }
);
text_enum!(
    /// The stored status. Client comments: `pending` (a draft, client-only) → `open` →
    /// `in_progress` → `addressed` → `verified` | `reopened`, or `not_changing`; `logged` is
    /// client feedback the studio wrote down and has not recorded yet (studio-only, D38).
    /// Studio comments: `open` → `resolved`.
    CommentStatus {
        Pending = "pending",
        Logged = "logged",
        Open = "open",
        InProgress = "in_progress",
        Addressed = "addressed",
        Verified = "verified",
        Reopened = "reopened",
        NotChanging = "not_changing",
        Resolved = "resolved",
    }
);
text_enum!(
    /// What a client reads: Draft · With the studio · Being worked on · Changed in Version N ·
    /// You confirmed · Reopened · Not changing: {reason}.
    ClientStatus {
        Draft = "draft",
        WithStudio = "with_studio",
        BeingChanged = "being_changed",
        Changed = "changed",
        Confirmed = "confirmed",
        Reopened = "reopened",
        NotChanging = "not_changing",
    }
);
text_enum!(
    /// A studio status action. `Reopen` undoes `not_changing` or `in_progress` (client comments)
    /// or `resolved` (studio comments) back to `open`.
    StudioAction { Start = "start", NotChanging = "not_changing", Reopen = "reopen", Resolve = "resolve" }
);

/// The client's word for a stored status; `None` for what a client never sees (studio
/// comments' `resolved`, the studio's `logged` worksheet).
pub fn client_status(s: CommentStatus) -> Option<ClientStatus> {
    use CommentStatus as S;
    Some(match s {
        S::Pending => ClientStatus::Draft,
        S::Open => ClientStatus::WithStudio,
        S::InProgress => ClientStatus::BeingChanged,
        S::Addressed => ClientStatus::Changed,
        S::Verified => ClientStatus::Confirmed,
        S::Reopened => ClientStatus::Reopened,
        S::NotChanging => ClientStatus::NotChanging,
        S::Logged | S::Resolved => return None,
    })
}

/// What a studio action does to a comment, or `bad_transition`. Drafts, logged comments and
/// comments the client has checked are never moved by the studio; `addressed` changes only
/// when the client checks it.
pub fn studio_transition(
    side: CommentSide,
    from: CommentStatus,
    a: StudioAction,
) -> Result<CommentStatus, &'static str> {
    use CommentStatus as S;
    use StudioAction as A;
    let to = match (side, from, a) {
        (CommentSide::Client, S::Open | S::Reopened, A::Start) => S::InProgress,
        (CommentSide::Client, S::Open | S::InProgress | S::Reopened, A::NotChanging) => {
            S::NotChanging
        }
        (CommentSide::Client, S::InProgress | S::NotChanging, A::Reopen) => S::Open,
        (CommentSide::Studio, S::Open, A::Resolve) => S::Resolved,
        (CommentSide::Studio, S::Resolved, A::Reopen) => S::Open,
        _ => return Err("bad_transition"),
    };
    Ok(to)
}

// ---------------------------------------------------------------------------------------------
// Anchors (D11, D12)
// ---------------------------------------------------------------------------------------------

text_enum!(AnchorKind { Whole = "whole", Point = "point", Rect = "rect", Pin = "pin" });
text_enum!(RenderMode { Shaded = "shaded", Clay = "clay", Wireframe = "wireframe" });
text_enum!(
    /// The 3D lighting presets, generated in code (D36).
    Lighting { Studio = "studio", Softbox = "softbox", Daylight = "daylight" }
);

/// A point normalised to the oriented frame (0..=1 each way).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Norm {
    pub x: f64,
    pub y: f64,
}

/// A rectangle normalised to the oriented frame, inside it, with a positive size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NormRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The most characters of a pin's mesh path.
pub const MAX_MESH_PATH_CHARS: usize = 512;
/// Pin coordinates (points, normals, camera) stay within ±this.
pub const MAX_PIN_COORD: f64 = 1e6;
/// Exposure range of the 3D look (D36).
pub const MIN_EXPOSURE: f64 = 0.25;
pub const MAX_EXPOSURE: f64 = 4.0;

/// A pin on the surface of a 3D model (the Plan 3 contract), stored as `comments.pin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Pin {
    /// A `glb_web` rendition of the commented file (current or superseded), never `glb_mobile`.
    pub rendition_id: RenditionId,
    /// Node names from the root joined with `/` (indices disambiguate duplicates).
    pub mesh_path: String,
    /// `None` for an approximate (phone) pin.
    pub face_index: Option<u32>,
    pub local_point: [f64; 3],
    pub normal: Option<[f64; 3]>,
    pub eye: [f64; 3],
    pub target: [f64; 3],
    /// Vertical field of view, degrees (1–179).
    pub fov: f64,
    pub render_mode: RenderMode,
    pub lighting: Lighting,
    pub exposure: f64,
    /// Placed on `glb_mobile` when the precise geometry could not load (D12).
    pub approximate: bool,
}

/// What a comment marks.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// The whole item (on video: the whole frame, which still records the frame).
    Whole,
    Point(Norm),
    Rect(NormRect),
    Pin(Pin),
}

impl Mark {
    pub fn kind(&self) -> AnchorKind {
        match self {
            Mark::Whole => AnchorKind::Whole,
            Mark::Point(_) => AnchorKind::Point,
            Mark::Rect(_) => AnchorKind::Rect,
            Mark::Pin(_) => AnchorKind::Pin,
        }
    }
}

/// An anchor as the browser sent it. There is deliberately no fps: the server copies it from
/// the file (D11).
#[derive(Debug, Clone, PartialEq)]
pub struct AnchorInput {
    pub mark: Mark,
    /// The frame index (video only).
    pub frame: Option<u64>,
    /// An in–out range of frames, both inclusive (video only).
    pub range: Option<(u64, u64)>,
}

/// What the server knows about the commented file.
#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub kind: MediaKind,
    pub frame_count: Option<u64>,
    pub fps: Option<Fps>,
    /// The file's `glb_web` renditions, current and superseded.
    pub glb_web: Vec<RenditionId>,
}

/// A validated anchor, with the fps copied from the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    pub mark: Mark,
    pub frame: Option<u64>,
    pub fps: Option<Fps>,
    pub range: Option<(u64, u64)>,
}

fn unit(v: f64) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

/// Tolerance for a rectangle's far edge (a float sum may land a hair past 1).
const EDGE_EPSILON: f64 = 1e-9;

fn rect_ok(r: &NormRect) -> bool {
    [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite())
        && r.x >= 0.0
        && r.y >= 0.0
        && r.w > 0.0
        && r.h > 0.0
        && r.x + r.w <= 1.0 + EDGE_EPSILON
        && r.y + r.h <= 1.0 + EDGE_EPSILON
}

fn coord_ok(v: &[f64; 3]) -> bool {
    v.iter().all(|c| c.is_finite() && c.abs() <= MAX_PIN_COORD)
}

/// A pin's own fields (D11): the mesh path is 1–512 characters without control characters;
/// every coordinate is finite and within ±1e6; the FOV is 1–179 degrees; the exposure is in
/// range; an approximate pin has no face. `bad_pin` otherwise.
pub fn validate_pin(p: &Pin) -> Result<(), &'static str> {
    let path_len = p.mesh_path.chars().count();
    let ok = (1..=MAX_MESH_PATH_CHARS).contains(&path_len)
        && !p.mesh_path.chars().any(char::is_control)
        && coord_ok(&p.local_point)
        && p.normal.as_ref().is_none_or(coord_ok)
        && coord_ok(&p.eye)
        && coord_ok(&p.target)
        && p.fov.is_finite()
        && (1.0..=179.0).contains(&p.fov)
        && p.exposure.is_finite()
        && (MIN_EXPOSURE..=MAX_EXPOSURE).contains(&p.exposure)
        && !(p.approximate && p.face_index.is_some());
    if ok { Ok(()) } else { Err("bad_pin") }
}

/// Validate an anchor against the file it marks.
///
/// - Points and rectangles need a video or a still (`mark_needs_media`); pins need a model
///   (`pin_needs_model`) and one of its `glb_web` renditions (`unknown_rendition`).
/// - Coordinates are normalised and finite; a rectangle lies inside the frame with a positive
///   size (`bad_anchor`).
/// - Video needs a frame (`frame_required`) below `frame_count` (`frame_out_of_range`); a
///   range, when given, satisfies `in <= frame <= out < frame_count` (`bad_range`). Stills and
///   models take no frame (`bad_anchor`) and no range (`bad_range`).
pub fn validate_anchor(f: &FileFacts, a: &AnchorInput) -> Result<Anchor, &'static str> {
    let video = f.kind == MediaKind::Video;
    match &a.mark {
        Mark::Whole => {}
        Mark::Point(n) => {
            if !matches!(f.kind, MediaKind::Video | MediaKind::Image) {
                return Err("mark_needs_media");
            }
            if !(unit(n.x) && unit(n.y)) {
                return Err("bad_anchor");
            }
        }
        Mark::Rect(r) => {
            if !matches!(f.kind, MediaKind::Video | MediaKind::Image) {
                return Err("mark_needs_media");
            }
            if !rect_ok(r) {
                return Err("bad_anchor");
            }
        }
        Mark::Pin(p) => {
            if f.kind != MediaKind::Model {
                return Err("pin_needs_model");
            }
            validate_pin(p)?;
            if !f.glb_web.contains(&p.rendition_id) {
                return Err("unknown_rendition");
            }
        }
    }
    if video {
        let frame = a.frame.ok_or("frame_required")?;
        let count = f.frame_count.unwrap_or(0);
        if frame >= count {
            return Err("frame_out_of_range");
        }
        if let Some((start, end)) = a.range
            && !(start <= frame && frame <= end && end < count)
        {
            return Err("bad_range");
        }
    } else {
        if a.frame.is_some() {
            return Err("bad_anchor");
        }
        if a.range.is_some() {
            return Err("bad_range");
        }
    }
    Ok(Anchor {
        mark: a.mark.clone(),
        frame: a.frame,
        fps: if video { f.fps } else { None },
        range: a.range,
    })
}

// ---------------------------------------------------------------------------------------------
// Bodies and notes
// ---------------------------------------------------------------------------------------------

pub const MAX_BODY_CHARS: usize = 4000;
/// Decline, not-counted, not-changing and reopen notes.
pub const MAX_NOTE_CHARS: usize = 500;
pub const MAX_DRAFTS_PER_VERSION: i64 = 500;

/// Trim, normalise `\r\n` to `\n`, and refuse other control characters (the client and the
/// studio read the text verbatim).
fn clean_text(raw: &str) -> Result<String, &'static str> {
    let text = crate::text::normalise_newlines(raw);
    let text = text.trim();
    if !text.chars().all(crate::text::multiline_char_ok) {
        return Err("bad_characters");
    }
    Ok(text.to_string())
}

/// A comment body: 1–4000 characters after trimming, no control characters except newline.
pub fn validate_body(raw: &str) -> Result<String, &'static str> {
    let text = clean_text(raw)?;
    if text.is_empty() {
        return Err("empty_comment");
    }
    if text.chars().count() > MAX_BODY_CHARS {
        return Err("comment_too_long");
    }
    Ok(text)
}

/// A reason (decline, not counted, not changing, reopen): 1–500 characters after trimming.
pub fn validate_note(raw: &str) -> Result<String, &'static str> {
    let text = clean_text(raw)?;
    if text.is_empty() {
        return Err("note_required");
    }
    if text.chars().count() > MAX_NOTE_CHARS {
        return Err("note_too_long");
    }
    Ok(text)
}

// ---------------------------------------------------------------------------------------------
// Who may send and approve (D2, D3, D6)
// ---------------------------------------------------------------------------------------------

text_enum!(
    /// Who can send feedback on a project (`projects.feedback_send_mode`).
    SendMode { AnyMember = "any_member", ClientLeadOnly = "client_lead_only" }
);

// The text_enum! macro takes no variant attributes, so `#[default]` cannot be used.
#[allow(clippy::derivable_impls)]
impl Default for SendMode {
    fn default() -> Self {
        SendMode::AnyMember
    }
}

/// What a client person may do in the review of a project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClientPowers {
    pub comment: bool,
    pub send: bool,
    pub approve: bool,
    pub request_extra: bool,
}

/// D2/D3/D6: `send = feedback.send || (any_member && comment.create)`;
/// `request_extra = extra_round.request`; `approve = version.approve`. "Anyone at the client"
/// (the setting's words: who can send feedback) lets every member send their own comments; asking
/// the studio for a round beyond the agreed ones stays with those who hold `extra_round.request`
/// (UX review 12.2). Sending a colleague's comments needs `approve` (`db::rounds::send`). Studio people and previews have no client powers (the studio's
/// recorded decisions go through `client_decision.record`, outside this function).
pub fn client_powers(p: &Principal, project: ProjectId, mode: SendMode) -> ClientPowers {
    if p.side != Side::Client || p.preview_of.is_some() {
        return ClientPowers::default();
    }
    let has = |cap| can(p, cap, Some(project));
    let comment = has(Cap::CommentCreate);
    let any_member = mode == SendMode::AnyMember && comment;
    ClientPowers {
        comment,
        send: has(Cap::FeedbackSend) || any_member,
        approve: has(Cap::VersionApprove),
        request_extra: has(Cap::ExtraRoundRequest),
    }
}

// ---------------------------------------------------------------------------------------------
// Rounds (D4, D5, D6)
// ---------------------------------------------------------------------------------------------

/// A round as counting needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundFacts {
    pub counted: bool,
    pub extra: bool,
}

/// Rounds used: the counted ones (an approved extra round is counted; a declined one or one
/// marked not counted is not).
pub fn rounds_used(rounds: &[RoundFacts]) -> u32 {
    let n = rounds.iter().filter(|r| r.counted).count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

text_enum!(
    /// Whether the next send is within the included rounds or an extra-round request.
    SendKind { Included = "included", Extra = "extra" }
);

text_enum!(
    /// How a project counts its feedback rounds (0125; owner decision 18 Dec 2026): `project`, N
    /// rounds shared across the whole project (every project before 0125); `milestone`, N rounds
    /// on each review or delivery step, counted on that step.
    RoundMode { Project = "project", Milestone = "milestone" }
);

// The text_enum! macro takes no variant attributes, so `#[default]` cannot be used.
#[allow(clippy::derivable_impls)]
impl Default for RoundMode {
    fn default() -> Self {
        RoundMode::Project
    }
}

impl RoundMode {
    /// Whether a round on `round_step` counts against the limit of a send on `step`.
    pub fn counts_on(self, round_step: MilestoneId, step: MilestoneId) -> bool {
        match self {
            RoundMode::Project => true,
            RoundMode::Milestone => round_step == step,
        }
    }
}

/// Whether the rounds mode may still change: only while the project has no round at all (a
/// round's `extra` mark was decided under the mode of its day). `round_mode_locked` otherwise.
pub fn may_change_round_mode(rounds_on_project: u64) -> Result<(), &'static str> {
    if rounds_on_project == 0 {
        Ok(())
    } else {
        Err("round_mode_locked")
    }
}

/// At or past the limit a send becomes an extra-round request; a limit of 0 makes every send
/// one (D5).
pub fn next_send(used: u32, limit: u32) -> SendKind {
    if used >= limit {
        SendKind::Extra
    } else {
        SendKind::Included
    }
}

/// Whether a client person may send this kind of round: `cannot_send`, or
/// `extra_round_needs_lead` for an extra round without `request_extra`.
pub fn may_send(p: &ClientPowers, kind: SendKind) -> Result<(), &'static str> {
    if !p.send {
        return Err("cannot_send");
    }
    if kind == SendKind::Extra && !p.request_extra {
        return Err("extra_round_needs_lead");
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Review state (D10, D17, D35)
// ---------------------------------------------------------------------------------------------

/// What the review of one version stands at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewFacts {
    pub version_shared: bool,
    /// The latest shared review version of its milestone.
    pub is_current: bool,
    /// Every item of the milestone's current review version has an approved (slot, file).
    pub complete: bool,
    /// Rounds sent (or recorded) on this version.
    pub sends_on_version: u32,
    /// An extra-round request of this version waits for the studio.
    pub extra_pending: bool,
    pub archived: bool,
}

text_enum!(ReviewState {
    NotShared = "not_shared",
    WithClient = "with_client",
    WithStudio = "with_studio",
    ExtraPending = "extra_pending",
    Approved = "approved",
});

pub fn review_state(f: &ReviewFacts) -> ReviewState {
    if !f.version_shared {
        ReviewState::NotShared
    } else if f.complete {
        ReviewState::Approved
    } else if f.extra_pending {
        ReviewState::ExtraPending
    } else if f.sends_on_version > 0 {
        ReviewState::WithStudio
    } else {
        ReviewState::WithClient
    }
}

/// Where a client may write drafts: the milestone's current review version, not yet approved,
/// on a project that is not archived.
pub fn client_may_comment(f: &ReviewFacts) -> Result<(), &'static str> {
    if f.archived {
        return Err("project_archived");
    }
    if !f.version_shared || !f.is_current {
        return Err("not_current_review");
    }
    if f.complete {
        return Err("review_approved");
    }
    Ok(())
}

/// CLIENT-8 (coordinator ruling): while an extra round of the version waits for the studio,
/// the client sends no further round (`extra_round_waiting`); checks and approvals still go.
pub fn may_send_round(f: &ReviewFacts) -> Result<(), &'static str> {
    if f.extra_pending {
        Err("extra_round_waiting")
    } else {
        Ok(())
    }
}

/// D38: the studio logs client feedback where the client could have written it.
pub fn studio_may_log(f: &ReviewFacts) -> Result<(), &'static str> {
    client_may_comment(f)
}

/// A review is complete when every item has an approved (slot, file) pair; an approval
/// carries over with an unchanged file (D17). An empty version is never complete.
pub fn review_complete(items: &[(SlotId, FileId)], approved: &HashSet<(SlotId, FileId)>) -> bool {
    !items.is_empty() && items.iter().all(|pair| approved.contains(pair))
}

// ---------------------------------------------------------------------------------------------
// Automatic status of review milestones (D18)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewEvent {
    /// A review version of the milestone was shared.
    Shared,
    /// The review became complete (the client's approval, or one recorded for them).
    Completed,
    /// A Lead reopened the review.
    Reopened,
}

/// The status a review milestone moves to, or `None` when it does not change (and for every
/// other kind of milestone).
pub fn review_status(
    kind: MilestoneKind,
    current: WorkStatus,
    e: ReviewEvent,
) -> Option<WorkStatus> {
    if kind != MilestoneKind::Review {
        return None;
    }
    match (e, current) {
        (ReviewEvent::Shared, WorkStatus::NotStarted) => Some(WorkStatus::InProgress),
        (ReviewEvent::Completed, WorkStatus::NotStarted | WorkStatus::InProgress) => {
            Some(WorkStatus::Done)
        }
        (ReviewEvent::Reopened, WorkStatus::Done) => Some(WorkStatus::InProgress),
        _ => None,
    }
}

/// D18: a review milestone has no manual status at all.
pub fn manual_status_allowed(kind: MilestoneKind) -> Result<(), &'static str> {
    if kind == MilestoneKind::Review {
        Err("review_status_automatic")
    } else {
        Ok(())
    }
}

/// A manual status change of a milestone (Planning, My work): never on a review milestone
/// (D18), and never into or out of Done on the Delivery milestone, which only a release
/// finishes and only a withdrawal reopens (SPEC-1; the database refuses it too,
/// `app.guard_delivery_milestone_status`).
pub fn manual_status_change(
    kind: MilestoneKind,
    from: WorkStatus,
    to: WorkStatus,
) -> Result<(), &'static str> {
    manual_status_allowed(kind)?;
    if kind == MilestoneKind::Delivery
        && from != to
        && (from == WorkStatus::Done || to == WorkStatus::Done)
    {
        return Err("delivery_by_release");
    }
    Ok(())
}

/// A milestone's status from its tasks (`done`, `started` = not Not started, of `total`): all
/// done is Done, any progress In progress, else Not started. `None` leaves it as it is: a
/// milestone without tasks, a review milestone (D18), and a Delivery milestone that a release
/// finished; the roll-up never finishes the Delivery milestone (SPEC-1), all its tasks done
/// leave it In progress until the release.
pub fn rolled_up_status(
    kind: MilestoneKind,
    current: WorkStatus,
    done: u32,
    total: u32,
    started: u32,
) -> Option<WorkStatus> {
    if total == 0 || kind == MilestoneKind::Review {
        return None;
    }
    let status = if done == total {
        WorkStatus::Done
    } else if started > 0 {
        WorkStatus::InProgress
    } else {
        WorkStatus::NotStarted
    };
    if kind == MilestoneKind::Delivery {
        if current == WorkStatus::Done {
            return None;
        }
        if status == WorkStatus::Done {
            return Some(WorkStatus::InProgress);
        }
    }
    Some(status)
}

// ---------------------------------------------------------------------------------------------
// Feedback due dates and lateness (D20, D22)
// ---------------------------------------------------------------------------------------------

/// D20: `max(milestone due, next working day after the share day)`.
pub fn feedback_due(
    milestone_due: NaiveDate,
    shared_on: NaiveDate,
    working: impl Fn(NaiveDate) -> bool,
) -> NaiveDate {
    let next = (1..=366)
        .map(|n| shared_on + Duration::days(n))
        .find(|d| working(*d))
        .unwrap_or(shared_on + Duration::days(1));
    milestone_due.max(next)
}

fn short_day(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
}

/// D22: "Feedback was due Tue 2 Dec and arrived Thu 4 Dec, 2 days late" (calendar days), or
/// `None` when it was not late.
pub fn delay_note(due: NaiveDate, arrived: NaiveDate) -> Option<String> {
    let days = (arrived - due).num_days();
    if days <= 0 {
        return None;
    }
    let unit = if days == 1 { "day" } else { "days" };
    Some(format!(
        "Feedback was due {} and arrived {}, {days} {unit} late",
        short_day(due),
        short_day(arrived)
    ))
}

// ---------------------------------------------------------------------------------------------
// Release gate (D23)
// ---------------------------------------------------------------------------------------------

/// The review whose approval releases final masters: the Delivery milestone's current review
/// version when it has an ever-shared one, else the last review milestone's (chosen by db).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalReview {
    pub milestone: MilestoneId,
    pub version: VersionId,
    pub complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseFacts {
    pub final_review: Option<FinalReview>,
}

/// D23: finals are released only after approval of the final review; there is no override.
pub fn release_gate(f: &ReleaseFacts) -> Result<(), &'static str> {
    match f.final_review {
        None => Err("no_final_review"),
        Some(r) if !r.complete => Err("not_approved"),
        Some(_) => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// Conflict flags (D25)
// ---------------------------------------------------------------------------------------------

/// A flagged pair, stored ordered (`a < b`).
pub fn conflict_pair(a: CommentId, b: CommentId) -> Result<(CommentId, CommentId), &'static str> {
    if a == b {
        Err("same_comment")
    } else if a < b {
        Ok((a, b))
    } else {
        Ok((b, a))
    }
}

#[cfg(test)]
mod tests;
