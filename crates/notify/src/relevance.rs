//! Relevance at send time (D11): just before a provider call, is the message still true? A send
//! that is not is cancelled with a reason; its in-app notice stays.

use chrono::{DateTime, Utc};
use db::notify_side::{load_principals, reaches};
use db::review_core::review_facts;
use domain::ids::VersionId;
use domain::notify::catalogue::{Channel, EventKey, spec};
use domain::review::{ReviewState, review_state};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::deliver::SendRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relevance {
    True,
    /// `version_unshared | plan_answered | request_answered | no_longer_waiting |
    /// note_replaced | no_longer_assigned | recipient_gone | muted`.
    Cancelled(&'static str),
}

/// The batch items of an `AssignedToYou` send still assigned to its recipient.
pub async fn assigned_items_left(
    conn: &mut PgConnection,
    send: &SendRow,
) -> Result<Vec<Value>, sqlx::Error> {
    let items: Vec<Value> = send.batch_items.as_array().cloned().unwrap_or_default();
    let mut left = vec![];
    for item in items {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());
        let still = match (item.get("kind").and_then(Value::as_str), id) {
            (Some("comment"), Some(id)) => {
                sqlx::query_scalar::<_, bool>(
                    "select exists (select 1 from app.comment_assignments \
                   where comment_id = $1 and assignee_id = $2)",
                )
                .bind(id)
                .bind(send.user.as_uuid())
                .fetch_one(&mut *conn)
                .await?
            }
            (Some("task"), Some(id)) => sqlx::query_scalar::<_, bool>(
                "select exists (select 1 from app.tasks where id = $1 and assignee_user_id = $2)",
            )
            .bind(id)
            .bind(send.user.as_uuid())
            .fetch_one(&mut *conn)
            .await?,
            (Some("milestone"), Some(id)) => {
                sqlx::query_scalar::<_, bool>(
                    "select exists (select 1 from app.milestone_assignees \
                   where milestone_id = $1 and user_id = $2)",
                )
                .bind(id)
                .bind(send.user.as_uuid())
                .fetch_one(&mut *conn)
                .await?
            }
            // An item this code does not know is kept (never drop a message by mistake).
            _ => true,
        };
        if still {
            left.push(item);
        }
    }
    Ok(left)
}

/// Whether `send` is still worth sending at `now`.
pub async fn still_true(
    conn: &mut PgConnection,
    send: &SendRow,
    now: DateTime<Utc>,
) -> Result<Relevance, sqlx::Error> {
    // The recipient: still active, and still on the project.
    let found = load_principals(conn, &[send.user], now).await?;
    let Some(p) = found.first() else {
        return Ok(Relevance::Cancelled("recipient_gone"));
    };
    if let Some(project) = send.project
        && !reaches(p, project)
    {
        return Ok(Relevance::Cancelled("recipient_gone"));
    }
    // The category and channel are still on (a fallback email ignores the email mute, D7).
    let s = spec(send.event);
    // The studio inbox's copy of a WhatsApp reply is nobody's to mute (S3).
    let to_inbox = send.payload.get("inbox").and_then(Value::as_bool) == Some(true);
    let ignore_mute = s.ignores_mutes
        || to_inbox
        || (send.channel == Channel::Email && send.fallback_of.is_some());
    if let Some(category) = send.category
        && !ignore_mute
    {
        let on: Option<bool> = sqlx::query_scalar(
            "select enabled from app.notify_prefs where user_id = $1 and category = $2 and channel = $3",
        )
        .bind(send.user.as_uuid())
        .bind(category.as_str())
        .bind(send.channel.as_str())
        .fetch_optional(&mut *conn)
        .await?;
        if on == Some(false) {
            return Ok(Relevance::Cancelled("muted"));
        }
    }

    // The subject, from the outbox row (pruned rows: nothing to re-check).
    let subject: Option<(String, Option<Uuid>, Value)> = match send.outbox_id {
        Some(id) => {
            sqlx::query_as("select action, subject_id, data from app.notify_outbox where id = $1")
                .bind(id)
                .fetch_optional(&mut *conn)
                .await?
        }
        None => None,
    };
    let Some((_action, subject_id, data)) = subject else {
        return Ok(Relevance::True);
    };
    Ok(match send.event {
        EventKey::ReviewReady => {
            let Some(version) = subject_id else {
                return Ok(Relevance::True);
            };
            match review_facts(conn, VersionId(version)).await? {
                None => Relevance::Cancelled("version_unshared"),
                Some(f) if !f.version_shared => Relevance::Cancelled("version_unshared"),
                Some(f) if review_state(&f) != ReviewState::WithClient => {
                    Relevance::Cancelled("no_longer_waiting")
                }
                Some(_) => Relevance::True,
            }
        }
        EventKey::PlanSent => {
            let version = data.get("version").and_then(Value::as_i64).unwrap_or(1);
            let still: bool = sqlx::query_scalar(
                "select exists (select 1 from app.plan_snapshots \
                   where project_id = $1 and version = $2 and status = 'sent')",
            )
            .bind(send.project.map(|p| p.as_uuid()))
            .bind(i32::try_from(version).unwrap_or(i32::MAX))
            .fetch_one(&mut *conn)
            .await?;
            if still {
                Relevance::True
            } else {
                Relevance::Cancelled("plan_answered")
            }
        }
        EventKey::DateChangeRequested => {
            let still: bool = sqlx::query_scalar(
                "select exists (select 1 from app.date_change_requests where id = $1 and status = 'pending')",
            )
            .bind(subject_id)
            .fetch_one(&mut *conn)
            .await?;
            if still {
                Relevance::True
            } else {
                Relevance::Cancelled("request_answered")
            }
        }
        EventKey::AssignedToYou => {
            if assigned_items_left(conn, send).await?.is_empty() {
                Relevance::Cancelled("no_longer_assigned")
            } else {
                Relevance::True
            }
        }
        EventKey::StudioNote => {
            // Still the project's current note (a newer post, or clearing it, replaces it).
            let named = data
                .get("note_id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok());
            let (Some(named), Some(project)) = (named, send.project) else {
                return Ok(Relevance::True);
            };
            let current: Option<Uuid> = sqlx::query_scalar(
                "select id from app.studio_notes where project_id = $1                  order by posted_at desc, id desc limit 1",
            )
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            if current == Some(named) {
                Relevance::True
            } else {
                Relevance::Cancelled("note_replaced")
            }
        }
        // A day's list of reminders goes while anything on it still waits (delivery then says
        // only what still does).
        EventKey::Reminder if send.batch_count > 1 => {
            if crate::reminders::items_left(conn, send).await?.is_empty() {
                Relevance::Cancelled("no_longer_waiting")
            } else {
                Relevance::True
            }
        }
        EventKey::Reminder => {
            // Approved, confirmed, answered, recorded or withdrawn since the scan: stop.
            let (Some(key), Some(project)) =
                (data.get("key").and_then(Value::as_str), send.project)
            else {
                return Ok(Relevance::True);
            };
            if crate::waiting::still_waiting(conn, send.studio, project, key).await? {
                Relevance::True
            } else {
                Relevance::Cancelled("no_longer_waiting")
            }
        }
        // Decisions, releases, withdrawals, the digest, clashes, alerts and tests are always
        // true.
        _ => Relevance::True,
    })
}
