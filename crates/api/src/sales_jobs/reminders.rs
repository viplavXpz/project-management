//! Automatic meeting reminders to the lead (kinds `meeting.<name>`; owner, 22 Dec 2026).
//!
//! - `meeting.send_reminder { reminder_id, due }`: send one reminder, on WhatsApp from the sales
//!   number or by email from the booking rep's Gmail. Everything is checked again when it runs:
//!   the meeting is still booked at the same time, the lead may be contacted that way, the
//!   schedule still has the reminder, and it has not been sent. Sent or not, it is written on the
//!   lead's Activity (never in the Inbox, which is for what leads say). A lead no longer at
//!   meeting stage gets nothing. Nothing goes to reps.
//! - `meeting.reminder_sweep` (every 15 minutes): reminders for meetings that have none yet
//!   (booked before this feature, or through the release before).
//!
//! A reminder is marked `sending` before anything leaves, so a run that died in the middle is
//! never repeated. A provider that did not answer is tried again only when it surely sent
//! nothing (the connection never opened, or "too many requests"); any other silence may come
//! after the message went, so the reminder is marked "may have gone" and not sent again (round 2,
//! 5.8: one reminder could reach the client up to 4 times).
//!
//! Round 6: Meta refusing a WhatsApp reminder at once with 131050 opts the lead out of WhatsApp
//! (B18, 3.7); the thread then says what any WhatsApp send says, not the job's own sentence.
//! Gmail's daily sending limit fails the email reminder in those words, not retried (3.5).

use chrono::{DateTime, Utc};
use db::sales::chat::{messages, templates as wa_templates};
use db::sales::google::{connections, meetings, templates, threads};
use db::sales::jobs::JobCtx;
use db::sales::reminders::{self, ReminderRow, SEND_JOB};
use db::sales::{access, people, settings, timeline, with_system};
use domain::ids::UserId;
use domain::sales::chat::templates::{
    FillMeeting, FillPerson, MergeVar, fill_reminder, render_preview,
};
use domain::sales::google::links;
use domain::sales::google::profile::RepProfileKey;
use domain::sales::google::templates::{meeting_parts, render};
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::reminders::{
    Channel, EMAIL_TEMPLATE_NAME, ScheduleKey, WA_TEMPLATE, WA_TEMPLATE_NO_LINK, lead_zone,
    meeting_at_words, meeting_when,
};
use domain::sales::timeline::{EntryKind, NewEntry};
use providers::ProviderError;
use providers::gmail::{MailError, OutAttachment, OutMail};
use providers::whatsapp::TemplateParam;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;
use crate::routes::sales::google::{Sender, long_day, sent_message_id, vars_for};
use crate::sales_deps::google::{Ctx, GoogleAuthError, access_token, refreshed_token};

pub const SWEEP: &str = "meeting.reminder_sweep";

/// The job runner's last try (`sales_jobs.max_attempts`).
const LAST_ATTEMPT: i32 = 4;

/// Why a WhatsApp reminder is not sent to a lead with only office lines (kept on the reminder).
pub const NO_MOBILE_FOR_WHATSAPP: &str = "the lead has no mobile number, only office lines";

/// Why a reminder is not tried again after the provider took it but did not answer.
pub const MAY_HAVE_GONE: &str = "it may or may not have gone out, so it was not sent again";

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![(SEND_JOB, send as Handler), (SWEEP, sweep as Handler)]
}

pub fn periodic() -> Vec<Periodic> {
    vec![Periodic {
        kind: SWEEP,
        every: chrono::Duration::minutes(15),
    }]
}

fn retry(e: sqlx::Error) -> JobError {
    JobError::Retry(e.to_string())
}

fn sweep(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        with_system(&state.db, ctx.studio, async |c| {
            reminders::sweep(c, ctx.studio, ctx.now).await
        })
        .await
        .map_err(retry)
    })
}

fn send(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move { run_send(&state, &ctx).await })
}

/// The reminder being dealt with.
#[derive(Clone)]
struct Job {
    row: ReminderRow,
    channel: Channel,
    person: SalesPersonId,
    owner: Option<UserId>,
}

