//! Applying a confirmed change card (design 5.2, 5.3; Task 3.2).
//!
//! Each ticked line is **replayed through the app's own router**, in-process, as the person:
//! the request a click in the page would send (method, path with ids, JSON body), with the
//! person's own `Cookie` from the Confirm request, `Origin` = the app's origin,
//! `Sec-Fetch-Site: same-origin` and `Idempotency-Key: card:<id>:<n>` (honoured only by the create
//! routes the idempotency layer lists, none of them a tool's today: what stops a card running
//! twice is its state, moved under a row lock), sent with
//! `tower::ServiceExt::oneshot` to `state.assistant.router` (set once by `build_app`). Every
//! layer runs as for the page: the session, the preview guard, the cross-site guard, the project
//! gate, rate limits, idempotency, the handler's own rights and its audit entries. Nothing here
//! makes a session: without a valid one the Confirm itself is refused before any line runs.
//!
//! - **Marked "via the helper":** the replayed request carries the [`ViaAssistant`] extension
//!   (a request extension: no browser can set one), and [`via_assistant_scope`], innermost
//!   around every handler, runs it in `db::tx::run_via_assistant`, so each transaction it opens
//!   sets `app.via_assistant` and every audit entry it writes is marked.
//! - **In order; the first failure stops the rest** ([`AFTER_STOP`]). A line may use what an
//!   earlier one made (`"$1.project_id"`, `"$2.milestone_id"`, `tools::RESULT_KEYS`); when that
//!   line was not applied it is not run ([`needs_line`]). A milestone named by name (one of a
//!   project the card created) is found on the project, as the person sees it, when its line
//!   runs; none by that name is a failure that says so. A line that was not ticked or not
//!   prepared is never sent.
//! - **What became of it:** a 2xx is `Applied` (the schedule change's `needs_consent` is a
//!   question, not an application); the portal's "ask first" answers (`409 access_ends`, the
//!   schedule change's consents and client-date crossing) are `Asked`, in the page's words and
//!   with the page's choices, and the run waits for the answer ([`run`] returns `true`); any
//!   other answer is `Failed` with the route's status and error code (the web words it as the
//!   page does, `errorText`) and a plain fallback sentence ([`sentence`]).
//! - **Recording a client's agreement** is not done by the helper: that choice ends the run
//!   with `OpenRecordForm` (the web links to the page's own record form).
//! - **What is stored is always true:** each line's outcome is written to the card (still
//!   `applying`) as soon as the line has run, in its own short transaction. A run that is cut off
//!   (a failed write, a panic, a restart) leaves exactly what each line did; once no run can still
//!   be going ([`settle`]) the card reads as `interrupted`, its lines without an outcome as
//!   unknown. When a line's outcome cannot be written the run stops there.

use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::Response,
};
use chrono::NaiveDate;
use db::tx::with_user_read_only;
use domain::assistant::card::{CardLine, Choice, LineOutcome, Then};
use domain::assistant::tools::{ADD_MILESTONE, CREATE_PROJECT, MOVE_DATES};
use domain::ids::{ProjectId, UserId};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use super::cards::{NOT_PREPARED, PATH_IDS, PathId, request_of, same_name};
use crate::AppState;

/// Marks a request the helper replays for a card line. An extension, so only the in-process
/// replay can set it.
#[derive(Debug, Clone, Copy)]
pub struct ViaAssistant;

/// Middleware (innermost): a request marked [`ViaAssistant`] runs inside
/// `db::tx::run_via_assistant`, so its audit entries are marked "via the helper".
pub async fn via_assistant_scope(req: Request, next: Next) -> Response {
    if req.extensions().get::<ViaAssistant>().is_some() {
        db::tx::run_via_assistant(next.run(req)).await
    } else {
        next.run(req).await
    }
}

/// A line the person left out.
pub const NOT_TICKED: &str = "You left this line out.";
/// A line after one that failed or ended the run.
pub const AFTER_STOP: &str = "Not applied, because an earlier line didn't go through.";
/// A line of a card the person cancelled.
pub const CANCELLED: &str = "Not applied: the card was cancelled.";
/// A line not run because what the run did could not be stored.
pub const NOT_KEPT: &str = "Not applied: something went wrong before this line ran.";
/// A line of an interrupted run that has no stored outcome.
pub const UNKNOWN: &str = "Unknown — check the page.";

