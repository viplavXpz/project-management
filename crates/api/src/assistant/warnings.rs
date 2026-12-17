//! A card line's warning (design 5.2): what the route will really do that the person should know
//! before confirming, worked out from the line's arguments and the state it will find. Nothing
//! here reads the model's words.
//!
//! - Sending an invitation now (`invite_client`; a new project's first client person with
//!   `send_now`): "Emails <name>" ("Messages <name>" for a phone number). Without `send_now` the
//!   invitation goes with the plan: no warning.
//! - Sending the plan: "The client is notified", and "Re-sends the invitation to <n> people who
//!   haven't signed in" when the route will (the person holds `client.invite` and someone invited
//!   has not signed in).
//! - A date change that withdraws a sent plan (`domain::planning::milestone_edit_effect`, and the
//!   schedule's own planning for a move): "Takes the plan back from the client".
//! - Removing a milestone: [`REMOVES`] (its tasks go with it).
//! - A new project without a delivery date: [`NO_DELIVERY`].

use chrono::NaiveDate;
use domain::assistant::card::CardLine;
use domain::assistant::tools::{
    CREATE_PROJECT, INVITE_CLIENT, MOVE_DATES, REMOVE_MILESTONE, SEND_PLAN, SET_MILESTONE_DATES,
};
use domain::ids::MilestoneId;
use domain::planning::{EditEffect, MilestoneFacts, PlanStatus, WorkStatus, milestone_edit_effect};
use domain::schedule::{Span, plan_milestone_dates, plan_task_dates};
use serde_json::Value;

pub const NOTIFIES_CLIENT: &str = "The client is notified";
pub const TAKES_PLAN_BACK: &str = "Takes the plan back from the client";
pub const REMOVES: &str = "Removes it and its tasks for good";
pub const NO_DELIVERY: &str = "No delivery date yet: its milestones get dates to set later";

/// The milestone a date line changes, as it stands.
#[derive(Debug, Clone)]
pub struct Milestone {
    pub id: MilestoneId,
    pub facts: MilestoneFacts,
    /// Its tasks' spans (a milestone's move carries them).
    pub tasks: Vec<Span>,
}

/// What a line will find when it runs: the state now, with the card's earlier lines applied.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    /// The project's plan state.
    pub plan: Option<PlanStatus>,
    /// The milestone a date line changes (for a task's move: the task's milestone).
    pub milestone: Option<Milestone>,
    /// A task's move: the task's status.
    pub task_status: Option<WorkStatus>,
    /// People invited to the project who have not signed in.
    pub unaccepted: usize,
    /// The person holds `client.invite` on the project (sending the plan re-sends invitations
    /// only then).
    pub may_invite: bool,
}

/// The warning of `line` in `ctx`, if any.
pub fn for_line(line: &CardLine, ctx: &Ctx) -> Option<String> {
    let args = &line.args;
    match line.tool.as_str() {
        INVITE_CLIENT => {
            let name = trimmed(&args["display_name"])?;
            Some(match trimmed(&args["email"]) {
                Some(_) => format!("Emails {name}"),
                None => format!("Messages {name}"),
            })
        }
        CREATE_PROJECT => {
            let person = &args["client_person"];
            let sends = (person["send_now"] == Value::Bool(true))
                .then(|| {
                    let name = trimmed(&person["name"])?;
                    Some(if trimmed(&person["contact"])?.contains('@') {
                        format!("Emails {name}")
                    } else {
                        format!("Messages {name}")
                    })
                })
                .flatten();
            let undated = day(&args["delivery_date"])
                .is_none()
                .then(|| NO_DELIVERY.to_string());
            match (sends, undated) {
                (Some(a), Some(b)) => Some(format!("{a}. {b}")),
                (a, b) => a.or(b),
            }
        }
        REMOVE_MILESTONE => Some(REMOVES.to_string()),
        SEND_PLAN => Some(match (ctx.may_invite, ctx.unaccepted) {
            (true, 1) => {
                format!(
                    "{NOTIFIES_CLIENT}. Re-sends the invitation to 1 person who hasn't signed in"
                )
            }
            (true, n) if n > 1 => format!(
                "{NOTIFIES_CLIENT}. Re-sends the invitation to {n} people who haven't signed in"
            ),
            _ => NOTIFIES_CLIENT.to_string(),
        }),
        SET_MILESTONE_DATES | MOVE_DATES => {
            takes_plan_back(line, ctx).then(|| TAKES_PLAN_BACK.into())
        }
        _ => None,
    }
}

/// Whether a date line withdraws the sent plan when it runs.
pub fn takes_plan_back(line: &CardLine, ctx: &Ctx) -> bool {
    let (Some(plan), Some(m)) = (ctx.plan, &ctx.milestone) else {
        return false;
    };
    let args = &line.args;
    let effect = match line.tool.as_str() {
        SET_MILESTONE_DATES => {
            let start = day(&args["planned_start"]).unwrap_or(m.facts.planned_start);
            let end = day(&args["planned_end"]).unwrap_or(m.facts.planned_end);
            let after = MilestoneFacts {
                planned_start: start,
                planned_end: end,
                ..m.facts
            };
            milestone_edit_effect(plan, &m.facts, &after)
        }
        MOVE_DATES => {
            let (Some(start), Some(end)) =
                (day(&args["dates"]["start"]), day(&args["dates"]["end"]))
            else {
                return false;
            };
            let Some(to) = Span::new(start, end) else {
                return false;
            };
            let planned = match ctx.task_status {
                None => plan_milestone_dates(plan, &m.facts, m.id, &m.tasks, to),
                Some(status) => plan_task_dates(plan, &m.facts, m.id, &[], status, to),
            };
            match planned {
                Ok(p) => p.effect,
                Err(_) => return false,
            }
        }
        _ => return false,
    };
    effect == EditEffect::WithdrawsSentPlan
}

