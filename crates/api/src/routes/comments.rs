//! Review comments (Plan 4 Slice A): client drafts, studio comments, logged client feedback
//! (D38) and the polling read (D28).
//!
//! - `GET /api/projects/{id}/versions/{vid}/comments[?since=]`: studio callers with
//!   `version.view_internal` (or `version.view_shared` for a shared version) get
//!   [`CommentsStudio`] (never a client draft); clients with `version.view_shared` get
//!   [`CommentsClient`] (their team's drafts and the sent comments of that version, never a
//!   studio or logged comment). `since` is the opaque `cursor` of the previous answer: clients
//!   then get only the rows changed after it and the deleted drafts as `removed`; the studio
//!   always gets the full list (`full: true`). A preview of a client never returns drafts,
//!   verdicts or held-back marks. `Cache-Control: no-store`.
//! - `GET /api/projects/{id}/comments/{cid}`: one comment in the caller's shape.
//! - `POST /api/projects/{id}/versions/{vid}/comments {item_id, body, anchor}`
//!   (`comment.create`): a client writes a draft, a studio person an internal comment.
//!   `201 {id}`; `422 empty_comment | comment_too_long | bad_characters | too_many_comments |
//!   bad_anchor | frame_required | frame_out_of_range | bad_range | pin_needs_model |
//!   mark_needs_media | unknown_rendition | bad_pin | item_not_in_version | not_current_review |
//!   review_approved | project_archived`.
//! - `PATCH /api/projects/{id}/comments/{cid} {body?, anchor?}` (`comment.create`, the author):
//!   `422 not_draft | not_author` and the rules above.
//! - `DELETE /api/projects/{id}/comments/{cid}`: the author of a draft (`422 not_draft |
//!   not_author`).
//! - `PUT /api/projects/{id}/comments/{cid}/held-back {held}` (a client who may send, D2):
//!   leave a draft out of the next send, or put it back.
//! - `POST /api/projects/{id}/versions/{vid}/logged-comments {item_id, body, anchor, reopens?}`,
//!   `PATCH`/`DELETE /api/projects/{id}/versions/{vid}/logged-comments/{cid}`
//!   (`client_decision.record`, studio only): client feedback the studio writes down (D38),
//!   studio-only until a recorded round sends it. `422` as drafts, plus `not_logged` and
//!   `not_addressed` (a `reopens` that is not an addressed comment of the milestone).
//!
//! - `POST /api/projects/{id}/versions/{vid}/logged-comments/bulk {items: [{body, item_id?}]}`
//!   (`client_decision.record`, studio only, UX redesign S1): a pasted message, 1-50 lines in
//!   order, all or nothing. Without `item_id` a line is about the whole version
//!   (`whole_version`). `201 {ids}`; `422` as above, plus `nothing_to_log | too_many_items`.
//!
//! The anchor is `{kind: whole|point|rect|pin, x?, y?, w?, h?, frame?, range?: [in, out],
//! pin?}`; the frame rate is never taken from the browser: answers add `fps` from the file.
//! Client authors are named to both sides; studio authors only to the studio, as "Studio"
//! without `people.view_artist_names`; a logged comment's author reads "the studio" for
//! clients. Everything the caller may not see is the uniform `404`.

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use chrono::{DateTime, Duration, Utc};
use db::comments::{
    AuthorView, ClientPage, CommentClientRow, CommentStudioRow, Cursor, LoggedLine, NewComment,
    StudioFilter,
};
use db::review_core::{current_review_version, review_facts};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{CommentId, MilestoneId, ProjectId, VersionId, VersionItemId};
use domain::media::Fps;
use domain::principal::{Principal, Side};
use domain::review::{
    Anchor, AnchorInput, AnchorKind, ClientStatus, CommentSide, CommentStatus, Mark, Norm,
    NormRect, Pin, client_may_comment, client_powers, studio_may_log,
};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::conflicts::{ConflictFlag, flag_view, send_mode},
    routes::history::{ActorRef, OnBehalfClient, StudioNames},
    routes::uploads::outcome_of,
    routes::versions::FpsView,
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{id}/versions/{vid}/comments",
            get(list).post(create),
        )
        .route(
            "/api/projects/{id}/comments/{cid}",
            get(get_one).patch(edit).delete(remove),
        )
        .route(
            "/api/projects/{id}/comments/{cid}/held-back",
            put(held_back),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/logged-comments",
            post(create_logged),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/logged-comments/bulk",
            post(create_logged_bulk),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/logged-comments/{cid}",
            patch(edit_logged).delete(remove_logged),
        )
}