/// How long after a card's 30 minutes an `applying` card may still be running: no run starts
/// after them (Confirm and answers are refused), and a run takes at most a request timeout and
/// a write per line. Past this the card reads as `interrupted`.
pub fn settle(config: &crate::Config) -> chrono::Duration {
    let per_line = i64::try_from(config.request_timeout_secs).unwrap_or(60) + 30;
    let lines = i64::try_from(super::cards::MAX_LINES).unwrap_or(8) + 1;
    chrono::Duration::seconds(per_line * lines) + chrono::Duration::minutes(1)
}

/// A line that needs line `n`'s result, which it does not have.
pub fn needs_line(n: u16) -> String {
    format!("Not applied: it needs line {n}, which wasn't applied.")
}

/// Choice ids.
pub const END_ACCESS: &str = "end_access";
pub const CONFIRM: &str = "confirm";
pub const ASK_CLIENT: &str = "ask_client";
pub const RECORD_FORM: &str = "record_form";

/// The largest answer body read from a replayed route.
const ANSWER_LIMIT: usize = 1024 * 1024;

/// What a card's run has done so far: one entry per line, `None` for a line still to run.
pub type Progress = Vec<Option<LineOutcome>>;

/// The start of a run: the lines that will not run say why.
pub fn start(lines: &[CardLine], ticked: &[u16]) -> Progress {
    lines
        .iter()
        .map(|l| {
            if !ticked.contains(&l.n) {
                Some(not_applied(NOT_TICKED))
            } else if !l.prepared {
                Some(not_applied(NOT_PREPARED))
            } else {
                None
            }
        })
        .collect()
}

fn not_applied(reason: &str) -> LineOutcome {
    LineOutcome::NotApplied {
        reason: reason.to_string(),
    }
}

/// Every line still to run after the run ended early (a failure, the record form, a cancel).
pub fn end(progress: &mut Progress, reason: &str) {
    for o in progress.iter_mut().filter(|o| o.is_none()) {
        *o = Some(not_applied(reason));
    }
}

/// The sentence of a run cut off before its outcomes were all stored: which lines were done, so
/// nobody reads it as "nothing changed" (that sentence only when no line was applied).
pub fn interrupted_sentence(lines: &[CardLine], progress: &Progress) -> String {
    let done: Vec<String> = lines
        .iter()
        .zip(progress)
        .filter(|(_, o)| matches!(o, Some(LineOutcome::Applied { .. })))
        .map(|(l, _)| format!("line {}", l.n))
        .collect();
    match done.as_slice() {
        [] => sentence(500, "internal_error").to_string(),
        [one] => format!(
            "Something went wrong before this card finished. {one} was done; check the page before asking again."
        ),
        [rest @ .., last] => format!(
            "Something went wrong before this card finished. {} and {last} were done; check the page before asking again.",
            rest.join(", ")
        ),
    }
}

/// Who replays a card's lines, and as whom.
pub struct Replay<'a> {
    pub state: &'a AppState,
    /// The person (for the reads that word a question).
    pub user: UserId,
    pub card: Uuid,
    /// The person's own `Cookie` header from the Confirm request.
    pub cookie: Option<HeaderValue>,
}

impl Replay<'_> {
    /// Store what the run has done so far (the card stays `applying`), in its own transaction.
    async fn keep(&self, progress: &Progress) -> Result<(), crate::error::ApiError> {
        let kept = serde_json::to_value(progress)
            .map_err(|_| crate::error::ApiError::Internal("card outcomes"))?;
        db::tx::with_user(&self.state.db, self.user, async |c| {
            db::assistant::set_card_state(c, self.card, "applying", Some(&kept)).await
        })
        .await?;
        Ok(())
    }
}

