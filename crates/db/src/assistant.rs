//! The AI helper's settings and usage (migrations 0080, 0081). Run inside a `with_user`
//! transaction as the person: the settings row is the studio's, the usage rows their own, and the
//! studio's monthly total comes from a definer function that answers a number only.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;

/// The studio's helper switch and limits. No row means these defaults: the helper off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    /// Messages one person may send in a day.
    pub daily_messages: i32,
    /// The studio's monthly cap, in Gemini tokens.
    pub monthly_tokens: i64,
    /// When the Admins were last told the month passed 80% of the cap.
    pub warned_at: Option<DateTime<Utc>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            daily_messages: 100,
            monthly_tokens: 20_000_000,
            warned_at: None,
        }
    }
}

/// The caller's studio's settings (the defaults when there is no row).
pub async fn settings(c: &mut PgConnection) -> Result<Settings, sqlx::Error> {
    let row: Option<(bool, i32, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select enabled, daily_messages, monthly_tokens, warned_at from app.assistant_settings \
         where studio_id = app.current_studio_id()",
    )
    .fetch_optional(c)
    .await?;
    Ok(row
        .map(
            |(enabled, daily_messages, monthly_tokens, warned_at)| Settings {
                enabled,
                daily_messages,
                monthly_tokens,
                warned_at,
            },
        )
        .unwrap_or_default())
}

/// Count one message for `user` on `day` unless they already sent `daily_limit`. `false` when
/// the limit is reached (nothing is counted). One statement, so two messages at once cannot both
/// take the last place.
pub async fn count_message(
    c: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    day: NaiveDate,
    daily_limit: i32,
) -> Result<bool, sqlx::Error> {
    if daily_limit <= 0 {
        return Ok(false);
    }
    let counted: Option<i32> = sqlx::query_scalar(
        "insert into app.assistant_usage as u (studio_id, user_id, day, messages) \
         values ($1, $2, $3, 1) \
         on conflict (user_id, day) do update set messages = u.messages + 1 \
         where u.messages < $4 \
         returning u.messages",
    )
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .bind(day)
    .bind(daily_limit)
    .fetch_optional(c)
    .await?;
    Ok(counted.is_some())
}

/// Add the tokens one message cost to `user`'s row for `day` (made by [`count_message`]).
pub async fn add_tokens(
    c: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    day: NaiveDate,
    tokens: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.assistant_usage as u (studio_id, user_id, day, tokens) \
         values ($1, $2, $3, $4) \
         on conflict (user_id, day) do update set tokens = u.tokens + excluded.tokens",
    )
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .bind(day)
    .bind(tokens.max(0))
    .execute(c)
    .await?;
    Ok(())
}

/// The caller's studio's tokens from `from` to `to` (both included), everyone's.
pub async fn studio_tokens(
    c: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select app.assistant_studio_tokens($1, $2)")
        .bind(from)
        .bind(to)
        .fetch_one(c)
        .await
}

/// Mark this month's 80% notice as sent. `true` only for the call that did it: the notice goes
/// once per month (`month_start` is the month's first instant, IST).
pub async fn claim_warning(
    c: &mut PgConnection,
    month_start: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.assistant_claim_warning($1, $2)")
        .bind(month_start)
        .bind(now)
        .fetch_one(c)
        .await
}

/// A stored change card (migration 0082), as its maker reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: uuid::Uuid,
    /// The card's lines, as `domain::assistant::card::CardLine` serialises them.
    pub lines: serde_json::Value,
    /// `open`, `applying`, `done` or `cancelled`.
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub outcomes: Option<serde_json::Value>,
}

/// Store a new open card for `user` (the caller).
pub async fn insert_card(
    c: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    id: uuid::Uuid,
    lines: &serde_json::Value,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.assistant_cards (id, studio_id, user_id, lines, created_at, expires_at) \
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .bind(lines)
    .bind(created_at)
    .bind(expires_at)
    .execute(c)
    .await?;
    Ok(())
}

type CardRow = (
    uuid::Uuid,
    serde_json::Value,
    String,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<serde_json::Value>,
);

/// The caller's card `id`; `None` for one that is not theirs (row-level security) or not there.
pub async fn card(c: &mut PgConnection, id: uuid::Uuid) -> Result<Option<Card>, sqlx::Error> {
    let row: Option<CardRow> = sqlx::query_as(
        "select id, lines, state, created_at, expires_at, outcomes from app.assistant_cards \
         where id = $1 and user_id = app.current_user_id()",
    )
    .bind(id)
    .fetch_optional(c)
    .await?;
    Ok(row.map(
        |(id, lines, state, created_at, expires_at, outcomes)| Card {
            id,
            lines,
            state,
            created_at,
            expires_at,
            outcomes,
        },
    ))
}

/// The caller's card `id`, locked for update until the transaction ends (Confirm, an answer and
/// Cancel each move its state under this lock); `None` as [`card`].
pub async fn lock_card(c: &mut PgConnection, id: uuid::Uuid) -> Result<Option<Card>, sqlx::Error> {
    let row: Option<CardRow> = sqlx::query_as(
        "select id, lines, state, created_at, expires_at, outcomes from app.assistant_cards \
         where id = $1 and user_id = app.current_user_id() for update",
    )
    .bind(id)
    .fetch_optional(c)
    .await?;
    Ok(row.map(
        |(id, lines, state, created_at, expires_at, outcomes)| Card {
            id,
            lines,
            state,
            created_at,
            expires_at,
            outcomes,
        },
    ))
}