impl Job {
    /// Write on the lead's Activity and tell the open screens.
    async fn note(
        &self,
        c: &mut PgConnection,
        ctx: &JobCtx,
        kind: EntryKind,
        summary: String,
        data: serde_json::Value,
        ref_id: Option<Uuid>,
    ) -> Result<(), sqlx::Error> {
        timeline::add(
            c,
            ctx.studio,
            &NewEntry {
                person: self.person,
                at: ctx.now,
                actor: None,
                kind,
                summary,
                data,
                ref_id,
            },
        )
        .await?;
        people::hint_person(c, ctx.studio, self.owner, self.person).await
    }

    /// Not sent, with the reason kept on the reminder only.
    async fn skip_quietly(
        &self,
        c: &mut PgConnection,
        ctx: &JobCtx,
        why: &str,
    ) -> Result<(), sqlx::Error> {
        tracing::info!(reminder = %self.row.id, reason = why, "meeting reminder skipped");
        reminders::set_state(c, self.row.id, "skipped", Some(why), ctx.now).await
    }

    /// Not sent, and nothing is wrong: the reason on the Activity.
    async fn skip(&self, c: &mut PgConnection, ctx: &JobCtx, why: &str) -> Result<(), sqlx::Error> {
        self.skip_quietly(c, ctx, why).await?;
        let summary = format!("Meeting reminder not sent {} ({why})", self.channel.words());
        self.note(
            c,
            ctx,
            EntryKind::Meeting,
            summary,
            json!({ "meeting_id": self.row.meeting_id, "reminder": true, "skipped": true }),
            Some(self.row.meeting_id),
        )
        .await
    }

    /// It should have gone and did not: on the Activity. Not the reply flags, which would read
    /// as the lead having written.
    async fn fail(&self, c: &mut PgConnection, ctx: &JobCtx, why: &str) -> Result<(), sqlx::Error> {
        tracing::warn!(reminder = %self.row.id, reason = why, "meeting reminder failed");
        reminders::set_state(c, self.row.id, "failed", Some(why), ctx.now).await?;
        let summary = format!("Meeting reminder not sent {} ({why})", self.channel.words());
        self.note(
            c,
            ctx,
            EntryKind::Meeting,
            summary,
            json!({ "meeting_id": self.row.meeting_id, "reminder": true, "failed": true }),
            Some(self.row.meeting_id),
        )
        .await
    }
}

struct WaGo {
    message: Uuid,
    to: String,
    template: String,
    language: String,
    params: Vec<TemplateParam>,
}

struct MailGo {
    rep: UserId,
    rep_name: String,
    from: String,
    to: String,
    subject: String,
    body: String,
    files: Vec<templates::TemplateFileRow>,
}

enum Go {
    Nothing,
    WhatsApp(Box<Job>, Box<WaGo>),
    Email(Box<Job>, Box<MailGo>),
}

async fn run_send(state: &AppState, ctx: &JobCtx) -> Result<(), JobError> {
    let id = ctx.payload["reminder_id"]
        .as_str()
        .and_then(|s| s.parse::<Uuid>().ok())
        .ok_or_else(|| JobError::Dead("job payload has no reminder_id".into()))?;
    let due = ctx.payload["due"]
        .as_i64()
        .ok_or_else(|| JobError::Dead("job payload has no due".into()))?;
    let go = with_system(&state.db, ctx.studio, async |c| {
        prepare(state, c, ctx, id, due).await
    })
    .await
    .map_err(retry)?;
    match go {
        Go::Nothing => Ok(()),
        Go::WhatsApp(job, go) => send_whatsapp(state, ctx, &job, *go).await,
        Go::Email(job, go) => send_email(state, ctx, &job, *go).await,
    }
}