/// How far behind the read the next cursor stays: a write that committed late with an earlier
/// timestamp is still picked up by the next poll (rows inside the margin come again; the web
/// store merges them by id).
const CURSOR_MARGIN_SECONDS: i64 = 10;

// ---------------------------------------------------------------------------------------------
// Anchors
// ---------------------------------------------------------------------------------------------

/// A mark as the browser sends it. There is no frame rate: the server copies it from the file.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct AnchorBody {
    pub kind: AnchorKind,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    /// The frame index (video only; required there).
    pub frame: Option<u64>,
    /// An in–out range of frames, both inclusive, containing `frame` (video only).
    pub range: Option<[u64; 2]>,
    /// A 3D surface pin (`kind = pin`).
    pub pin: Option<Pin>,
}

impl AnchorBody {
    fn input(self) -> Result<AnchorInput, ApiError> {
        let missing = || ApiError::Unprocessable("bad_anchor");
        let mark = match self.kind {
            AnchorKind::Whole => Mark::Whole,
            AnchorKind::Point => Mark::Point(Norm {
                x: self.x.ok_or_else(missing)?,
                y: self.y.ok_or_else(missing)?,
            }),
            AnchorKind::Rect => Mark::Rect(NormRect {
                x: self.x.ok_or_else(missing)?,
                y: self.y.ok_or_else(missing)?,
                w: self.w.ok_or_else(missing)?,
                h: self.h.ok_or_else(missing)?,
            }),
            AnchorKind::Pin => Mark::Pin(self.pin.ok_or(ApiError::Unprocessable("bad_pin"))?),
        };
        Ok(AnchorInput {
            mark,
            frame: self.frame,
            range: self.range.map(|[a, b]| (a, b)),
        })
    }
}

/// A stored mark, with the file's frame rate on video.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AnchorView {
    pub kind: AnchorKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<[u64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin: Option<Pin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<FpsView>,
}

fn fps_of(f: Option<Fps>) -> Option<FpsView> {
    f.map(|f| FpsView {
        num: f.num(),
        den: f.den(),
    })
}

pub fn anchor_view(a: Anchor) -> AnchorView {
    let kind = a.mark.kind();
    let (x, y, w, h, pin) = match a.mark {
        Mark::Whole => (None, None, None, None, None),
        Mark::Point(n) => (Some(n.x), Some(n.y), None, None, None),
        Mark::Rect(r) => (Some(r.x), Some(r.y), Some(r.w), Some(r.h), None),
        Mark::Pin(p) => (None, None, None, None, Some(p)),
    };
    AnchorView {
        kind,
        x,
        y,
        w,
        h,
        frame: a.frame,
        range: a.range.map(|(s, e)| [s, e]),
        pin,
        fps: fps_of(a.fps),
    }
}

// ---------------------------------------------------------------------------------------------
// Response shapes
// ---------------------------------------------------------------------------------------------

/// Who wrote a comment, as the studio reads it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommentAuthor {
    /// `client` or `studio`.
    pub side: CommentSide,
    #[serde(flatten)]
    pub who: ActorRef,
}

/// "Done, waiting for the next version" (studio only).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommentDone {
    pub by: ActorRef,
    pub at: String,
}

/// Passed on by a colleague to who has the comment now. Never in a client's answer.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct HandedOver {
    /// "Studio" for who may not see names.
    pub from_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl HandedOver {
    pub(crate) fn new(h: db::assignments::HandedOver, may_see_names: bool) -> Self {
        HandedOver {
            from_name: if may_see_names {
                h.name
            } else {
                "Studio".into()
            },
            reason: h.reason,
        }
    }
}

/// Who has a comment, as studio users read it (the name as in `ActorRef`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommentAssignee {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Uuid>,
    pub name: String,
    /// Only for the assignee and for who holds `comment.assign`; `null` for everyone else, and
    /// when a Lead assigned it or it assigned itself.
    #[schema(required = true)]
    pub handed_over: Option<HandedOver>,
}

