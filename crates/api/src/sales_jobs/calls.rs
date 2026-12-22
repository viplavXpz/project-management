//! Calling's background work (lane C): a call's result from the provider's own record, the
//! recording copy, the recording purge, and incoming calls' ring order.
//!
//! The runner's own back-off (30 s, 2 min, 8 min) covers a provider that cannot be reached. The
//! waits the design asks for are scheduled here as follow-up jobs with their own keys, so the
//! chains started by the start, the hang-up and the callbacks meet in one:
//! - `calling.sync_result { call_id, n }`: a final record finishes the call; a call still going
//!   is looked at again every 2 minutes (up to 4 hours); no record yet is looked at again after
//!   10 s, 30 s, 2 min and 10 min, and then the call ends as failed.
//! - `calling.copy_recording { call_id, url, n }`: tried again after 1, 5, 15 and 60 minutes,
//!   then the recording is marked as never come.

use chrono::{DateTime, Utc};
use db::sales::calling as calling_db;
use db::sales::calls::{self as calls_db, CallResult, CallRow};
use db::sales::jobs::{self, JobCtx};
use db::sales::with_system;
use domain::ids::StudioId;
use domain::ids::UserId;
use domain::sales::calling::RepCalling;
use domain::sales::calling::inbound::RingStep;
use domain::sales::calling::result::{self as call_result, ProviderCall};
use domain::sales::ids::SalesCallId;
use providers::calls::{CallDetails, CallError};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;
use crate::error::ApiError;

pub const SYNC: &str = "calling.sync_result";
pub const COPY: &str = "calling.copy_recording";
pub const PURGE: &str = "calling.purge_recordings";

/// The waits after a check found no record yet; then the call is failed.
const SYNC_RETRIES: [i64; 4] = [10, 30, 120, 600];
/// How often a call that is still going is looked at, and for how long.
const LIVE_EVERY_SECS: i64 = 120;
const LIVE_HOURS: i64 = 4;
/// The waits (minutes) before the recording is tried again; then it never came.
const COPY_RETRIES: [i64; 4] = [1, 5, 15, 60];

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (SYNC, sync_result as Handler),
        (COPY, copy_recording as Handler),
        (PURGE, purge_recordings as Handler),
    ]
}

pub fn periodic() -> Vec<Periodic> {
    vec![Periodic {
        kind: PURGE,
        every: chrono::Duration::days(1),
    }]
}

fn retry(e: impl std::fmt::Display) -> JobError {
    JobError::Retry(e.to_string())
}

/// Read the call's result `at` (`why`: start, ended, hook, …). One job per call, reason and
/// time: a repeat is not added twice.
pub async fn enqueue_sync(
    c: &mut PgConnection,
    studio: StudioId,
    call: SalesCallId,
    n: u32,
    why: &str,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    enqueue_sync_keyed(
        c,
        studio,
        call,
        n,
        why,
        &format!("{why}:{}", at.timestamp()),
        at,
    )
    .await
}