/// Every check, and the reminder taken (`sending`) when it is to go.
async fn prepare(
    state: &AppState,
    c: &mut PgConnection,
    ctx: &JobCtx,
    id: Uuid,
    due: i64,
) -> Result<Go, sqlx::Error> {
    let Some(row) = reminders::get(c, id).await? else {
        return Ok(Go::Nothing);
    };
    // Moved since (another job has it), or already dealt with.
    if row.due_at.timestamp() != due || !matches!(row.state.as_str(), "pending" | "sending") {
        return Ok(Go::Nothing);
    }
    let Some(channel) = Channel::parse(&row.channel) else {
        return Ok(Go::Nothing);
    };
    let Some(meeting) = meetings::get(c, row.meeting_id).await? else {
        return Ok(Go::Nothing);
    };
    if meeting.state != "booked" {
        reminders::cancel_meeting(c, meeting.id, ctx.now).await?;
        return Ok(Go::Nothing);
    }
    // A booking Google never confirmed is no meeting to remind the client of (round 3, 5.2).
    // The reminder is dropped, not marked: a booking confirmed later gets its own.
    if meeting.confirmed_at.is_none() {
        reminders::delete(c, row.id).await?;
        return Ok(Go::Nothing);
    }
    if meeting.at != row.meeting_at {
        reminders::sync(c, ctx.studio, &meeting, ctx.now).await?;
        return Ok(Go::Nothing);
    }
    let person_id = SalesPersonId(meeting.person_id);
    let Some(person) = people::person(c, person_id).await? else {
        return Ok(Go::Nothing);
    };
    let job = Job {
        channel,
        person: person_id,
        owner: person.owner(),
        row,
    };
    if job.row.state == "sending" {
        job.fail(c, ctx, MAY_HAVE_GONE).await?;
        return Ok(Go::Nothing);
    }
    if meeting.at <= ctx.now {
        job.skip(c, ctx, "the meeting had already started").await?;
        return Ok(Go::Nothing);
    }
    // The status moved on while the meeting stayed booked: no "see you then".
    if person.lane != "meeting" {
        job.skip_quietly(c, ctx, reminders::LEFT_STAGE).await?;
        return Ok(Go::Nothing);
    }
    let schedule = settings::get::<ScheduleKey>(c, ctx.studio).await?;
    let Some(reminder) = schedule.live(&job.row.reminder_key, channel).cloned() else {
        reminders::delete(c, job.row.id).await?;
        return Ok(Go::Nothing);
    };
    let blocked = if person.do_not_contact {
        Some("the lead is marked do not contact")
    } else {
        match channel {
            Channel::WhatsApp => person
                .whatsapp_opt_out
                .then_some("the lead has opted out of WhatsApp"),
            Channel::Email => {
                if person.email_opt_out {
                    Some("the lead has opted out of email")
                } else if person.email.as_deref().is_none_or(|e| e.trim().is_empty()) {
                    Some("the lead has no email address")
                } else if person.email_bounced {
                    Some("their email address bounced")
                } else {
                    None
                }
            }
        }
    };
    if let Some(why) = blocked {
        job.skip(c, ctx, why).await?;
        return Ok(Go::Nothing);
    }
    let rep = UserId(meeting.rep_id);
    let reps = access::sales_reps(c, ctx.studio).await?;
    let rep_ref = reps.into_iter().find(|r| r.user_id == rep);
    let rep_name = rep_ref.as_ref().map(|r| r.name.clone()).unwrap_or_default();
    let rep_zone = reminders::rep_zone(c, rep).await?;
    let zone = lead_zone(
        person.time_zone.as_deref(),
        person.country.as_deref(),
        &rep_zone,
    );
    let when = meeting_when(meeting.at, ctx.now, zone);
    let company = match person.company_id {
        Some(co) => people::company(c, SalesCompanyId(co)).await?,
        None => None,
    };

    match channel {
        Channel::WhatsApp => {
            let link = meeting.meet_url.as_deref().filter(|l| !l.trim().is_empty());
            let name = if link.is_some() {
                WA_TEMPLATE
            } else {
                WA_TEMPLATE_NO_LINK
            };
            // Not set up or not approved by Meta yet: noted on the reminder alone, or every
            // meeting would fill the Activity until it is. Rows still to come are checked again
            // when due, so they go once the template is switched on.
            let Some(t) = wa_templates::active_by_name(c, name).await? else {
                let why = format!("the WhatsApp template {name} is not approved yet");
                job.skip_quietly(c, ctx, &why).await?;
                return Ok(Go::Nothing);
            };
            // A template for the other market is not this lead's (22 Dec 2026).
            if let Some(why) = not_for_market(&t.market, &person.market, "WhatsApp template", name)
            {
                job.skip(c, ctx, &why).await?;
                return Ok(Go::Nothing);
            }
            // Meta refuses an empty parameter, and the message says the invitation went there.
            let email = person
                .email
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty());
            let takes_email = t
                .params
                .iter()
                .any(|p| MergeVar::parse(p) == Some(MergeVar::LeadEmail));
            if takes_email && email.is_none() {
                job.skip_quietly(c, ctx, "the lead has no email address")
                    .await?;
                return Ok(Go::Nothing);
            }
            let rep_email = connections::get(c, rep)
                .await?
                .map(|g| g.email)
                .or_else(|| rep_ref.as_ref().and_then(|r| r.email.clone()));
            let phones = people::phones(c, person_id).await?;
            let Some(main) = phones.iter().find(|p| p.is_main && p.callable()) else {
                if phones.is_empty() {
                    job.skip(c, ctx, "the lead has no phone number").await?;
                } else if phones.iter().all(|p| p.hidden()) {
                    // Only office lines: nothing is wrong, the rep follows up by email (a
                    // lead moved on stays open with them: the owner, 23 Dec).
                    job.skip_quietly(c, ctx, NO_MOBILE_FOR_WHATSAPP).await?;
                } else {
                    job.fail(c, ctx, "the lead's main number is not a valid number")
                        .await?;
                }
                return Ok(Go::Nothing);
            };
            let values = fill_reminder(
                &t.params,
                &FillPerson {
                    name: &person.name,
                    company: company.as_ref().map(|c| c.name.as_str()),
                    email,
                    rep_email: rep_email.as_deref(),
                },
                &rep_name,
                &FillMeeting {
                    when: &when,
                    at: &meeting_at_words(meeting.at, zone),
                    link,
                },
            );
            if !reminders::take(c, job.row.id, ctx.now).await? {
                return Ok(Go::Nothing);
            }
            let body = render_preview(&t.name, &t.preview, &t.params, &values);
            let begun = messages::begin_send(
                c,
                &messages::NewOut {
                    studio: ctx.studio,
                    person: person_id,
                    rep,
                    idem_key: Some(&format!("reminder:{}:{due}", job.row.id)),
                    template: Some(&t.name),
                    body: &body,
                    now: ctx.now,
                },
            )
            .await?;
            // A message already past `queued` went (or was refused) in an earlier run.
            if begun.replay && begun.message.status != "queued" {
                let state = if begun.message.status == "failed" {
                    "failed"
                } else {
                    "sent"
                };
                reminders::set_state(c, job.row.id, state, None, ctx.now).await?;
                return Ok(Go::Nothing);
            }
            let params = values
                .into_iter()
                .enumerate()
                .map(|(i, value)| TemplateParam {
                    name: t.param_names.get(i).filter(|n| !n.is_empty()).cloned(),
                    value,
                })
                .collect();
            let go = WaGo {
                message: begun.message.id,
                to: main.e164.clone(),
                template: t.name,
                language: t.language,
                params,
            };
            Ok(Go::WhatsApp(Box::new(job), Box::new(go)))
        }
        Channel::Email => {
            let all = templates::list(c, false).await?;
            let chosen = all.into_iter().find(|t| match reminder.email_template_id {
                Some(id) => t.id == id,
                None => t.name == EMAIL_TEMPLATE_NAME,
            });
            let Some(template) = chosen else {
                job.skip(c, ctx, "its email template is missing").await?;
                return Ok(Go::Nothing);
            };
            if !template.active {
                let why = format!("the email template {} is switched off", template.name);
                job.skip(c, ctx, &why).await?;
                return Ok(Go::Nothing);
            }
            if let Some(why) = not_for_market(
                &template.market,
                &person.market,
                "email template",
                &template.name,
            ) {
                job.skip(c, ctx, &why).await?;
                return Ok(Go::Nothing);
            }
            if !state.sales.google.is_set_up(&state.config) {
                job.skip(c, ctx, "email is not set up on this server")
                    .await?;
                return Ok(Go::Nothing);
            }
            let google = connections::get(c, rep).await?.filter(|g| g.is_connected());
            let (Some(rep_ref), Some(google)) = (rep_ref, google) else {
                let who = if rep_name.is_empty() {
                    "the rep".to_string()
                } else {
                    rep_name
                };
                let why = format!("{who}'s Google account is not connected");
                job.fail(c, ctx, &why).await?;
                return Ok(Go::Nothing);
            };
            let profile = settings::rep_get::<RepProfileKey>(c, rep).await?;
            let status = people::status_names(c).await?.label(&person.status);
            let mut vars = vars_for(
                &person,
                company.as_ref(),
                &Sender {
                    name: &rep_ref.name,
                    email: &google.email,
                    profile: &profile,
                },
                &status,
                &rep_zone,
            );
            // This meeting, in the lead's time.
            let (date, time) = meeting_parts(meeting.at, zone.name());
            vars.meeting_date = Some(date);
            vars.meeting_time = Some(time);
            vars.meeting_day = Some(long_day(meeting.at, zone.name()));
            vars.meeting_when = Some(when);
            vars.meet_link = meeting.meet_url.clone();
            let mail = render(&template.subject, &template.body, &vars);
            if let Some(code) = mail.empty.first().or_else(|| mail.unknown.first()) {
                let why = format!("its email template has {{{{{code}}}}} with nothing to fill it");
                job.fail(c, ctx, &why).await?;
                return Ok(Go::Nothing);
            }
            if links::problem(&mail.body).is_some() {
                job.fail(c, ctx, "its email template has a broken link")
                    .await?;
                return Ok(Go::Nothing);
            }
            let files = templates::files_of(c, &[template.id]).await?;
            if !reminders::take(c, job.row.id, ctx.now).await? {
                return Ok(Go::Nothing);
            }
            // An absent meet link leaves an empty line of its own: close the gap.
            let mut body = mail.body.replace("\r\n", "\n");
            while body.contains("\n\n\n") {
                body = body.replace("\n\n\n", "\n\n");
            }
            let go = MailGo {
                rep,
                rep_name: rep_ref.name,
                from: google.email,
                to: person.email.clone().unwrap_or_default(),
                subject: mail.subject.trim().to_string(),
                body,
                files,
            };
            Ok(Go::Email(Box::new(job), Box::new(go)))
        }
    }
}