/// A comment as studio users read it (never a client draft).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommentStudio {
    pub id: Uuid,
    /// `#n`, given at send (client comments only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub side: CommentSide,
    pub status: CommentStatus,
    pub milestone_id: Uuid,
    pub version_id: Uuid,
    pub version_number: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_client_number: Option<i32>,
    pub item_id: Uuid,
    pub slot_id: Uuid,
    pub slot_name: String,
    pub file_id: Uuid,
    pub author: CommentAuthor,
    /// Logged client feedback (D38): the studio person who wrote it down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logged_by: Option<ActorRef>,
    pub body: String,
    pub anchor: AnchorView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee: Option<CommentAssignee>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addressed_in: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopens: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_changing_reason: Option<String>,
    pub has_snapshot: bool,
    /// Logged feedback about the whole version (`item_id` is then only its first item).
    pub whole_version: bool,
    /// Marked done by the studio: made, waiting for the next version. Never sent to a client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<CommentDone>,
    /// The client team disagrees on it.
    pub disputed: bool,
    /// Who.
    pub disputed_by: Vec<String>,
    /// "Not yet" without words: show "no text".
    pub no_text: bool,
    /// Whether the caller wrote it (they may edit it while open).
    pub mine: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// A comment as client users read it. No assignee, studio person, round sender, snapshot,
/// studio version number or `logged_by`: a logged comment's author is "the studio", and
/// `logged` says how and when the client agreed it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommentClient {
    pub id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub status: ClientStatus,
    pub milestone_id: Uuid,
    pub version_id: Uuid,
    pub version_client_number: i32,
    pub item_id: Uuid,
    pub slot_name: String,
    pub author_name: String,
    pub mine: bool,
    pub body: String,
    pub anchor: AnchorView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addressed_in_client_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopens: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_changing_reason: Option<String>,
    /// A draft someone left out of the next send (D8).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_back_by_name: Option<String>,
    /// "Looks good" given as a draft verdict (D16), applied at the next send.
    pub pending_verdict: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logged: Option<OnBehalfClient>,
    /// About the whole version, not one item.
    pub whole_version: bool,
    /// A colleague disagrees with it (`disputes` says who).
    pub disputed: bool,
    /// A draft left unsent when the review was approved: read-only, "Not sent".
    pub not_sent: bool,
    /// "Not yet" without words: show "no text".
    pub no_text: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Whether the caller may write here now, and why not.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Composer {
    pub allowed: bool,
    /// `cannot_comment | project_archived | not_current_review | review_approved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Composer {
    fn from(r: Result<(), &'static str>) -> Self {
        match r {
            Ok(()) => Composer {
                allowed: true,
                reason: None,
            },
            Err(code) => Composer {
                allowed: false,
                reason: Some(code.to_string()),
            },
        }
    }
}

/// The milestone's current review version, when the one asked for is an older one.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CurrentVersion {
    pub id: Uuid,
    pub client_number: i32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CommentsClient {
    pub comments: Vec<CommentClient>,
    /// Drafts deleted since `since` (only with `since`).
    pub removed: Vec<Uuid>,
    /// Pass as `since` on the next poll.
    pub cursor: String,
    /// `true` when `comments` is the whole list (no `since`), `false` for changes only.
    pub full: bool,
    pub composer: Composer,
    /// The caller may leave drafts out of the send (D8: they may send).
    pub may_hold_back: bool,
    pub conflicts: Vec<ConflictFlag>,
    /// Every disputed comment of this list, whole on every answer (a changes-only answer too).
    pub disputes: Vec<Dispute>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<CurrentVersion>,
}