/// Move the caller's card `id` to `state`, keeping what became of its lines (`outcomes`, `None`
/// leaves them as they are).
pub async fn set_card_state(
    c: &mut PgConnection,
    id: uuid::Uuid,
    state: &str,
    outcomes: Option<&serde_json::Value>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.assistant_cards set state = $2, outcomes = coalesce($3, outcomes) \
         where id = $1 and user_id = app.current_user_id()",
    )
    .bind(id)
    .bind(state)
    .bind(outcomes)
    .execute(c)
    .await?;
    Ok(())
}

/// Cancel the caller's open cards (a new card replaces them).
pub async fn cancel_open_cards(c: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.assistant_cards set state = 'cancelled' \
         where user_id = app.current_user_id() and state = 'open'",
    )
    .execute(c)
    .await?;
    Ok(())
}

/// A stored project draft (migrations 0121, 0130), as its maker reads it: what the helper filled
/// in and what the person changed on the Create screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub id: uuid::Uuid,
    /// The change the model last gave, by names (`api::draft::resolve::NamedDraft`).
    pub named: serde_json::Value,
    /// The draft resolved to ids (`api::draft::ProjectDraft`).
    pub draft: serde_json::Value,
    /// What of `named` was not used, and why (`api::draft::resolve::ResolveNote`s).
    pub notes: serde_json::Value,
    /// The parts of the draft the helper filled in.
    pub helper_fields: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// The project the person created from it.
    pub project_id: Option<uuid::Uuid>,
    /// Goes up by one each time the draft is written; 1 when it is stored.
    pub version: i32,
}

/// Store a new draft for `draft.id`'s maker, the caller (`user`, in `studio`).
pub async fn insert_draft(
    c: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    draft: &Draft,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.assistant_drafts \
         (id, studio_id, user_id, named, draft, notes, helper_fields, created_at, expires_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(draft.id)
    .bind(studio.as_uuid())
    .bind(user.as_uuid())
    .bind(&draft.named)
    .bind(&draft.draft)
    .bind(&draft.notes)
    .bind(&draft.helper_fields)
    .bind(draft.created_at)
    .bind(draft.expires_at)
    .execute(c)
    .await?;
    Ok(())
}

type DraftRow = (
    uuid::Uuid,
    serde_json::Value,
    serde_json::Value,
    serde_json::Value,
    serde_json::Value,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<uuid::Uuid>,
    i32,
);

const DRAFT_COLUMNS: &str =
    "id, named, draft, notes, helper_fields, created_at, expires_at, project_id, version";

fn draft_of(row: DraftRow) -> Draft {
    let (id, named, draft, notes, helper_fields, created_at, expires_at, project_id, version) = row;
    Draft {
        id,
        named,
        draft,
        notes,
        helper_fields,
        created_at,
        expires_at,
        project_id,
        version,
    }
}

/// The caller's draft `id`; `None` for one that is not theirs (row-level security) or not there.
pub async fn draft(c: &mut PgConnection, id: uuid::Uuid) -> Result<Option<Draft>, sqlx::Error> {
    let row: Option<DraftRow> = sqlx::query_as(&format!(
        "select {DRAFT_COLUMNS} from app.assistant_drafts \
         where id = $1 and user_id = app.current_user_id()"
    ))
    .bind(id)
    .fetch_optional(c)
    .await?;
    Ok(row.map(draft_of))
}

/// The caller's draft `id`, locked until the transaction ends, so the version just read is the
/// one written over.
pub async fn lock_draft(
    c: &mut PgConnection,
    id: uuid::Uuid,
) -> Result<Option<Draft>, sqlx::Error> {
    let row: Option<DraftRow> = sqlx::query_as(&format!(
        "select {DRAFT_COLUMNS} from app.assistant_drafts \
         where id = $1 and user_id = app.current_user_id() for update"
    ))
    .bind(id)
    .fetch_optional(c)
    .await?;
    Ok(row.map(draft_of))
}

/// Write what `draft` holds over the caller's stored draft of the same id, as its next version.
/// Only while the stored one is still at `draft.version`, and has not made a project: `None`
/// otherwise, and nothing was written. (Whether it has expired is the caller's to check.)
pub async fn update_draft(c: &mut PgConnection, draft: &Draft) -> Result<Option<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "update app.assistant_drafts \
         set named = $3, draft = $4, notes = $5, helper_fields = $6, expires_at = $7, \
             version = version + 1 \
         where id = $1 and user_id = app.current_user_id() and version = $2 \
           and project_id is null \
         returning version",
    )
    .bind(draft.id)
    .bind(draft.version)
    .bind(&draft.named)
    .bind(&draft.draft)
    .bind(&draft.notes)
    .bind(&draft.helper_fields)
    .bind(draft.expires_at)
    .fetch_optional(c)
    .await
}

/// Remember that the caller created `project` from their draft `id`. `false`: it has made a
/// project already (two tabs pressed Create at once), and this one must not stand.
pub async fn set_draft_project(
    c: &mut PgConnection,
    id: uuid::Uuid,
    project: uuid::Uuid,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query(
        "update app.assistant_drafts set project_id = $2 \
         where id = $1 and user_id = app.current_user_id() and project_id is null",
    )
    .bind(id)
    .bind(project)
    .execute(c)
    .await?;
    Ok(done.rows_affected() == 1)
}