/// Run the lines still to run, in order, storing each line's outcome as soon as it has run.
/// `patch`: merged into one line's arguments (an answer's choice), by index. `true`: the run
/// waits for an answer (an `Asked` line with choices); the lines after it are still `None`. When
/// an outcome cannot be stored the run stops: the lines after it are [`NOT_KEPT`] (here only).
pub async fn run(
    r: &Replay<'_>,
    lines: &[CardLine],
    progress: &mut Progress,
    patch: Option<(usize, Value)>,
) -> bool {
    for (i, line) in lines.iter().enumerate() {
        if progress[i].is_some() {
            continue;
        }
        let mut args = line.args.clone();
        let answered = patch.as_ref().is_some_and(|(at, _)| *at == i);
        if let Some((_, p)) = patch.as_ref().filter(|_| answered) {
            merge(&mut args, p);
        }
        let outcome = match resolve(r, &line.tool, &args, progress).await {
            Err(Unresolved::Needs(n)) => not_applied(&needs_line(n)),
            Err(Unresolved::NoMilestone(name)) => LineOutcome::Failed {
                status: 422,
                code: "milestone_not_found".to_string(),
                limit: None,
                message: format!("The project has no milestone called {name}."),
            },
            Err(Unresolved::Failed) => failed(500, "internal_error", None),
            // The answer made a body the route would not read: a failure, as the route's own.
            Err(Unresolved::NotPrepared) if answered => failed(400, "invalid_request", None),
            Err(Unresolved::NotPrepared) => not_applied(NOT_PREPARED),
            Ok((args, req)) => send(r, line, &args, req, answered).await,
        };
        let (stop, waiting) = match &outcome {
            LineOutcome::Failed { .. } | LineOutcome::OpenRecordForm { .. } => (true, false),
            LineOutcome::Asked { choices, .. } => (choices.is_empty(), !choices.is_empty()),
            LineOutcome::Applied { .. } | LineOutcome::NotApplied { .. } => (false, false),
        };
        progress[i] = Some(outcome);
        if stop {
            end(progress, AFTER_STOP);
        }
        if let Err(e) = r.keep(progress).await {
            tracing::error!(error = %e, card = %r.card, "could not store a card line's outcome");
            end(progress, NOT_KEPT);
            return false;
        }
        if stop || waiting {
            return waiting;
        }
    }
    false
}

/// `patch`'s keys over `args`'s.
fn merge(args: &mut Value, patch: &Value) {
    if let (Some(args), Some(patch)) = (args.as_object_mut(), patch.as_object()) {
        for (k, v) in patch {
            args.insert(k.clone(), v.clone());
        }
    }
}

enum Unresolved {
    /// A `$N.<key>` whose line gave nothing.
    Needs(u16),
    /// The project has no milestone by the name the line gives.
    NoMilestone(String),
    /// Reading the project's milestones failed.
    Failed,
    /// The route would not take it (cannot happen for a prepared line).
    NotPrepared,
}

/// What an earlier line gave for `key`.
fn earlier(progress: &Progress, line: u16, key: &str) -> Option<String> {
    match progress.get(usize::from(line).checked_sub(1)?)? {
        // Only an id goes into a path.
        Some(LineOutcome::Applied { result: Some(r) }) => r[key]
            .as_str()?
            .parse::<Uuid>()
            .ok()
            .map(|id| id.to_string()),
        _ => None,
    }
}

/// The line's arguments with each `$N.<key>` path id replaced by what line `N` gave.
fn substitute(args: &Value, progress: &Progress) -> Result<Value, Unresolved> {
    let mut out = args.clone();
    for key in PATH_IDS {
        let Some(v) = out.get(key) else { continue };
        if let Some(PathId::Earlier { line, key: given }) = PathId::parse(v) {
            let id = earlier(progress, line, &given).ok_or(Unresolved::Needs(line))?;
            out[key] = Value::String(id);
        }
    }
    Ok(out)
}