/// Who at the client disagrees with a comment.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Dispute {
    pub comment_id: Uuid,
    pub by: Vec<String>,
    /// The reader pressed "Disagree" on it.
    pub mine: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CommentsStudio {
    pub comments: Vec<CommentStudio>,
    pub cursor: String,
    /// Always `true`: the studio list is whole on every poll.
    pub full: bool,
    pub composer: Composer,
    /// The caller holds `client_decision.record` (the "Log client feedback" mode).
    pub may_log: bool,
    /// Whether logging is possible on this version now (D10).
    pub log: Composer,
    pub conflicts: Vec<ConflictFlag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<CurrentVersion>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CommentCreated {
    pub id: Uuid,
}

// ---------------------------------------------------------------------------------------------
// Cursor
// ---------------------------------------------------------------------------------------------

fn encode_cursor(c: Cursor) -> String {
    format!("{}.{}", c.0.timestamp_micros(), c.1.simple())
}

fn decode_cursor(raw: &str) -> Result<Cursor, ApiError> {
    let (t, id) = raw.split_once('.').ok_or(ApiError::InvalidRequest)?;
    let micros: i64 = t.parse().map_err(|_| ApiError::InvalidRequest)?;
    let at = DateTime::<Utc>::from_timestamp_micros(micros).ok_or(ApiError::InvalidRequest)?;
    let id = Uuid::parse_str(id).map_err(|_| ApiError::InvalidRequest)?;
    Ok(Cursor(at, id))
}

/// The next cursor: the latest row read, but never later than the margin before now.
fn next_cursor(last: Option<Cursor>, since: Option<Cursor>, now: DateTime<Utc>) -> Cursor {
    let cap = Cursor(now - Duration::seconds(CURSOR_MARGIN_SECONDS), Uuid::max());
    let seen = last.or(since).unwrap_or(Cursor(cap.0, Uuid::nil()));
    seen.min(cap)
        .max(since.unwrap_or(Cursor(DateTime::<Utc>::MIN_UTC, Uuid::nil())))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub since: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------------------------

fn client_view(r: CommentClientRow) -> CommentClient {
    CommentClient {
        id: r.id.as_uuid(),
        number: r.number,
        status: r.status,
        milestone_id: r.milestone_id.as_uuid(),
        version_id: r.version_id.as_uuid(),
        version_client_number: r.version_client_number,
        item_id: r.item_id.as_uuid(),
        slot_name: r.slot_name,
        author_name: r.author_name,
        mine: r.mine,
        no_text: r.body.is_empty(),
        body: r.body,
        anchor: anchor_view(r.anchor),
        sent_at: r.sent_at.map(instant),
        addressed_in_client_number: r.addressed_in_client_number,
        reopens: r.reopens.map(|c| c.as_uuid()),
        not_changing_reason: r.not_changing_reason,
        held_back_by_name: r.held_back_by_name,
        pending_verdict: r.pending_verdict,
        logged: r.logged.map(|l| OnBehalfClient {
            via: l.via,
            agreed_on: l.agreed_on,
            note: l.note,
        }),
        whole_version: r.whole_version,
        disputed: r.disputed,
        not_sent: r.not_sent,
        created_at: instant(r.created_at),
        updated_at: instant(r.updated_at),
    }
}

/// A preview of a client never shows drafts, verdicts or held-back marks (Global
/// Constraints): an Admin must not read half-finished feedback by previewing.
fn preview_filter(p: &Principal, rows: Vec<CommentClientRow>) -> Vec<CommentClientRow> {
    if p.preview_of.is_none() {
        return rows;
    }
    rows.into_iter()
        .filter(|r| r.status != ClientStatus::Draft)
        .map(|mut r| {
            r.pending_verdict = false;
            r.held_back_by_name = None;
            r.disputed = false;
            r
        })
        .collect()
}

fn author_ref(a: &AuthorView, names: &StudioNames) -> ActorRef {
    match a.side {
        Side::Client => ActorRef::named(a.id, a.name.clone()),
        Side::Studio => names.person(a.id),
    }
}

pub(crate) fn studio_view(
    r: CommentStudioRow,
    names: &StudioNames,
    p: &Principal,
) -> CommentStudio {
    let me = p.user_id;
    let project = r.project_id;
    let may_know = r.assignee == Some(me) || can(p, Cap::CommentAssign, Some(project));
    let handed_over = r
        .handed_over
        .filter(|_| may_know)
        .map(|h| HandedOver::new(h, can(p, Cap::PeopleViewArtistNames, Some(project))));
    CommentStudio {
        id: r.id.as_uuid(),
        number: r.number,
        side: r.side,
        status: r.status,
        milestone_id: r.milestone_id.as_uuid(),
        version_id: r.version_id.as_uuid(),
        version_number: r.version_number,
        version_client_number: r.version_client_number,
        item_id: r.item_id.as_uuid(),
        slot_id: r.slot_id.as_uuid(),
        slot_name: r.slot_name,
        file_id: r.file_id.as_uuid(),
        author: CommentAuthor {
            side: match r.author.side {
                Side::Client => CommentSide::Client,
                Side::Studio => CommentSide::Studio,
            },
            who: author_ref(&r.author, names),
        },
        logged_by: r.logged_by.as_ref().map(|a| author_ref(a, names)),
        no_text: r.body.is_empty(),
        body: r.body,
        anchor: anchor_view(r.anchor),
        round_id: r.round_id.map(|x| x.as_uuid()),
        sent_at: r.sent_at.map(instant),
        assignee: r.assignee.map(|u| {
            let who = names.person(u);
            CommentAssignee {
                user_id: who.user_id,
                name: who.name,
                handed_over,
            }
        }),
        addressed_in: r.addressed_in.map(|v| v.as_uuid()),
        reopens: r.reopens.map(|c| c.as_uuid()),
        not_changing_reason: r.not_changing_reason,
        has_snapshot: r.has_snapshot,
        whole_version: r.whole_version,
        disputed: !r.disputed_by.is_empty(),
        disputed_by: r.disputed_by,
        done: r.done.map(|(by, at)| CommentDone {
            by: names.person(by),
            at: instant(at),
        }),
        mine: r.author.id == me,
        created_at: instant(r.created_at),
        updated_at: instant(r.updated_at),
    }
}

async fn studio_names(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    rows: &[CommentStudioRow],
) -> Result<StudioNames, sqlx::Error> {
    let ids = rows.iter().flat_map(|r| {
        [
            Some(r.author.id),
            r.logged_by.as_ref().map(|a| a.id),
            r.assignee,
            r.done.map(|(by, _)| by),
        ]
        .into_iter()
        .flatten()
    });
    StudioNames::load(c, p, project, ids.collect::<Vec<_>>()).await
}

// ---------------------------------------------------------------------------------------------
// Access
// ---------------------------------------------------------------------------------------------

/// A version as a comment route needs it.
struct VersionAt {
    milestone: MilestoneId,
    shared: bool,
}

/// The version for the caller (`404` when they may not see it): a client sees shared review
/// versions; a studio person every version with `version.view_internal`, shared or released
/// ones with `version.view_shared`.
async fn visible_version(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    version: VersionId,
) -> Result<VersionAt, ApiError> {
    match p.side {
        Side::Client => {
            let v = db::versions::get_client(c, project, version)
                .await?
                .ok_or(ApiError::NotFound)?;
            Ok(VersionAt {
                milestone: v.milestone_id,
                shared: true,
            })
        }
        Side::Studio => {
            let v = db::versions::get_studio(c, project, version)
                .await?
                .ok_or(ApiError::NotFound)?;
            let shared = v.visibility == "shared" || v.released_at.is_some();
            if !(can(p, Cap::VersionViewInternal, Some(project))
                || (shared && can(p, Cap::VersionViewShared, Some(project))))
            {
                return Err(ApiError::NotFound);
            }
            Ok(VersionAt {
                milestone: v.milestone_id,
                shared,
            })
        }
    }
}

fn may_view(p: &Principal, project: ProjectId) -> Result<(), ApiError> {
    if can(p, Cap::VersionViewInternal, Some(project))
        || can(p, Cap::VersionViewShared, Some(project))
    {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// The milestone's current review version when `version` is not it.
async fn current_if_other(
    c: &mut PgConnection,
    milestone: MilestoneId,
    version: VersionId,
) -> Result<Option<CurrentVersion>, ApiError> {
    let Some(current) = current_review_version(c, milestone).await? else {
        return Ok(None);
    };
    if current == version {
        return Ok(None);
    }
    let n: Option<i32> = sqlx::query_scalar("select client_number from app.versions where id = $1")
        .bind(current.as_uuid())
        .fetch_optional(c)
        .await?
        .flatten();
    Ok(n.map(|client_number| CurrentVersion {
        id: current.as_uuid(),
        client_number,
    }))
}

fn no_store(mut res: Response) -> Response {
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

// ---------------------------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------------------------

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}/comments", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("since" = Option<String>, Query, description = "The cursor of the previous answer")),
    responses((status = 200, description = "CommentsStudio for studio users, CommentsClient for clients"),
              (status = 400), (status = 404))
)]
pub(crate) async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    may_view(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let Ok(Query(query)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let since = query.since.as_deref().map(decode_cursor).transpose()?;
    let now = state.clock.now();
    let res = match p.side {
        Side::Client => {
            let body = with_user_read_only(&state.db, p.user_id, async |c| {
                let v = visible_version(c, &p, project, version).await?;
                let ClientPage {
                    rows,
                    mut removed,
                    last,
                } = db::comments::list_client(c, project, version, p.user_id, since).await?;
                let rows = preview_filter(&p, rows);
                if p.preview_of.is_some() {
                    removed.clear();
                }
                let powers = client_powers(&p, project, send_mode(c, project).await?);
                let facts = review_facts(c, version).await?.ok_or(ApiError::NotFound)?;
                let composer = if powers.comment {
                    Composer::from(client_may_comment(&facts))
                } else {
                    Composer::from(Err("cannot_comment"))
                };
                let mut flags = db::conflicts::list_for_milestone(c, project, v.milestone).await?;
                if p.preview_of.is_some() {
                    // S-3 (fix round A): a preview reads sent comments only, so it reads no
                    // flag on a comment it is not shown (a draft of the client's team).
                    let shown: std::collections::HashSet<Uuid> = sqlx::query_scalar(
                        "select id from app.comments where milestone_id = $1 \
                         and side = 'client' and status <> 'pending' and deleted_at is null",
                    )
                    .bind(v.milestone.as_uuid())
                    .fetch_all(&mut *c)
                    .await?
                    .into_iter()
                    .collect();
                    flags.retain(|f| {
                        shown.contains(&f.comment_a.as_uuid())
                            && shown.contains(&f.comment_b.as_uuid())
                    });
                }
                let conflicts = flags.into_iter().map(|f| flag_view(f, p.user_id)).collect();
                // A preview reads nothing of what the client people say to each other.
                let disputes = if p.preview_of.is_some() {
                    Vec::new()
                } else {
                    db::conflicts::disputes_of_version(c, version, p.user_id)
                        .await?
                        .into_iter()
                        .map(|(id, by, mine)| Dispute {
                            comment_id: id.as_uuid(),
                            by,
                            mine,
                        })
                        .collect()
                };
                Ok::<_, ApiError>(CommentsClient {
                    comments: rows.into_iter().map(client_view).collect(),
                    removed: removed.into_iter().map(|c| c.as_uuid()).collect(),
                    cursor: encode_cursor(next_cursor(last, since, now)),
                    full: since.is_none(),
                    composer,
                    may_hold_back: powers.send,
                    conflicts,
                    disputes,
                    current_version: current_if_other(c, v.milestone, version).await?,
                })
            })
            .await?;
            Json(body).into_response()
        }
        Side::Studio => {
            let body = with_user_read_only(&state.db, p.user_id, async |c| {
                let v = visible_version(c, &p, project, version).await?;
                let filter = StudioFilter {
                    version: Some(version),
                    ..StudioFilter::default()
                };
                let rows = db::comments::list_studio(c, project, &filter).await?;
                // The studio's poll position also follows assignments, which no longer touch
                // the comment (S-5, fix round A); the studio list is always whole anyway.
                let last = rows
                    .iter()
                    .map(|r| {
                        let at = r.assigned_at.map_or(r.updated_at, |a| a.max(r.updated_at));
                        Cursor(at, r.id.as_uuid())
                    })
                    .max();
                let names = studio_names(c, &p, project, &rows).await?;
                let archived = review_facts(c, version).await?.ok_or(ApiError::NotFound)?;
                let composer = if !can(&p, Cap::CommentCreate, Some(project)) {
                    Composer::from(Err("cannot_comment"))
                } else if archived.archived {
                    Composer::from(Err("project_archived"))
                } else {
                    Composer::from(Ok(()))
                };
                let may_log = can(&p, Cap::ClientDecisionRecord, Some(project));
                let log = if may_log {
                    Composer::from(studio_may_log(&archived))
                } else {
                    Composer::from(Err("cannot_comment"))
                };
                let conflicts = db::conflicts::list_for_milestone(c, project, v.milestone)
                    .await?
                    .into_iter()
                    .map(|f| flag_view(f, p.user_id))
                    .collect();
                let current_version = if v.shared {
                    current_if_other(c, v.milestone, version).await?
                } else {
                    None
                };
                Ok::<_, ApiError>(CommentsStudio {
                    comments: rows
                        .into_iter()
                        .map(|r| studio_view(r, &names, &p))
                        .collect(),
                    cursor: encode_cursor(next_cursor(last, None, now)),
                    full: true,
                    composer,
                    may_log,
                    log,
                    conflicts,
                    current_version,
                })
            })
            .await?;
            Json(body).into_response()
        }
    };
    Ok(no_store(res))
}

#[utoipa::path(
    get, path = "/api/projects/{id}/comments/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    responses((status = 200, description = "CommentStudio for studio users, CommentClient for clients"),
              (status = 404))
)]
async fn get_one(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_comment)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    may_view(&p, project)?;
    let id: CommentId = parse_id(&raw_comment)?;
    let res = match p.side {
        Side::Client => {
            let row = with_user_read_only(&state.db, p.user_id, async |c| {
                let row = db::comments::get_client(c, project, id, p.user_id).await?;
                Ok::<_, ApiError>(preview_filter(&p, row.into_iter().collect()).pop())
            })
            .await?
            .ok_or(ApiError::NotFound)?;
            Json(client_view(row)).into_response()
        }
        Side::Studio => {
            let view = with_user_read_only(&state.db, p.user_id, async |c| {
                let row = db::comments::get_studio(c, project, id)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                visible_version(c, &p, project, row.version_id).await?;
                let names = studio_names(c, &p, project, std::slice::from_ref(&row)).await?;
                Ok::<_, ApiError>(studio_view(row, &names, &p))
            })
            .await?;
            Json(view).into_response()
        }
    };
    Ok(no_store(res))
}

