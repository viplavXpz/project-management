//! Reminders of a meeting (`app.sales_meeting_reminders`), visible through the meeting, and the
//! jobs that send them. [`sync`] is the one place a meeting's reminders are worked out: after a
//! booking, a move, a change of the schedule, and by the sweep.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::reminders::{ScheduleKey, lead_zone};
use domain::sales::settings::RepDayKey;
use domain::sales::timeline::{EntryKind, NewEntry};
use sqlx::PgConnection;
use uuid::Uuid;

use super::google::meetings::{self, MeetingRow};
use super::{jobs, people, settings, timeline};

/// The job that sends one reminder: `{ reminder_id, due }` (`due` in epoch seconds).
pub const SEND_JOB: &str = "meeting.send_reminder";

/// Why a reminder is cancelled, skipped or left alone when the lead has moved on. One cancelled
/// for this reason comes back if the lead returns to the meeting stage.
pub const LEFT_STAGE: &str = "the lead is no longer at meeting stage";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ReminderRow {
    pub id: Uuid,
    pub meeting_id: Uuid,
    pub reminder_key: String,
    pub channel: String,
    pub label: String,
    pub due_at: DateTime<Utc>,
    pub meeting_at: DateTime<Utc>,
    /// `pending`, `sending`, `sent`, `skipped`, `failed` or `cancelled`.
    pub state: String,
    pub reason: Option<String>,
}

const COLS: &str =
    "id, meeting_id, reminder_key, channel, label, due_at, meeting_at, state, reason";

pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<ReminderRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meeting_reminders where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// The reminders of these meetings, soonest first.
pub async fn of_meetings(
    conn: &mut PgConnection,
    meetings: &[Uuid],
) -> Result<Vec<ReminderRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meeting_reminders where meeting_id = any($1) \
         order by due_at, channel desc"
    ))
    .bind(meetings)
    .fetch_all(conn)
    .await
}

/// Set what became of a reminder.
pub async fn set_state(
    conn: &mut PgConnection,
    id: Uuid,
    state: &str,
    reason: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_meeting_reminders set state = $2, reason = left($3, 500), \
           updated_at = $4 where id = $1",
    )
    .bind(id)
    .bind(state)
    .bind(reason)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Take a pending reminder to send it. `false` when it is no longer pending.
pub async fn take(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "update app.sales_meeting_reminders set state = 'sending', updated_at = $2 \
         where id = $1 and state = 'pending'",
    )
    .bind(id)
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected()
        == 1)
}

pub async fn delete(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("delete from app.sales_meeting_reminders where id = $1")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Cancel one pending reminder of `meeting` (a person's choice; a move does not bring it back).
/// The row when there was one.
pub async fn cancel_one(
    conn: &mut PgConnection,
    meeting: Uuid,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<ReminderRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "update app.sales_meeting_reminders set state = 'cancelled', updated_at = $3 \
         where id = $2 and meeting_id = $1 and state = 'pending' returning {COLS}"
    ))
    .bind(meeting)
    .bind(id)
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// The meeting was cancelled: so are its reminders still to go.
pub async fn cancel_meeting(
    conn: &mut PgConnection,
    meeting: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_meeting_reminders set state = 'cancelled', \
           reason = 'the meeting was cancelled', updated_at = $2 \
         where meeting_id = $1 and state = 'pending'",
    )
    .bind(meeting)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Meta reported later that a reminder's WhatsApp message did not arrive (a bad number, say):
/// the reminder is failed and on the lead's Activity (not in the Inbox: the lead said nothing).
/// Nothing for any other message, or when already noted.
pub async fn delivery_failed(
    conn: &mut PgConnection,
    studio: StudioId,
    wa_message_id: &str,
    why: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let hit: Option<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "select r.id, r.meeting_id, m.person_id from app.sales_wa_messages m \
         join app.sales_meeting_reminders r \
           on m.idem_key like 'reminder:' || r.id::text || ':%' \
         where m.studio_id = $1 and m.wa_message_id = $2 and r.state = 'sent'",
    )
    .bind(studio.as_uuid())
    .bind(wa_message_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((id, meeting, person)) = hit else {
        return Ok(());
    };
    let person = SalesPersonId(person);
    set_state(conn, id, "failed", Some(why), now).await?;
    let summary = format!("Meeting reminder not delivered on WhatsApp ({why})");
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor: None,
            kind: EntryKind::Meeting,
            summary,
            data: serde_json::json!({ "meeting_id": meeting, "reminder": true, "failed": true }),
            ref_id: Some(meeting),
        },
    )
    .await?;
    Ok(())
}

/// The booking rep's own zone.
pub async fn rep_zone(conn: &mut PgConnection, rep: UserId) -> Result<String, sqlx::Error> {
    Ok(settings::rep_get::<RepDayKey>(conn, rep).await?.time_zone)
}