/// The line's arguments and request, ready to send: earlier lines' results in its path ids, and
/// a milestone named by name found on its project (read as the person, when the line runs).
async fn resolve(
    r: &Replay<'_>,
    tool: &str,
    args: &Value,
    progress: &Progress,
) -> Result<(Value, super::cards::Request), Unresolved> {
    let mut args = substitute(args, progress)?;
    let by_name = args
        .get("milestone_name")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(name) = by_name.filter(|_| args.get("milestone_id").is_none()) {
        let project: Uuid = args["project_id"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .ok_or(Unresolved::NotPrepared)?;
        let rows = with_user_read_only(&r.state.db, r.user, async |c| {
            db::milestones::list_studio(c, ProjectId(project)).await
        })
        .await
        .map_err(|_| Unresolved::Failed)?;
        let found = rows
            .iter()
            .find(|m| same_name(&m.name, &name))
            .ok_or_else(|| Unresolved::NoMilestone(name.clone()))?;
        if let Some(o) = args.as_object_mut() {
            o.remove("milestone_name");
            o.insert("milestone_id".into(), json!(found.id.as_uuid()));
        }
    }
    let req = request_of(tool, &args).ok_or(Unresolved::NotPrepared)?;
    Ok((args, req))
}

/// Send one line's request through the router and say what became of it. `answered`: sent
/// again with the person's answer, a different request, so under an idempotency key of its own
/// (should a tool's route ever honour the key).
async fn send(
    r: &Replay<'_>,
    line: &CardLine,
    args: &Value,
    req: super::cards::Request,
    answered: bool,
) -> LineOutcome {
    let Some(router) = r.state.assistant.router.get() else {
        return failed(500, "internal_error", None);
    };
    let mut b = Request::builder()
        .method(req.method)
        .uri(&req.path)
        .header(header::ORIGIN, r.state.config.app_origin.as_str())
        .header("sec-fetch-site", "same-origin")
        .header(
            "idempotency-key",
            if answered {
                format!("card:{}:{}:answered", r.card, line.n)
            } else {
                format!("card:{}:{}", r.card, line.n)
            },
        );
    if let Some(cookie) = &r.cookie {
        b = b.header(header::COOKIE, cookie);
    }
    let body = match &req.body {
        Some(v) => {
            b = b.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let Ok(mut request) = b.body(body) else {
        return failed(500, "internal_error", None);
    };
    request.extensions_mut().insert(ViaAssistant);
    let res = match router.clone().oneshot(request).await {
        Ok(res) => res,
        Err(never) => match never {},
    };
    let status = res.status();
    let bytes = to_bytes(res.into_body(), ANSWER_LIMIT)
        .await
        .unwrap_or_default();
    let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);

    if status.is_success() {
        if line.tool == MOVE_DATES && answer["status"] == "needs_consent" {
            return schedule_question(r, args, &answer).await;
        }
        return LineOutcome::Applied {
            result: result_of(&line.tool, &answer),
        };
    }
    if status == StatusCode::CONFLICT && answer["error"] == "access_ends" {
        return access_question(&answer);
    }
    let code = answer["error"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| code_of(status).to_string());
    failed(
        status.as_u16(),
        &code,
        answer["limit"].as_str().map(str::to_string),
    )
}

/// What a line gives the lines after it (`tools::RESULT_KEYS`).
fn result_of(tool: &str, answer: &Value) -> Option<Value> {
    match tool {
        CREATE_PROJECT => answer["id"].as_str().map(|id| json!({ "project_id": id })),
        ADD_MILESTONE => answer["id"]
            .as_str()
            .map(|id| json!({ "milestone_id": id })),
        _ => None,
    }
}

fn failed(status: u16, code: &str, limit: Option<String>) -> LineOutcome {
    LineOutcome::Failed {
        status,
        message: sentence(status, code).to_string(),
        code: code.to_string(),
        limit,
    }
}

/// The error code of an answer without one in its body.
fn code_of(status: StatusCode) -> &'static str {
    match status.as_u16() {
        401 => "signed_out",
        403 => "forbidden",
        404 => "not_found",
        429 => "rate_limited",
        s if s >= 500 => "internal_error",
        _ => "invalid_request",
    }
}

/// The plain sentence for a refusal, as the web's `errorText` falls back to (the web words each
/// code the page knows from `code`).
pub fn sentence(status: u16, code: &str) -> &'static str {
    match status {
        401 => "Your session has ended. Please sign in again.",
        404 => "That doesn't exist, or you no longer have access to it.",
        s if s >= 500 => {
            "Something went wrong on our side and nothing was changed. Please try again in a moment."
        }
        _ if code == "rate_limited" => "Too many requests. Please wait a moment and try again.",
        _ => "That change isn't allowed.",
    }
}

// ---------------------------------------------------------------------------------------------
// "Ask first", in the page's words
// ---------------------------------------------------------------------------------------------

/// "3 Dec", as the schedule's `formatDay`.
fn day(v: &Value) -> String {
    v.as_str()
        .and_then(|s| s.parse::<NaiveDate>().ok())
        .map_or_else(String::new, |d| d.format("%-d %b").to_string())
}