// ---------------------------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct NewCommentBody {
    pub item_id: Uuid,
    /// 1–4000 characters after trimming.
    pub body: String,
    pub anchor: AnchorBody,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct NewLoggedBody {
    pub item_id: Uuid,
    pub body: String,
    pub anchor: AnchorBody,
    /// An addressed comment of this milestone the client said still needs work (D16).
    pub reopens: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditCommentBody {
    pub body: Option<String>,
    pub anchor: Option<AnchorBody>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct HeldBackBody {
    pub held: bool,
}

/// The most lines of one pasted message.
pub const MAX_BULK_ITEMS: usize = 50;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkLoggedItem {
    /// 1–4000 characters after trimming.
    pub body: String,
    /// The item it is about; absent: the whole version.
    #[serde(default)]
    pub item_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkLoggedBody {
    /// 1–50 comments, in the order the client wrote them.
    pub items: Vec<BulkLoggedItem>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BulkLoggedCreated {
    /// The new comments, in the order of `items`.
    pub ids: Vec<Uuid>,
}

fn created(id: CommentId) -> Response {
    (
        StatusCode::CREATED,
        Json(CommentCreated { id: id.as_uuid() }),
    )
        .into_response()
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/comments", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = NewCommentBody,
    responses((status = 201, body = CommentCreated), (status = 400), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<NewCommentBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let anchor = body.anchor.input()?;
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        visible_version(c, &p, project, version).await?;
        let new = NewComment {
            version,
            item: VersionItemId(body.item_id),
            body: &body.body,
            anchor,
            reopens: None,
            whole_version: false,
        };
        let out = match p.side {
            Side::Client => db::comments::create_draft(c, project, p.user_id, &new, now).await?,
            Side::Studio => db::comments::create_studio(c, project, p.user_id, &new, now).await?,
        };
        outcome_of(out)
    })
    .await?;
    Ok(created(id))
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/comments/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = EditCommentBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn edit(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_comment)): Path<(String, String)>,
    body: Result<Json<EditCommentBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    let id: CommentId = parse_id(&raw_comment)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let anchor = body.anchor.map(AnchorBody::input).transpose()?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        if p.side == Side::Studio {
            // The studio edits its own comments on versions it may see.
            let row = db::comments::get_studio(c, project, id)
                .await?
                .ok_or(ApiError::NotFound)?;
            visible_version(c, &p, project, row.version_id).await?;
        }
        outcome_of(
            db::comments::edit(c, project, id, p.user_id, body.body.as_deref(), anchor, now)
                .await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/comments/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_comment)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    let id: CommentId = parse_id(&raw_comment)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome_of(db::comments::delete_draft(c, project, id, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    put, path = "/api/projects/{id}/comments/{cid}/held-back", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = HeldBackBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn held_back(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_comment)): Path<(String, String)>,
    body: Result<Json<HeldBackBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    let id: CommentId = parse_id(&raw_comment)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        if !client_powers(&p, project, send_mode(c, project).await?).send {
            return Err(ApiError::NotFound);
        }
        outcome_of(db::comments::set_held_back(c, project, id, p.user_id, body.held, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn require_record(p: &Principal, project: ProjectId) -> Result<(), ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(p, Cap::ClientDecisionRecord, project)
}

/// The logged comment must be on `version` (the path's), else `404`.
async fn logged_on(
    c: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    version: VersionId,
) -> Result<(), ApiError> {
    let on: Option<Uuid> = sqlx::query_scalar(
        "select version_id from app.comments where id = $1 and project_id = $2 \
         and deleted_at is null and side = 'client'",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(c)
    .await?;
    if on == Some(version.as_uuid()) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/logged-comments", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = NewLoggedBody,
    responses((status = 201, body = CommentCreated), (status = 400), (status = 404), (status = 422))
)]
async fn create_logged(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<NewLoggedBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_record(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let anchor = body.anchor.input()?;
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        visible_version(c, &p, project, version).await?;
        let new = NewComment {
            version,
            item: VersionItemId(body.item_id),
            body: &body.body,
            anchor,
            reopens: body.reopens.map(CommentId),
            whole_version: false,
        };
        outcome_of(db::comments::create_logged(c, project, p.user_id, &new, now).await?)
    })
    .await?;
    Ok(created(id))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/logged-comments/bulk", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = BulkLoggedBody,
    responses((status = 201, body = BulkLoggedCreated), (status = 400), (status = 404), (status = 422))
)]
async fn create_logged_bulk(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<BulkLoggedBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_record(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.items.is_empty() {
        return Err(ApiError::Unprocessable("nothing_to_log"));
    }
    if body.items.len() > MAX_BULK_ITEMS {
        return Err(ApiError::Unprocessable("too_many_items"));
    }
    let lines: Vec<LoggedLine> = body
        .items
        .into_iter()
        .map(|i| LoggedLine {
            body: i.body,
            item: i.item_id.map(VersionItemId),
        })
        .collect();
    let now = state.clock.now();
    // A refusal is an error here, so the transaction (every line before it) rolls back.
    let ids = with_user(&state.db, p.user_id, async |c| {
        visible_version(c, &p, project, version).await?;
        outcome_of(
            db::comments::create_logged_many(c, project, version, p.user_id, &lines, now).await?,
        )
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(BulkLoggedCreated {
            ids: ids.into_iter().map(|i| i.as_uuid()).collect(),
        }),
    )
        .into_response())
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/versions/{vid}/logged-comments/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = EditCommentBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn edit_logged(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_comment)): Path<(String, String, String)>,
    body: Result<Json<EditCommentBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_record(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let id: CommentId = parse_id(&raw_comment)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let anchor = body.anchor.map(AnchorBody::input).transpose()?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        logged_on(c, project, id, version).await?;
        outcome_of(
            db::comments::edit_logged(c, project, id, p.user_id, body.body.as_deref(), anchor, now)
                .await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}/logged-comments/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn remove_logged(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_comment)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_record(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let id: CommentId = parse_id(&raw_comment)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        logged_on(c, project, id, version).await?;
        outcome_of(db::comments::delete_logged(c, project, id, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list,
        get_one,
        create,
        edit,
        remove,
        held_back,
        create_logged,
        create_logged_bulk,
        edit_logged,
        remove_logged
    ),
    components(schemas(
        AnchorBody,
        AnchorView,
        CommentAuthor,
        CommentDone,
        Dispute,
        CommentStudio,
        CommentClient,
        BulkLoggedItem,
        BulkLoggedBody,
        BulkLoggedCreated,
        Composer,
        CurrentVersion,
        CommentsClient,
        CommentsStudio,
        CommentCreated,
        NewCommentBody,
        NewLoggedBody,
        EditCommentBody,
        HeldBackBody,
        Pin,
        AnchorKind,
        CommentSide,
        CommentStatus,
        ClientStatus
    ))
)]
pub struct Doc;