/// Make the reminders of a booked meeting match the schedule, its time and its lead: add the
/// ones still ahead (each with its job), move the ones whose time changed, and drop pending
/// ones the schedule no longer has. A reminder a person cancelled stays cancelled; one already
/// dealt with for this meeting time is left alone. Times that have passed are skipped. A lead no
/// longer at meeting stage gets none: the ones still to go are cancelled. A booking Google never
/// confirmed gets none either (round 3, 5.2).
pub async fn sync(
    conn: &mut PgConnection,
    studio: StudioId,
    meeting: &MeetingRow,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if !meeting.is_booked() {
        return Ok(());
    }
    let Some(person) = people::person(conn, SalesPersonId(meeting.person_id)).await? else {
        return Ok(());
    };
    if person.lane != "meeting" {
        sqlx::query(
            "update app.sales_meeting_reminders set state = 'cancelled', reason = $2, \
               updated_at = $3 where meeting_id = $1 and state = 'pending'",
        )
        .bind(meeting.id)
        .bind(LEFT_STAGE)
        .bind(now)
        .execute(conn)
        .await?;
        return Ok(());
    }
    let schedule = settings::get::<ScheduleKey>(conn, studio).await?;
    let rep = rep_zone(conn, UserId(meeting.rep_id)).await?;
    let zone = lead_zone(person.time_zone.as_deref(), person.country.as_deref(), &rep);
    let mut wanted = Vec::new();
    for r in schedule.reminders.iter().filter(|r| r.on) {
        let Some(due) = r.upcoming(meeting.at, zone, now) else {
            continue;
        };
        for channel in r.channels() {
            wanted.push((r.id.as_str(), channel.as_str(), r.label(), due));
        }
    }
    let have = of_meetings(conn, &[meeting.id]).await?;
    for row in &have {
        let kept = wanted
            .iter()
            .any(|(k, c, ..)| *k == row.reminder_key && *c == row.channel);
        // One already due for this time is left to its job (which checks the schedule).
        if !kept && row.state == "pending" && (row.due_at > now || row.meeting_at != meeting.at) {
            delete(conn, row.id).await?;
        }
    }
    for (key, channel, label, due) in wanted {
        let old = have
            .iter()
            .find(|r| r.reminder_key == key && r.channel == channel);
        if let Some(r) = old {
            let same_time = r.meeting_at == meeting.at;
            let left_stage = r.state == "cancelled" && r.reason.as_deref() == Some(LEFT_STAGE);
            if !left_stage
                && (r.state == "cancelled"
                    || (same_time && r.state != "pending")
                    || (same_time && r.due_at.timestamp() == due.timestamp()))
            {
                continue;
            }
        }
        let id: Uuid = sqlx::query_scalar(
            "insert into app.sales_meeting_reminders \
               (studio_id, meeting_id, reminder_key, channel, label, due_at, meeting_at, \
                state, created_at, updated_at) \
             values ($1, $2, $3, $4, $5, $6, $7, 'pending', $8, $8) \
             on conflict (meeting_id, reminder_key, channel) do update set \
               label = excluded.label, due_at = excluded.due_at, \
               meeting_at = excluded.meeting_at, state = 'pending', reason = null, \
               updated_at = excluded.updated_at \
             returning id",
        )
        .bind(studio.as_uuid())
        .bind(meeting.id)
        .bind(key)
        .bind(channel)
        .bind(&label)
        .bind(due)
        .bind(meeting.at)
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
        jobs::enqueue(
            conn,
            studio,
            SEND_JOB,
            &serde_json::json!({ "reminder_id": id, "due": due.timestamp() }),
            // With the row's id: a reminder dropped and added again is a new row, and the old
            // row's queued job (same time) must not stand in for it.
            &format!(
                "meeting:{}:{key}:{channel}:{}:{id}",
                meeting.id,
                due.timestamp()
            ),
            due,
        )
        .await?;
    }
    Ok(())
}

/// [`sync`] the person's meetings still ahead: after their status changed.
pub async fn sync_person(
    conn: &mut PgConnection,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    for m in meetings::for_person(conn, person, 100).await? {
        if m.is_booked() && m.at > now {
            sync(conn, StudioId(m.studio_id), &m, now).await?;
        }
    }
    Ok(())
}

/// [`sync`] every booked meeting still ahead: after the schedule changed.
pub async fn sync_all(
    conn: &mut PgConnection,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    for m in meetings::upcoming(conn, now).await? {
        sync(conn, studio, &m, now).await?;
    }
    Ok(())
}

/// [`sync`] the meetings still ahead that have no reminders (booked before this feature, or
/// through the release before) or reminders worked out for another time. Only bookings Google
/// confirmed (round 3, 5.2).
pub async fn sweep(
    conn: &mut PgConnection,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let stale: Vec<Uuid> = sqlx::query_scalar(
        "select m.id from app.sales_meetings m \
         where m.state = 'booked' and m.confirmed_at is not null and m.at > $1 \
           and (not exists (select 1 from app.sales_meeting_reminders r where r.meeting_id = m.id) \
                or exists (select 1 from app.sales_meeting_reminders r \
                           where r.meeting_id = m.id and r.state = 'pending' \
                             and r.meeting_at <> m.at)) \
         order by m.at limit 500",
    )
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    for id in stale {
        if let Some(m) = meetings::get(conn, id).await? {
            sync(conn, studio, &m, now).await?;
        }
    }
    Ok(())
}