/// `409 access_ends` (the project page's `askAccessEnds`).
fn access_question(answer: &Value) -> LineOutcome {
    let names: Vec<&str> = answer["people"]
        .as_array()
        .map(|p| p.iter().filter_map(|x| x["name"].as_str()).collect())
        .unwrap_or_default();
    let who = if names.is_empty() {
        "someone".to_string()
    } else {
        names.join(", ")
    };
    LineOutcome::Asked {
        question: format!(
            "This was the last work {who} had on this project, so their access to it ends when you save."
        ),
        choices: vec![Choice {
            id: END_ACCESS.into(),
            label: "Confirm and end access".into(),
            needs_reason: false,
            then: Then::Send {
                patch: json!({ "accept_access_ends": true }),
            },
        }],
    }
}

/// Why nothing can be asked or recorded now (the schedule's `blockedSentence`).
fn blocked_sentence(blocked: &str) -> &'static str {
    if blocked == "plan_sent" {
        "The plan is waiting for the client's confirmation. Nothing can move past a client date until they confirm it, or you record their confirmation on the project page."
    } else {
        "A change to this date is already waiting for the client. Record their answer on the project page, or wait for it."
    }
}

/// The schedule change's `needs_consent`: a client date in the way (the schedule's
/// `CrossingDialog`), or the consents it asks for (`ConsentDialog`).
async fn schedule_question(r: &Replay<'_>, args: &Value, answer: &Value) -> LineOutcome {
    let needs: Vec<String> = answer["needs"]
        .as_array()
        .map(|n| {
            n.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let crossing = &answer["crossing"];
    if crossing.is_object() {
        return crossing_question(args, crossing, &needs);
    }
    match consent_question(r, args, answer, &needs).await {
        Some(question) => question,
        None => failed(500, "internal_error", None),
    }
}

fn crossing_question(args: &Value, c: &Value, needs: &[String]) -> LineOutcome {
    let name = c["milestone_name"].as_str().unwrap_or_default();
    let mut question = format!(
        "{name}'s client date is {}. This would move {name}'s end to {}.",
        day(&c["agreed"]),
        day(&c["wanted"])
    );
    let mut choices = Vec::new();
    if let Some(blocked) = c["blocked"].as_str() {
        question.push(' ');
        question.push_str(blocked_sentence(blocked));
    } else {
        if needs.iter().any(|n| n == "extends_milestone") {
            question.push_str(&format!(
                " This also stretches {name} to end on {}.",
                day(&c["wanted"])
            ));
        }
        if c["can_request"] == true {
            choices.push(Choice {
                id: ASK_CLIENT.into(),
                label: "Ask the client".into(),
                needs_reason: true,
                then: Then::Send {
                    patch: json!({ "accept": needs, "crossing": { "mode": "ask" } }),
                },
            });
        }
        let project = args["project_id"].as_str().and_then(|s| s.parse().ok());
        let milestone = c["milestone"].as_str().and_then(|s| s.parse().ok());
        if c["can_record"] == true
            && let (Some(project_id), Some(milestone_id)) = (project, milestone)
        {
            choices.push(Choice {
                id: RECORD_FORM.into(),
                label: "Open the record form".into(),
                needs_reason: false,
                then: Then::OpenRecordForm {
                    project_id,
                    milestone_id,
                },
            });
        }
    }
    LineOutcome::Asked { question, choices }
}

/// The consents a schedule change asks for, in the schedule's `consentSentence` words. Reads
/// the item's names as the person. `None`: the item is gone.
async fn consent_question(
    r: &Replay<'_>,
    args: &Value,
    answer: &Value,
    needs: &[String],
) -> Option<LineOutcome> {
    let id: Uuid = args["item"]["id"].as_str()?.parse().ok()?;
    let task = args["item"]["kind"] == "task";
    // (milestone name, the bar's name, the milestone's span)
    let names: Option<(String, String, NaiveDate, NaiveDate)> =
        with_user_read_only(&r.state.db, r.user, async |c| {
            let sql = if task {
                "select m.name, t.name, m.planned_start, m.planned_end from app.tasks t \
                 join app.milestones m on m.id = t.milestone_id where t.id = $1"
            } else {
                "select name, name, planned_start, planned_end from app.milestones where id = $1"
            };
            sqlx::query_as(sql).bind(id).fetch_optional(c).await
        })
        .await
        .ok()?;
    let (milestone, bar, was_start, was_end) = names?;
    let day_of = |k: &str| args["dates"][k].as_str()?.parse::<NaiveDate>().ok();
    // The span the milestone grows to around the task's new dates (the schedule's `grownSpan`).
    let grows = day_of("start")
        .zip(day_of("end"))
        .map(|(s, e)| (s.min(was_start), e.max(was_end)));
    let mut sentences = Vec::new();
    let removal = needs.iter().any(|n| n == "removes_access");
    if removal {
        let person = answer["removes_access"]["name"]
            .as_str()
            .unwrap_or("This person");
        sentences.push(format!(
            "{person} has no other work on this project, so this ends their access to it. They get it back when they are given work here again."
        ));
    }
    for need in needs {
        match need.as_str() {
            "withdraws_sent_plan" => sentences.push(format!(
                "This project's plan is waiting for the client's confirmation. Changing {milestone} takes the plan back to draft: you will send it to them again."
            )),
            "extends_milestone" => sentences.push(match grows {
                Some((_, end)) if end != was_end => format!(
                    "This also stretches {milestone} to end on {}, to cover {bar}.",
                    end.format("%-d %b")
                ),
                Some((start, _)) if start != was_start => format!(
                    "This also stretches {milestone} to start on {}, to cover {bar}.",
                    start.format("%-d %b")
                ),
                _ => format!("This also stretches {milestone} to cover {bar}."),
            }),
            _ => {}
        }
    }
    Some(LineOutcome::Asked {
        question: sentences.join(" "),
        choices: vec![Choice {
            id: CONFIRM.into(),
            label: if removal {
                "Confirm and end access".into()
            } else {
                "Confirm".into()
            },
            needs_reason: false,
            then: Then::Send {
                patch: json!({ "accept": needs }),
            },
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: u16, tool: &str, args: Value, prepared: bool) -> CardLine {
        CardLine {
            n,
            tool: tool.into(),
            args,
            text: String::new(),
            warning: None,
            prepared,
        }
    }

    #[test]
    fn lines_that_will_not_run_say_why() {
        let p = Uuid::now_v7();
        let lines = [
            line(1, "send_plan", json!({ "project_id": p }), true),
            line(2, "send_plan", json!({ "project_id": p }), false),
            line(3, "send_plan", json!({ "project_id": p }), true),
        ];
        let progress = start(&lines, &[1, 2]);
        assert_eq!(progress[0], None);
        assert_eq!(progress[1], Some(not_applied(NOT_PREPARED)));
        assert_eq!(progress[2], Some(not_applied(NOT_TICKED)));
    }

    #[test]
    fn references_resolve_from_earlier_results() {
        let made = Uuid::now_v7();
        let progress: Progress = vec![
            Some(LineOutcome::Applied {
                result: Some(json!({ "project_id": made.to_string() })),
            }),
            None,
        ];
        let args = substitute(&json!({ "project_id": "$1.project_id" }), &progress)
            .ok()
            .unwrap();
        let req = request_of("send_plan", &args).unwrap();
        assert_eq!(req.path, format!("/api/projects/{made}/plan/send"));
        let failed: Progress = vec![Some(not_applied(AFTER_STOP)), None];
        assert!(matches!(
            substitute(&json!({ "project_id": "$1.project_id" }), &failed),
            Err(Unresolved::Needs(1))
        ));
        // A milestone an earlier line added.
        let added = Uuid::now_v7();
        let progress: Progress = vec![
            Some(LineOutcome::Applied {
                result: Some(json!({ "project_id": made.to_string() })),
            }),
            Some(LineOutcome::Applied {
                result: Some(json!({ "milestone_id": added.to_string() })),
            }),
        ];
        let args = substitute(
            &json!({ "project_id": "$1.project_id", "milestone_id": "$2.milestone_id",
                     "user_ids": [] }),
            &progress,
        )
        .ok()
        .unwrap();
        assert_eq!(
            request_of("assign_people", &args).unwrap().path,
            format!("/api/projects/{made}/milestones/{added}/assignees")
        );
    }

    #[test]
    fn refusals_fall_back_to_the_pages_sentences() {
        assert_eq!(
            sentence(404, "not_found"),
            "That doesn't exist, or you no longer have access to it."
        );
        assert_eq!(
            sentence(429, "rate_limited"),
            "Too many requests. Please wait a moment and try again."
        );
        assert_eq!(sentence(422, "bad_dates"), "That change isn't allowed.");
        assert!(sentence(503, "storage_unavailable").starts_with("Something went wrong"));
    }
}