/// [`enqueue_sync`] with the key's own last part.
pub async fn enqueue_sync_keyed(
    c: &mut PgConnection,
    studio: StudioId,
    call: SalesCallId,
    n: u32,
    why: &str,
    key: &str,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    jobs::enqueue(
        c,
        studio,
        SYNC,
        &json!({ "call_id": call.as_uuid(), "n": n, "why": why }),
        &format!("sync:{}:{key}", call.as_uuid()),
        at,
    )
    .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct SyncPayload {
    call_id: Uuid,
    #[serde(default)]
    n: u32,
}

fn sync_result(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(sync(state, ctx))
}

/// The provider-neutral view of a record.
pub fn provider_call(d: &CallDetails) -> ProviderCall {
    ProviderCall {
        status: d.status.clone(),
        duration_s: d.duration_s,
        talk_s: d.talk_s,
        leg1_status: d.leg1_status.clone(),
        leg2_status: d.leg2_status.clone(),
        start: d.start.clone(),
        end: d.end.clone(),
        recording_url: d.recording_url.clone(),
        from: d.from.clone(),
        to: d.to.clone(),
        direction: d.direction.clone(),
    }
}

async fn sync(state: AppState, ctx: JobCtx) -> Result<(), JobError> {
    let p: SyncPayload =
        serde_json::from_value(ctx.payload.clone()).map_err(|e| JobError::Dead(e.to_string()))?;
    let Some(provider) = state.sales.calls.provider.clone() else {
        return Err(JobError::Dead("calling is not configured".into()));
    };
    let studio = ctx.studio;
    let id = SalesCallId(p.call_id);
    let call = with_system(&state.db, studio, async |c| calls_db::get(c, id).await)
        .await
        .map_err(retry)?;
    let Some(call) = call else {
        return Ok(());
    };
    if call.result.is_some() {
        return Ok(());
    }
    let details = match call.provider_call_id.as_deref() {
        None => CallDetails::default(),
        Some(sid) => match provider.call_details(sid).await {
            Ok(d) => d,
            Err(CallError::Transient(e)) => return Err(JobError::Retry(e)),
            Err(CallError::NotConfigured) => {
                return Err(JobError::Dead("calling is not configured".into()));
            }
            // The provider will not say (yet): as if it had no record.
            Err(CallError::Refused(_) | CallError::StaleUser) => CallDetails::default(),
        },
    };
    let pc = provider_call(&details);
    let now = ctx.now;
    if let Some(outcome) = call_result::result_from(&pc) {
        if call.direction == "in" {
            return incoming_finished(&state, studio, &call, &details, Some(outcome), now).await;
        }
        let answered = outcome.connected();
        let url = details.recording_url.clone();
        with_system(&state.db, studio, async |c| {
            calls_db::finish(
                c,
                id,
                &CallResult {
                    result: outcome.as_str().into(),
                    answered_at: call_result::answered_at(&pc),
                    ended_at: Some(call_result::ended_at(&pc).unwrap_or(now)),
                    duration_s: details.duration_s,
                    talk_s: details.talk_s,
                    provider_raw: Some(json!({ "record": details.raw })),
                },
            )
            .await?;
            if answered {
                recording_on_its_way(c, studio, id, url.as_deref(), now).await?;
            }
            Ok::<_, sqlx::Error>(())
        })
        .await
        .map_err(retry)?;
        return Ok(());
    }
    let live =
        call_result::is_live(&pc) && now - call.started_at < chrono::Duration::hours(LIVE_HOURS);
    with_system(&state.db, studio, async |c| {
        if live {
            let next = now + chrono::Duration::seconds(LIVE_EVERY_SECS);
            let bucket = next.timestamp().div_euclid(LIVE_EVERY_SECS);
            return enqueue_sync_keyed(c, studio, id, p.n, "live", &format!("live:{bucket}"), next)
                .await;
        }
        match SYNC_RETRIES.get(p.n as usize) {
            Some(wait) => {
                enqueue_sync_keyed(
                    c,
                    studio,
                    id,
                    p.n + 1,
                    "retry",
                    &format!("retry:{}", p.n + 1),
                    now + chrono::Duration::seconds(*wait),
                )
                .await
            }
            None => Ok(()),
        }
    })
    .await
    .map_err(retry)?;
    if !live && SYNC_RETRIES.get(p.n as usize).is_none() {
        // Out of patience: the provider never gave a final record.
        if call.direction == "in" {
            return incoming_finished(&state, studio, &call, &details, None, now).await;
        }
        with_system(&state.db, studio, async |c| {
            calls_db::finish(
                c,
                id,
                &CallResult {
                    result: "failed".into(),
                    answered_at: None,
                    ended_at: Some(now),
                    duration_s: details.duration_s,
                    talk_s: None,
                    provider_raw: Some(json!({ "record": details.raw, "gave_up": true })),
                },
            )
            .await
        })
        .await
        .map_err(retry)?;
    }
    Ok(())
}

/// An answered call's recording: mark it on its way and start the copy.
async fn recording_on_its_way(
    c: &mut PgConnection,
    studio: StudioId,
    id: SalesCallId,
    url: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    calling_db::set_recording(c, id, studio, "waiting", now).await?;
    jobs::enqueue(
        c,
        studio,
        COPY,
        &json!({ "call_id": id.as_uuid(), "url": url, "n": 0 }),
        &format!("rec:{}:0", id.as_uuid()),
        now,
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Recordings (Task C3)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CopyPayload {
    call_id: Uuid,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    n: u32,
}

/// Why a copy did not land.
enum CopyFail {
    Db(sqlx::Error),
    Store(String),
}

impl From<sqlx::Error> for CopyFail {
    fn from(e: sqlx::Error) -> Self {
        CopyFail::Db(e)
    }
}

fn copy_recording(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(copy(state, ctx))
}

async fn copy(state: AppState, ctx: JobCtx) -> Result<(), JobError> {
    let p: CopyPayload =
        serde_json::from_value(ctx.payload.clone()).map_err(|e| JobError::Dead(e.to_string()))?;
    let Some(provider) = state.sales.calls.provider.clone() else {
        return Err(JobError::Dead("calling is not configured".into()));
    };
    let studio = ctx.studio;
    let id = SalesCallId(p.call_id);
    let now = ctx.now;
    let (call, have) = with_system(&state.db, studio, async |c| {
        let call = calls_db::get(c, id).await?;
        let have = calling_db::recordings::of_call(c, id).await?.is_some();
        Ok::<_, sqlx::Error>((call, have))
    })
    .await
    .map_err(retry)?;
    let Some(call) = call else {
        return Ok(());
    };
    if have {
        with_system(&state.db, studio, async |c| {
            calling_db::set_recording(c, id, studio, "ready", now).await
        })
        .await
        .map_err(retry)?;
        return Ok(());
    }
    // Exotel's addresses are private and may expire: a later try reads the record again.
    let url = match p.url.clone() {
        Some(u) => Some(u),
        None => match call.provider_call_id.as_deref() {
            None => None,
            Some(sid) => match provider.call_details(sid).await {
                Ok(d) => d.recording_url,
                Err(CallError::Transient(e)) => return Err(JobError::Retry(e)),
                Err(CallError::NotConfigured) => {
                    return Err(JobError::Dead("calling is not configured".into()));
                }
                Err(CallError::Refused(_) | CallError::StaleUser) => None,
            },
        },
    };
    let fetched = match url.as_deref() {
        None => Err(CallError::Transient("no recording yet".into())),
        Some(u) => provider.fetch_recording(u).await,
    };
    let give_up = |state: &AppState| {
        let db = state.db.clone();
        async move {
            with_system(&db, studio, async |c| {
                calling_db::set_recording(c, id, studio, "failed", now).await
            })
            .await
            .map_err(retry)
        }
    };
    match fetched {
        Ok(rec) => match store(&state, studio, &call, rec, now).await {
            Ok(()) => Ok(()),
            Err(CopyFail::Db(e)) => Err(retry(e)),
            Err(CopyFail::Store(e)) => Err(JobError::Retry(e)),
        },
        Err(CallError::NotConfigured) => Err(JobError::Dead("calling is not configured".into())),
        // Not audio, or too large: trying again will not help.
        Err(CallError::Refused(_) | CallError::StaleUser) => give_up(&state).await,
        Err(CallError::Transient(_)) => match COPY_RETRIES.get(p.n as usize) {
            Some(wait) => {
                with_system(&state.db, studio, async |c| {
                    jobs::enqueue(
                        c,
                        studio,
                        COPY,
                        &json!({ "call_id": id.as_uuid(), "url": null, "n": p.n + 1 }),
                        &format!("rec:{}:{}", id.as_uuid(), p.n + 1),
                        now + chrono::Duration::minutes(*wait),
                    )
                    .await
                })
                .await
                .map_err(retry)?;
                Ok(())
            }
            None => give_up(&state).await,
        },
    }
}

/// `2026-12-01 1430.mp3` (India time; the start of the call).
fn recording_name(call: &CallRow, content_type: &str) -> String {
    let at = call.started_at.with_timezone(&domain::clock::studio_tz());
    let ext = if content_type.contains("wav") {
        "wav"
    } else {
        "mp3"
    };
    format!("{} call.{ext}", at.format("%Y-%m-%d %H%M"))
}

/// Write the bytes to storage under the attachment's key, in the attachment row's transaction.
async fn store(
    state: &AppState,
    studio: StudioId,
    call: &CallRow,
    rec: providers::calls::RecordingBytes,
    now: DateTime<Utc>,
) -> Result<(), CopyFail> {
    let path = std::env::temp_dir().join(format!("xp-recording-{}", Uuid::now_v7()));
    let bytes = rec.bytes;
    let len = bytes.len() as i64;
    let write_to = path.clone();
    tokio::task::spawn_blocking(move || std::fs::write(&write_to, &bytes))
        .await
        .map_err(|e| CopyFail::Store(e.to_string()))?
        .map_err(|e| CopyFail::Store(e.to_string()))?;
    let name = recording_name(call, &rec.content_type);
    let result = with_system(&state.db, studio, async |c| {
        let att = calling_db::recordings::add(c, studio, call, &name, &rec.content_type, len, now)
            .await?;
        state
            .storage
            .put_file(&att.object_key, &path, &rec.content_type)
            .await
            .map_err(|e| CopyFail::Store(e.to_string()))?;
        calling_db::set_recording(c, SalesCallId(call.id), studio, "ready", now).await?;
        Ok::<_, CopyFail>(())
    })
    .await;
    let _ = std::fs::remove_file(&path);
    result
}

fn purge_recordings(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(purge(state, ctx))
}

/// Delete recordings older than the retention setting: the object, then its row. The call stays.
async fn purge(state: AppState, ctx: JobCtx) -> Result<(), JobError> {
    use domain::sales::calling::settings::RetentionMonthsKey;
    const BATCH: i64 = 200;
    let studio = ctx.studio;
    let now = ctx.now;
    let months = with_system(&state.db, studio, async |c| {
        db::sales::settings::get::<RetentionMonthsKey>(c, studio).await
    })
    .await
    .map_err(retry)?
    .0
    .max(1);
    let Some(cutoff) = now.checked_sub_months(chrono::Months::new(months)) else {
        return Ok(());
    };
    loop {
        let old = with_system(&state.db, studio, async |c| {
            calling_db::recordings::older_than(c, studio, cutoff, BATCH).await
        })
        .await
        .map_err(retry)?;
        for att in &old {
            state.storage.delete(&att.object_key).await.map_err(retry)?;
            with_system(&state.db, studio, async |c| {
                calling_db::recordings::remove(c, studio, att.id, now).await
            })
            .await
            .map_err(retry)?;
        }
        if (old.len() as i64) < BATCH {
            return Ok(());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Incoming calls (Task C4)
// ---------------------------------------------------------------------------------------------

/// One request of the provider's dynamic address for an incoming call.
#[derive(Debug, Clone)]
pub struct RouteRequest {
    pub call_sid: String,
    pub from: String,
    pub dial_status: String,
    pub marker: String,
}

/// Exotel's answer for "ring nobody".
fn nobody() -> Value {
    json!({ "destination": { "numbers": [] } })
}

/// The caller's number in E.164 (India when it has no country code).
fn caller_number(raw: &str) -> String {
    let raw = raw.trim();
    let intl = raw.strip_prefix("00").map(|r| format!("+{r}"));
    let candidate = intl.as_deref().unwrap_or(raw);
    match domain::sales::phone::parse_phone(candidate, Some("IN")) {
        Ok(p) => p.e164,
        Err(_) => {
            let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
            format!("+{digits}")
        }
    }
}

/// Where a step rings, in the form the provider's flow takes.
fn destination(
    step: &RingStep,
    reps: &[RepCalling],
    format: crate::sales_deps::calls::DestFormat,
) -> Option<String> {
    use crate::sales_deps::calls::DestFormat;
    match step {
        RingStep::Mobile { number, .. } => Some(number.clone()),
        RingStep::Browser { user, .. } => {
            let rep = reps.iter().find(|r| r.user == *user)?;
            match format {
                DestFormat::MobileOnly => None,
                DestFormat::AppUser => rep.provider_user.clone(),
                DestFormat::Sip | DestFormat::SipUser => {
                    let sip = rep.sip_id.as_deref()?.trim();
                    let user = sip.strip_prefix("sip:").unwrap_or(sip);
                    if user.is_empty() {
                        return None;
                    }
                    Some(if format == DestFormat::Sip {
                        format!("sip:{user}")
                    } else {
                        user.to_string()
                    })
                }
            }
        }
    }
}

/// Answer one request of the incoming call's dynamic address: who rings now, for how long.
/// The first request fixes the ring order (design §8.3); a repeated request gets the same
/// answer; the last one leaves a missed call, which the call's record then confirms.
pub async fn route_incoming(
    state: &AppState,
    studio: StudioId,
    req: RouteRequest,
) -> Result<Value, ApiError> {
    use db::sales::calling::softphones;
    use db::sales::{access, live, people, settings};
    use domain::sales::calling::inbound::{RouteDecision, ring_plan, route_decision};
    use domain::sales::calling::settings::RingSettingsKey;
    use domain::sales::live::SalesTopic;

    let Some(provider) = state.sales.calls.provider.clone() else {
        return Ok(nobody());
    };
    if req.call_sid.trim().is_empty() {
        return Ok(nobody());
    }
    let format = state.sales.calls.dest_format;
    let now = state.clock.now();
    let from = caller_number(&req.from);
    let answer = with_system(&state.db, studio, async |c| {
        let owner = people::owner_of_phone(c, studio, &from).await?;
        let (call, created) = calling_db::inbound::incoming_call(
            c,
            studio,
            provider.name(),
            req.call_sid.trim(),
            &from,
            owner.as_ref().map(|o| o.person),
            now,
        )
        .await?;
        let id = SalesCallId(call.id);
        if created {
            // The safety check, as for a call going out.
            enqueue_sync(
                c,
                studio,
                id,
                0,
                "start",
                now + chrono::Duration::seconds(60),
            )
            .await?;
        }
        if call.result.is_some() {
            return Ok::<_, sqlx::Error>(nobody());
        }
        let st = calling_db::state_for_update(c, id, studio, now).await?;
        // Everyone who could ring, with their state now.
        let mut reps: Vec<RepCalling> = Vec::new();
        let rows = softphones::list(c, studio).await?;
        for r in access::sales_reps(c, studio).await? {
            let Some(row) = rows.iter().find(|s| s.user_id == r.user_id.as_uuid()) else {
                continue;
            };
            let mut rc = row.calling(now);
            let (busy, _) = calling_db::rep_open_calls(c, r.user_id, now).await?;
            rc.call_in_progress = busy;
            reps.push(rc);
        }
        let steps: Vec<RingStep> = match st.ring_steps.clone() {
            Some(v) => serde_json::from_value(v).unwrap_or_default(),
            None => {
                let settings = settings::get::<RingSettingsKey>(c, studio).await?;
                let owner_rep = owner.as_ref().and_then(|o| o.owner).map(|u| {
                    reps.iter()
                        .find(|r| r.user == u.as_uuid())
                        .cloned()
                        .unwrap_or(RepCalling {
                            user: u.as_uuid(),
                            ..Default::default()
                        })
                });
                ring_plan(owner_rep, &reps, &settings)
                    .into_iter()
                    .filter(|s| destination(s, &reps, format).is_some())
                    .collect()
            }
        };
        let steps_json = serde_json::to_value(&steps).unwrap_or(Value::Null);
        let decision = route_decision(
            st.ring_attempt.max(0) as usize,
            st.ring_marker.as_deref(),
            steps.len(),
            &req.dial_status,
            &req.marker,
        );
        match decision {
            RouteDecision::Stop | RouteDecision::Missed => {
                calling_db::inbound::set_ring(
                    c,
                    id,
                    &steps_json,
                    st.ring_attempt.max(steps.len() as i32),
                    &req.marker,
                    st.rung_user_id.map(UserId),
                    st.rung_step.as_ref(),
                    now,
                )
                .await?;
                // The call is over or nobody is left: read its record now.
                enqueue_sync(c, studio, id, 0, "route", now).await?;
                Ok(nobody())
            }
            RouteDecision::Ring { index, write } => {
                let step = &steps[index];
                let Some(dest) = destination(step, &reps, format) else {
                    return Ok(nobody());
                };
                if write {
                    let step_json = serde_json::to_value(step).unwrap_or(Value::Null);
                    calling_db::inbound::set_ring(
                        c,
                        id,
                        &steps_json,
                        index as i32 + 1,
                        &req.marker,
                        Some(UserId(step.user())),
                        Some(&step_json),
                        now,
                    )
                    .await?;
                    if let RingStep::Browser { user, .. } = step {
                        live::hint_user(c, studio, UserId(*user), SalesTopic::Calls, Some(call.id))
                            .await?;
                    }
                }
                Ok(json!({
                    "destination": { "numbers": [dest] },
                    "fetch_after_attempt": true,
                    "max_ringing_duration": step.seconds(),
                    "record": true,
                }))
            }
        }
    })
    .await?;
    Ok(answer)
}

/// An incoming call is over (or its record never came): who took it, or a missed call. A
/// missed call that rang longer than a few seconds reaches the Inbox; an unknown number
/// becomes an unassigned lead first.
async fn incoming_finished(
    state: &AppState,
    studio: StudioId,
    call: &CallRow,
    details: &CallDetails,
    outcome: Option<call_result::CallOutcome>,
    now: DateTime<Utc>,
) -> Result<(), JobError> {
    use db::sales::inbox;
    use domain::sales::calling::inbound::IGNORE_UNDER_SECS;
    use domain::sales::inbox::Channel;

    let pc = provider_call(details);
    let id = SalesCallId(call.id);
    let ended = call_result::ended_at(&pc).unwrap_or(now);
    let rang = details
        .duration_s
        .unwrap_or_else(|| (ended - call.started_at).num_seconds().max(0) as i32);
    let answered = outcome.is_some_and(|o| o.connected());
    with_system(&state.db, studio, async |c| {
        let st = calling_db::state(c, id).await?;
        if answered {
            let step: Option<RingStep> = st
                .as_ref()
                .and_then(|s| s.rung_step.clone())
                .and_then(|v| serde_json::from_value(v).ok());
            if let Some(step) = step {
                let source = match step {
                    RingStep::Mobile { .. } => "phone",
                    RingStep::Browser { .. } => "browser",
                };
                calling_db::inbound::taken_by(c, id, UserId(step.user()), source).await?;
            }
            calls_db::finish(
                c,
                id,
                &CallResult {
                    result: "answered".into(),
                    answered_at: call_result::answered_at(&pc),
                    ended_at: Some(ended),
                    duration_s: details.duration_s,
                    talk_s: details.talk_s,
                    provider_raw: Some(json!({ "record": details.raw })),
                },
            )
            .await?;
            return recording_on_its_way(c, studio, id, details.recording_url.as_deref(), now)
                .await;
        }
        calls_db::finish(
            c,
            id,
            &CallResult {
                result: "missed".into(),
                answered_at: None,
                ended_at: Some(ended),
                duration_s: Some(rang),
                talk_s: Some(0),
                provider_raw: Some(json!({ "record": details.raw })),
            },
        )
        .await?;
        if rang <= IGNORE_UNDER_SECS {
            return Ok(());
        }
        let person = match call.person_id {
            Some(p) => domain::sales::ids::SalesPersonId(p),
            None => {
                let parsed = domain::sales::phone::parse_phone(&call.number_e164, None).ok();
                let country = parsed
                    .as_ref()
                    .and_then(|p| p.country_str().map(str::to_string));
                let zone = country
                    .as_deref()
                    .and_then(domain::sales::phone::zone_for_country);
                let p = calling_db::inbound::unknown_caller(
                    c,
                    studio,
                    &call.number_e164,
                    country.as_deref(),
                    zone,
                    now,
                )
                .await?;
                calling_db::inbound::link_person(c, id, p).await?;
                p
            }
        };
        inbox::raise(c, person, Channel::Call, call.started_at, "Missed call").await?;
        calling_db::inbound::missed_entry(c, studio, person, call).await?;
        Ok::<_, sqlx::Error>(())
    })
    .await
    .map_err(retry)
}