fn trimmed(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn day(v: &Value) -> Option<NaiveDate> {
    v.as_str().and_then(|s| s.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::planning::MilestoneKind;
    use serde_json::json;

    fn line(tool: &str, args: Value) -> CardLine {
        CardLine {
            n: 1,
            tool: tool.into(),
            args,
            text: String::new(),
            warning: None,
            prepared: true,
        }
    }

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn review(plan: PlanStatus) -> Ctx {
        Ctx {
            plan: Some(plan),
            milestone: Some(Milestone {
                id: MilestoneId::new(),
                facts: MilestoneFacts {
                    position: 1,
                    kind: MilestoneKind::Review,
                    status: WorkStatus::NotStarted,
                    planned_start: d(1),
                    planned_end: d(5),
                    agreed_date: None,
                    dates_placeholder: false,
                },
                tasks: vec![],
            }),
            ..Ctx::default()
        }
    }

    #[test]
    fn invitations_warn_only_when_sent_now() {
        let ctx = Ctx::default();
        let invite = line(
            INVITE_CLIENT,
            json!({ "display_name": " Riya ", "email": "r@k.com" }),
        );
        assert_eq!(for_line(&invite, &ctx).as_deref(), Some("Emails Riya"));
        let invite = line(
            INVITE_CLIENT,
            json!({ "display_name": "Riya", "phone": "+919800000000" }),
        );
        assert_eq!(for_line(&invite, &ctx).as_deref(), Some("Messages Riya"));
        let person = |send_now: bool| {
            line(
                CREATE_PROJECT,
                json!({ "name": "G", "delivery_date": "2026-12-31",
                        "client_person": { "name": "Dev", "contact": "d@k.com", "send_now": send_now } }),
            )
        };
        assert_eq!(for_line(&person(true), &ctx).as_deref(), Some("Emails Dev"));
        assert_eq!(for_line(&person(false), &ctx), None);
        assert_eq!(
            for_line(
                &line(
                    CREATE_PROJECT,
                    json!({ "name": "G", "delivery_date": "2026-12-31" })
                ),
                &ctx
            ),
            None
        );
        // No delivery date: said, with the email when there is one.
        assert_eq!(
            for_line(&line(CREATE_PROJECT, json!({ "name": "G" })), &ctx).as_deref(),
            Some(NO_DELIVERY)
        );
        let undated = line(
            CREATE_PROJECT,
            json!({ "name": "G", "client_person": { "name": "Dev", "contact": "d@k.com", "send_now": true } }),
        );
        assert_eq!(
            for_line(&undated, &ctx),
            Some(format!("Emails Dev. {NO_DELIVERY}"))
        );
        assert_eq!(
            for_line(&line(REMOVE_MILESTONE, json!({})), &ctx).as_deref(),
            Some(REMOVES)
        );
    }

    #[test]
    fn sending_the_plan_counts_who_is_invited_again() {
        let send = line(SEND_PLAN, json!({}));
        let ctx = |may_invite, unaccepted| Ctx {
            may_invite,
            unaccepted,
            ..Ctx::default()
        };
        assert_eq!(
            for_line(&send, &ctx(true, 0)).as_deref(),
            Some(NOTIFIES_CLIENT)
        );
        assert_eq!(
            for_line(&send, &ctx(false, 3)).as_deref(),
            Some(NOTIFIES_CLIENT)
        );
        assert!(
            for_line(&send, &ctx(true, 1))
                .unwrap()
                .ends_with("1 person who hasn't signed in")
        );
        assert!(
            for_line(&send, &ctx(true, 2))
                .unwrap()
                .ends_with("2 people who haven't signed in")
        );
    }

    #[test]
    fn only_a_sent_plans_client_dates_take_it_back() {
        let dates = line(SET_MILESTONE_DATES, json!({ "planned_end": "2026-12-08" }));
        assert!(takes_plan_back(&dates, &review(PlanStatus::Sent)));
        assert!(!takes_plan_back(&dates, &review(PlanStatus::Draft)));
        let same = line(SET_MILESTONE_DATES, json!({ "planned_end": "2026-12-05" }));
        assert!(!takes_plan_back(&same, &review(PlanStatus::Sent)));
        let mut internal = review(PlanStatus::Sent);
        internal.milestone.as_mut().unwrap().facts.kind = MilestoneKind::Internal;
        assert!(!takes_plan_back(&dates, &internal));

        let shift = line(
            MOVE_DATES,
            json!({ "dates": { "start": "2026-12-02", "end": "2026-12-06" } }),
        );
        assert!(takes_plan_back(&shift, &review(PlanStatus::Sent)));
        // A task inside its milestone leaves the plan alone; one outside grows the milestone.
        let mut task = review(PlanStatus::Sent);
        task.task_status = Some(WorkStatus::NotStarted);
        let inside = line(
            MOVE_DATES,
            json!({ "dates": { "start": "2026-12-02", "end": "2026-12-03" } }),
        );
        assert!(!takes_plan_back(&inside, &task));
        let outside = line(
            MOVE_DATES,
            json!({ "dates": { "start": "2026-12-04", "end": "2026-12-09" } }),
        );
        assert!(takes_plan_back(&outside, &task));
    }
}