/// Nothing left (the provider did not answer): back to `pending` and try again, or, on the last
/// try, failed.
async fn not_answered(
    state: &AppState,
    ctx: &JobCtx,
    job: &Job,
    message: Option<Uuid>,
    why: &str,
) -> Result<(), JobError> {
    with_system(&state.db, ctx.studio, async |c| {
        if ctx.attempt < LAST_ATTEMPT {
            reminders::set_state(c, job.row.id, "pending", None, ctx.now).await
        } else {
            if let Some(m) = message {
                messages::fail_send(c, m, why).await?;
            }
            job.fail(c, ctx, why).await
        }
    })
    .await
    .map_err(retry)?;
    if ctx.attempt < LAST_ATTEMPT {
        Err(JobError::Retry(why.to_string()))
    } else {
        Ok(())
    }
}

async fn failed(state: &AppState, ctx: &JobCtx, job: &Job, why: &str) -> Result<(), JobError> {
    with_system(&state.db, ctx.studio, async |c| job.fail(c, ctx, why).await)
        .await
        .map_err(retry)
}

async fn send_whatsapp(
    state: &AppState,
    ctx: &JobCtx,
    job: &Job,
    go: WaGo,
) -> Result<(), JobError> {
    let sender = state.sales.whatsapp.sender(state);
    let sent = sender
        .send_named_template(&go.to, &go.template, &go.language, &go.params)
        .await;
    match sent {
        Ok(wa_id) => with_system(&state.db, ctx.studio, async |c| {
            let m = messages::complete_send(c, go.message, &wa_id.0).await?;
            // Meta's "failed" can arrive before we have saved its id.
            if m.status == "failed" {
                let why = m
                    .error
                    .as_deref()
                    .unwrap_or("WhatsApp could not deliver it");
                return job.fail(c, ctx, why).await;
            }
            reminders::set_state(c, job.row.id, "sent", None, ctx.now).await?;
            let summary = format!("Meeting reminder sent on WhatsApp ({})", job.row.label);
            job.note(
                c,
                ctx,
                EntryKind::WhatsApp,
                summary,
                json!({ "direction": "out", "reminder": true }),
                Some(m.id),
            )
            .await
        })
        .await
        .map_err(retry),
        Err(ProviderError::Rejected(detail)) => {
            let code = providers::whatsapp::refusal_code(&detail);
            let why = domain::sales::chat::refusal::refusal_message(code);
            with_system(&state.db, ctx.studio, async |c| {
                messages::fail_send(c, go.message, why).await?;
                // Meta's 131050 at once: they stopped marketing messages from us, so they are
                // opted out of WhatsApp as B14's signal does (B18; round 6, 3.7).
                if domain::sales::chat::refusal::stopped_marketing(code) {
                    db::sales::chat::inbound::opt_out_stopped_marketing(
                        c, ctx.studio, job.person, go.message, ctx.now,
                    )
                    .await?;
                }
                job.fail(c, ctx, why).await
            })
            .await
            .map_err(retry)
        }
        Err(e @ ProviderError::Unavailable(_)) if providers::whatsapp::surely_not_sent(&e) => {
            not_answered(
                state,
                ctx,
                job,
                Some(go.message),
                domain::sales::chat::refusal::UNREACHABLE,
            )
            .await
        }
        // Meta may have taken it: never sent again.
        Err(ProviderError::Unavailable(detail)) => {
            tracing::warn!(reason = %detail, "meeting reminder on WhatsApp got no answer");
            // The thread says what every WhatsApp send says then (round 6, 3.7); the reminder's
            // own reason stays on the reminder and the Activity.
            with_system(&state.db, ctx.studio, async |c| {
                messages::fail_send(c, go.message, domain::sales::chat::refusal::MAY_HAVE_GONE)
                    .await?;
                job.fail(c, ctx, MAY_HAVE_GONE).await
            })
            .await
            .map_err(retry)
        }
    }
}

