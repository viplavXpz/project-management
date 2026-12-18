//! Relevance at send time (D11): just before a provider call, is the message still true? A send
//! that is not is cancelled with a reason; its in-app notice stays.

use chrono::{DateTime, Utc};
use db::notify_side::{contacts, load_principals, reaches};
use db::review_core::review_facts;
use domain::ids::VersionId;
use domain::notify::catalogue::{Category, Channel, EventKey, spec};
use domain::review::{ReviewState, review_state};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::deliver::SendRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relevance {
    True,
    /// `version_unshared | plan_answered | request_answered | no_longer_waiting |
    /// note_replaced | access_changed | question_closed | no_longer_assigned | finals_withdrawn |
    /// pause_ended | pause_not_told | on_hold_again | recipient_gone | muted`.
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

/// Whether the mute of `send`'s channel is overridden: its category keeps one channel and the
/// other one cannot reach the person now ([`crate::fanout::last_channel_overrides_mute`]).
async fn last_channel_in_force(
    conn: &mut PgConnection,
    send: &SendRow,
    category: Category,
    live: (bool, bool),
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    if !category.keeps_one_channel() {
        return Ok(false);
    }
    let Some(contact) = contacts(conn, &[send.user], now).await?.pop() else {
        return Ok(false);
    };
    Ok(crate::fanout::last_channel_overrides_mute(
        live.0,
        live.1,
        &contact,
        Some(category),
        send.channel,
    ))
}

/// Whether `send` is still worth sending at `now`.
pub async fn still_true(
    conn: &mut PgConnection,
    send: &SendRow,
    now: DateTime<Utc>,
    // Whether email and WhatsApp notifications are switched on (the channels' own switches).
    live: (bool, bool),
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
        // A mute does not hold when the person has no other way of hearing it (SPEC-2).
        if on == Some(false) && !last_channel_in_force(conn, send, category, live, now).await? {
            return Ok(Relevance::Cancelled("muted"));
        }
    }

    // The subject, from the outbox row (pruned rows: nothing to re-check).
    let subject: Option<(String, Option<Uuid>, Value, DateTime<Utc>)> = match send.outbox_id {
        Some(id) => {
            sqlx::query_as(
                "select action, subject_id, data, at from app.notify_outbox where id = $1",
            )
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?
        }
        None => None,
    };
    let Some((_action, subject_id, data, outbox_at)) = subject else {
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
        // Shared after all before the message went (held for quiet hours): no news any more.
        EventKey::ShareFailed => {
            let shared: bool = sqlx::query_scalar(
                "select exists (select 1 from app.versions where id = $1 and visibility = 'shared')",
            )
            .bind(subject_id)
            .fetch_one(&mut *conn)
            .await?;
            if shared {
                Relevance::Cancelled("shared_since")
            } else {
                Relevance::True
            }
        }
        EventKey::ClientReady => {
            let Some(version) = subject_id else {
                return Ok(Relevance::True);
            };
            // Approved, unshared or replaced by a newer version: nothing left to send.
            match review_facts(conn, VersionId(version)).await? {
                Some(f) if domain::review::client_may_comment(&f).is_ok() => Relevance::True,
                _ => Relevance::Cancelled("no_longer_waiting"),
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
        // Taken back, or the files changed, before the message went.
        EventKey::QcRequested => {
            let still: bool = sqlx::query_scalar(
                "select exists (select 1 from app.qc_requests where id = $1 and state = 'asked')",
            )
            .bind(subject_id)
            .fetch_one(&mut *conn)
            .await?;
            if still {
                Relevance::True
            } else {
                Relevance::Cancelled("no_longer_waiting")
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
        EventKey::Reminder if send.batch_items.as_array().is_some_and(|a| !a.is_empty()) => {
            if crate::reminders::items_left(conn, send, now)
                .await?
                .is_empty()
            {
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
            if crate::waiting::still_waiting(conn, send.studio, project, key, now).await? {
                Relevance::True
            } else {
                Relevance::Cancelled("no_longer_waiting")
            }
        }
        // Released, then taken back before the message went (held for quiet hours, an email
        // pause): saying "ready to download" now would be false (NOTIFY-4).
        EventKey::FinalsReleased => {
            let Some(project) = send.project else {
                return Ok(Relevance::True);
            };
            let label = data.get("label").and_then(Value::as_str);
            let number = data.get("client_number").and_then(Value::as_i64);
            let withdrawn: bool = sqlx::query_scalar(
                "select exists (select 1 from app.notify_outbox o                  where o.studio_id = $1 and o.project_id = $2 and o.source = 'history'                    and o.action = 'finals_withdrawn' and o.at > $3                    and (($4::text is not null and o.data ->> 'label' = $4)                      or ($5::bigint is not null and (o.data ->> 'client_number')::bigint = $5)))",
            )
            .bind(send.studio.as_uuid())
            .bind(project.as_uuid())
            .bind(outbox_at)
            .bind(label)
            .bind(number)
            .fetch_one(&mut *conn)
            .await?;
            if withdrawn {
                Relevance::Cancelled("finals_withdrawn")
            } else {
                Relevance::True
            }
        }
        // Picked up again before the message went (held for quiet hours): it is not on hold.
        EventKey::ProjectPaused => {
            let open: bool = sqlx::query_scalar(
                "select exists (select 1 from app.project_pauses \
                   where id = $1 and resumed_at is null)",
            )
            .bind(subject_id)
            .fetch_one(&mut *conn)
            .await?;
            if open {
                Relevance::True
            } else {
                Relevance::Cancelled("pause_ended")
            }
        }
        // "Back on" answers "on hold". Somebody who never got that message, about a pause that
        // cost no working day, has nothing to learn: no date moved, and "is back on" would be the
        // first they hear of any hold. A pause that did cost days is told all the same: the dates
        // or the feedback day are others now, and the words say how long it was on hold.
        EventKey::ProjectResumed => {
            let days = data.get("days").and_then(Value::as_i64).unwrap_or(0);
            let moved = data
                .get("moves")
                .and_then(Value::as_array)
                .is_some_and(|m| !m.is_empty());
            let (told, again): (bool, bool) = sqlx::query_as(
                "select exists (select 1 from app.notify_sends s \
                           join app.notify_outbox o on o.id = s.outbox_id \
                           where s.user_id = $1 and s.channel = $2 and s.event = 'project_paused' \
                             and o.subject_id = $3 and s.sent_at is not null), \
                        exists (select 1 from app.project_pauses \
                           where project_id = $4 and resumed_at is null)",
            )
            .bind(send.user.as_uuid())
            .bind(send.channel.as_str())
            .bind(subject_id)
            .bind(send.project.map(|p| p.as_uuid()))
            .fetch_one(&mut *conn)
            .await?;
            if again && !moved {
                // On hold again already: that message goes, and this one would deny it.
                Relevance::Cancelled("on_hold_again")
            } else if days < 1 && !told {
                Relevance::Cancelled("pause_not_told")
            } else {
                Relevance::True
            }
        }
        // Answered, confirmed, or a new plan was sent before the message went.
        EventKey::PlanQuestion => {
            let open: bool = sqlx::query_scalar(
                "select exists (select 1 from app.plan_questions q \
                   where q.id = $1 and app.plan_question_open(q))",
            )
            .bind(subject_id)
            .fetch_one(&mut *conn)
            .await?;
            if open {
                Relevance::True
            } else {
                Relevance::Cancelled("question_closed")
            }
        }
        // The access was extended, shortened or made permanent since: that day is not the end.
        EventKey::AccessEnding => {
            let said = data.get("ends_on").and_then(Value::as_str);
            let now_ends: Option<chrono::NaiveDate> = sqlx::query_scalar(
                "select access_ends_on from app.studio_memberships where user_id = $1",
            )
            .bind(send.user.as_uuid())
            .fetch_optional(&mut *conn)
            .await?
            .flatten();
            if now_ends.map(|d| d.to_string()).as_deref() == said {
                Relevance::True
            } else {
                Relevance::Cancelled("access_changed")
            }
        }
        // Decisions, withdrawals, the digest, clashes, alerts and tests are always true.
        _ => Relevance::True,
    })
}