async fn send_email(state: &AppState, ctx: &JobCtx, job: &Job, go: MailGo) -> Result<(), JobError> {
    let not_connected = format!("{}'s Google account is not connected", go.rep_name);
    let mut token = match access_token(state, Ctx::System(ctx.studio), go.rep).await {
        Ok(t) => t,
        Err(GoogleAuthError::Unavailable(_) | GoogleAuthError::Db(_)) => {
            return not_answered(state, ctx, job, None, "Google did not answer").await;
        }
        Err(_) => return failed(state, ctx, job, &not_connected).await,
    };
    let mut attachments = Vec::with_capacity(go.files.len());
    for f in &go.files {
        let data = if f.bytes > 0 {
            match state
                .storage
                .get_range(&f.object_key, 0, (f.bytes - 1) as u64)
                .await
            {
                Ok(d) => d.to_vec(),
                Err(_) => {
                    return not_answered(state, ctx, job, None, "a file could not be read").await;
                }
            }
        } else {
            Vec::new()
        };
        attachments.push(OutAttachment {
            file_name: f.file_name.clone(),
            content_type: f.content_type.clone(),
            data,
        });
    }
    let mail = OutMail {
        from_name: go.rep_name.clone(),
        from_addr: go.from.clone(),
        to: vec![go.to.clone()],
        subject: go.subject.clone(),
        body_text: go.body.clone(),
        thread_id: None,
        in_reply_to: None,
        attachments,
    };
    let mut sending = state.sales.google.mail.send(&token, &mail).await;
    // A 401: Gmail sent nothing. The token is refreshed once and the reminder sent with the new
    // one; only Google refusing the refresh (`invalid_grant`) marks the connection (round 5,
    // 3.7).
    if matches!(sending, Err(MailError::Unauthorized)) {
        match refreshed_token(state, Ctx::System(ctx.studio), go.rep).await {
            Ok(t) => {
                token = t;
                sending = state.sales.google.mail.send(&token, &mail).await;
            }
            Err(GoogleAuthError::Unavailable(_) | GoogleAuthError::Db(_)) => {
                return not_answered(state, ctx, job, None, "Google did not answer").await;
            }
            Err(_) => return failed(state, ctx, job, &not_connected).await,
        }
    }
    let sent = match sending {
        Ok(s) => s,
        // Refused even with a token just refreshed: nothing went; the connection is left as it
        // is (Google still refreshes it).
        Err(MailError::Unauthorized) => {
            return failed(state, ctx, job, &not_connected).await;
        }
        Err(MailError::TooLarge) => {
            return failed(state, ctx, job, "Gmail refused it as too large").await;
        }
        // The rep's daily sending limit: trying again within the hour will not help (round 6,
        // 3.5). Nothing went.
        Err(e) if e.limit_reached() => {
            tracing::warn!(reason = %e, "meeting reminder email hit gmail's sending limit");
            return failed(state, ctx, job, &mail_limit_reason(&go.rep_name)).await;
        }
        Err(e) if e.surely_not_done() => {
            tracing::warn!(reason = %e, "meeting reminder email failed");
            return not_answered(state, ctx, job, None, "Gmail did not answer").await;
        }
        // Gmail may have sent it: never sent again.
        Err(e @ MailError::Unavailable(_)) => {
            tracing::warn!(reason = %e, "meeting reminder email got no answer");
            return failed(state, ctx, job, MAY_HAVE_GONE).await;
        }
        Err(e) => {
            tracing::warn!(reason = %e, "meeting reminder email failed");
            return failed(state, ctx, job, "Gmail refused it").await;
        }
    };
    // Gmail's own Message-ID for it, so a bounce quoting it counts (round 5, 3.6).
    let rfc_id = sent_message_id(state, &token, &sent.id).await;
    let now: DateTime<Utc> = ctx.now;
    with_system(&state.db, ctx.studio, async |c| {
        let thread = threads::upsert_thread(
            c,
            ctx.studio,
            job.person,
            go.rep,
            &sent.thread_id,
            &go.subject,
            now,
        )
        .await?;
        let snippet: String = links::plain_text(&go.body).chars().take(200).collect();
        let message = threads::insert_message(
            c,
            ctx.studio,
            thread,
            &threads::NewMessage {
                direction: "out",
                gmail_message_id: &sent.id,
                rfc_message_id: rfc_id.as_deref(),
                from_addr: &go.from,
                to_addrs: std::slice::from_ref(&go.to),
                at: now,
                snippet: &snippet,
                body_text: &go.body,
                has_attachments: !mail.attachments.is_empty(),
            },
        )
        .await?;
        db::sales::sent::mark_reminder(c, thread, &sent.id).await?;
        reminders::set_state(c, job.row.id, "sent", None, now).await?;
        let summary = format!("Meeting reminder sent by email ({})", job.row.label);
        job.note(
            c,
            ctx,
            EntryKind::Email,
            summary,
            json!({ "thread_id": thread, "direction": "out", "reminder": true }),
            message,
        )
        .await
    })
    .await
    .map_err(retry)
}

/// Why a reminder email did not go when Gmail's daily sending limit for the booking rep's
/// account is reached (round 6, 3.5).
pub fn mail_limit_reason(rep_name: &str) -> String {
    let whose = if rep_name.trim().is_empty() {
        "the rep's".to_string()
    } else {
        format!("{}'s", rep_name.trim())
    };
    format!("Gmail's daily sending limit for {whose} account is reached; it resets within 24 hours")
}

/// Why a template is not for the lead: "the email template Meeting reminder is for India leads
/// only" when it is for the other market than the lead's. `None`: it is for them.
fn not_for_market(template: &str, lead: &str, what: &str, name: &str) -> Option<String> {
    use domain::sales::market::{Market, TemplateMarket};
    let lead = Market::parse(lead).unwrap_or(Market::India);
    let t = TemplateMarket::parse(template).unwrap_or_default();
    if t.offers(lead) {
        return None;
    }
    Some(format!(
        "the {what} {name} is for {} leads only",
        lead.other().label()
    ))
}
