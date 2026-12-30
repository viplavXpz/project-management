//! The project draft (AI helper plan, Phase 1): a whole new project as one document, which the
//! server previews without writing and creates in one transaction (`routes::project_draft`).
//!
//! The draft holds the company (an existing one by id, or a new one by name with its details),
//! the name, the delivery date, the template or the person's own milestones (names, kinds, dates
//! or lengths, people), the client people, the review rounds and who sends feedback, sharing and
//! QC, and a few words of brief. Only the company, the name and the delivery date are asked for
//! (owner decision, 17 Dec 2026); everything else left out is the studio's usual and is listed in
//! `assumed`.
//!
//! [`evaluate`] reads as the person (RLS) and judges the draft with the person's rights: the
//! plan's dates worked back from the delivery, problems in place (`issues`, each naming its
//! field), and suggestions. Create runs the very same evaluation inside its transaction and
//! writes only a draft with no blocking issue.
//!
//! - [`plan`]: the calendar work, without a database.
//! - [`resolve`]: what the helper's model says of a draft, by **names**, turned into ids as the
//!   person, with what was unknown or ambiguous.
//! - [`change`]: that, made as a change on the open draft: what it leaves out stays.
//! - [`helper`]: one `draft_project` call, and the stored draft.
//! - [`model`]: the drafting turn's instructions and its one tool, `draft_project`.
//!
//! The evaluation set that measures the helper's drafts is in `crates/api/tests/evals/`.

pub mod change;
pub mod helper;
pub mod model;
pub mod plan;
pub mod resolve;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, RoleId, UserId};
use domain::planning::{MilestoneKind, WorkStatus, today_ist};
use domain::principal::{Principal, ProjectScope, Side};
use domain::review::RoundMode;
use domain::schedule::{BookingSource, Calendar, counts_as_booking};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::ApiError;
use crate::routes::projects::{
    CODE_MAX_CHARS, ClientPerson, NAME_MAX_CHARS, Person, as_creator, checked_person, clean,
    job_type, round_limit, send_mode,
};
use plan::RowDates;

/// The most milestones a draft may hold.
pub const MAX_MILESTONES: usize = 60;
/// The most client people a draft may invite.
pub const MAX_CLIENT_PEOPLE: usize = 10;
/// The longest brief note.
pub const BRIEF_MAX_CHARS: usize = 2000;
/// The longest plan a busy check looks over, in calendar days.
const BUSY_WINDOW_DAYS: i64 = 400;
/// The people suggested for a milestone nobody is on.
const SUGGESTED_PEOPLE: usize = 3;

/// A whole new project. Every field may be missing in a preview; create needs the company, the
/// name and the delivery date.
#[derive(Debug, Clone, Default, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectDraft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<DraftCompany>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The day the client gets the final files; the plan is worked back from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<NaiveDate>,
    /// Left out: made from the client's name and the year ("KEST-26-1").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The plan template. Left out: the studio's usual one (the last used), marked assumed, unless
    /// `milestones` gives the plan; `null`: no template.
    #[serde(
        default,
        deserialize_with = "crate::routes::milestones::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub template_id: Option<Option<Uuid>>,
    /// The plan as the person edited it, in order. Left out: the template's milestones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestones: Option<Vec<DraftMilestone>>,
    /// Studio people put on rows of the plan by their place (0 is the first), added to each
    /// row's own `people`: how the template's milestones get people without being rewritten.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignments: Vec<DraftAssignment>,
    /// People at the client, invited with the project. Nothing is sent to them until the plan
    /// is sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub client_people: Vec<DraftClientPerson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_limit: Option<i32>,
    /// `project` (the rounds are shared across the project) or `milestone` (each review step
    /// gets `round_limit` rounds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_mode: Option<String>,
    /// `any_member` or `client_lead_only`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_send_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_type: Option<String>,
    /// `artist` or `lead`: who shares review versions with the client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_by: Option<String>,
    /// Sharing waits for a colleague's QC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qc_required: Option<bool>,
    /// A few words about the brief, kept on the project for the studio. Brief files are added
    /// to the project after it is created (`purpose: brief` uploads).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_note: Option<String>,
    /// The helper's stored draft this one started from (`GET /api/projects/draft/{id}` fills
    /// it in): one of the person's own. Create then marks its audit entries "via the helper" and
    /// remembers the project on that draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_draft_id: Option<Uuid>,
}

/// The client company: `id` for one that exists (a client, or a prospect that becomes one), or
/// `name` (with optional details) for one to look up or make.
#[derive(Debug, Clone, Default, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftCompany {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Two letters (`IN`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

/// One milestone of the plan.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftMilestone {
    pub name: String,
    pub kind: MilestoneKind,
    /// Left out: worked back from the delivery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<NaiveDate>,
    /// Working days it usually takes, for the spread (1 to 250).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_days: Option<i32>,
    /// Studio people on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Uuid>,
}

/// People on one row of the plan.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftAssignment {
    /// The row's place in the plan, from 0.
    pub row: usize,
    pub people: Vec<Uuid>,
}

/// A person at the client.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftClientPerson {
    pub name: String,
    /// Their email address, as the person typed it: what they sign in with.
    pub contact: String,
    /// Optional: their WhatsApp number, as typed. The invitation also goes there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    /// A client role. Default: the built-in Client lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<Uuid>,
}

/// A problem with one part of the draft. `blocking` ones stop Create; the others are shown in
/// place and Create goes ahead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftIssue {
    /// `required` (company, name, delivery_date), `unknown_company`, `company_needed`,
    /// `invalid_name`, `invalid_code`, `code_taken`, `invalid_job_type`, `invalid_round_limit`,
    /// `invalid_round_mode`,
    /// `invalid_send_mode`, `invalid_share_by`, `invalid_website`, `invalid_location`,
    /// `invalid_country`, `unknown_template`, `too_many_milestones`, `invalid_length`,
    /// `invalid_date`, `bad_dates`, `delivery_exists`, `delivery_mismatch` (the delivery
    /// milestone is not on the delivery date), `unknown_row`, `invalid_assignee`,
    /// `too_many_assignees`,
    /// `not_allowed`, `invalid_display_name`, `invalid_identifier`, `workspace_address`,
    /// `unknown_role`, `role_side_mismatch`, `duplicate_client_person`,
    /// `too_many_client_people`, `invalid_brief_note`, and at create the invitation's own
    /// (`is_staff`, `belongs_to_other_company`, ...), `company_ambiguous` (several prospects
    /// have that name and none is a client: one `use_company` suggestion each),
    /// `unknown_helper_draft`, `draft_used` (the helper's draft already made a project),
    /// `draft_expired`. Not blocking: `company_exists`,
    /// `company_prospect` (it becomes a client), `company_similar`, `delivery_in_past`,
    /// `delivery_too_soon`, `delivery_not_working_day`, `starts_in_past`, `after_delivery`,
    /// `nobody_on_milestone`, `person_busy`, `access_ends_first`, `no_client_person`.
    pub code: String,
    /// The part of the draft: `company`, `name`, `delivery_date`, `template_id`,
    /// `milestones[2].people[0]`, `client_people[1].contact`, ...
    pub field: String,
    pub blocking: bool,
    /// The person concerned (`person_busy`, `access_ends_first`, `invalid_assignee`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Uuid>,
    /// The company concerned (`company_exists`, `company_prospect`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_id: Option<Uuid>,
    /// A name to show with it (the company or person).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A day (`access_ends_first`: the last day of access).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<NaiveDate>,
    /// A count of working days (`person_busy`: booked days inside the milestone;
    /// `delivery_too_soon`: the working days there are).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
}

/// Something the person may accept with one click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftSuggestion {
    /// `use_template` (`template_id`, `name`), `assign` (`user_id`, `name`, `days`: booked
    /// working days inside the milestone; free staff first, freelancers only when the draft names
    /// them), `later_delivery` (`date`: the first that fits the plan), `working_delivery`
    /// (`date`: the nearest working day), `use_company` (`company_id`, `name`, and `location`
    /// and `website` when the company has them: a look-alike, or one of several prospects of
    /// the same name).
    pub code: String,
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    /// What tells same-named companies apart (`use_company`): where it is, its website.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
}

/// The company as the draft resolves it.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftCompanyView {
    /// Absent for a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    pub name: String,
    /// `client`, `prospect` (it becomes a client on Create), `new`, or `ambiguous` (several
    /// prospects have the name: see the `company_ambiguous` issue).
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftTemplateView {
    pub id: Uuid,
    pub name: String,
}

/// The project's settings as Create would write them.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftSettings {
    pub round_limit: i32,
    /// `project` or `milestone`.
    pub round_mode: String,
    pub feedback_send_mode: String,
    pub share_by: String,
    pub qc_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_type: Option<String>,
}

/// A studio person on a milestone of the draft.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftPersonView {
    pub user_id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_name: Option<String>,
    pub freelancer: bool,
    /// A freelancer's last day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<NaiveDate>,
    /// Working days of the milestone on which they are already booked elsewhere.
    pub busy_days: u32,
}

/// One milestone of the plan, dated.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftPlanRow {
    pub name: String,
    pub kind: MilestoneKind,
    /// Absent only while the draft has no delivery date (and the person gave none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_days: Option<i32>,
    /// The server chose the dates (worked back from the delivery).
    pub dates_worked_out: bool,
    /// Added by the server: the plan had no delivery milestone.
    pub added: bool,
    pub people: Vec<DraftPersonView>,
}

/// Someone the person may put on the draft's milestones (the Create screen's people picker), with
/// how busy they are in each milestone of the plan.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftCandidate {
    pub user_id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_name: Option<String>,
    pub freelancer: bool,
    /// A freelancer's last day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<NaiveDate>,
    /// One per row of `plan`, in its order: the milestone's working days on which they are
    /// already booked elsewhere (0 for a row with no dates yet). Empty when the plan is too long
    /// for the bookings to be read: how busy they are is then not known.
    pub busy_days: Vec<u32>,
    /// One per row of `plan`: the milestone's first working day on which they are free; `null`
    /// when they are booked on every one, or the row has no dates yet. Empty with `busy_days`.
    pub free_from: Vec<Option<NaiveDate>>,
}

/// A person at the client as the draft will invite them.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftClientView {
    pub name: String,
    /// The contact as it will be stored (email in lower case, phone in international form).
    pub contact: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_name: Option<String>,
}

/// What Create would make of the draft, and what is wrong with it. Nothing was written.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftPreview {
    /// No blocking issue: Create would make this project.
    pub ready: bool,
    /// The essentials still missing (`company`, `name`, `delivery_date`): the only questions.
    pub missing: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<DraftCompanyView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<NaiveDate>,
    /// Working days from today to the delivery, both included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<DraftTemplateView>,
    pub settings: DraftSettings,
    pub plan: Vec<DraftPlanRow>,
    /// The studio people the person may put on milestones, for the people picker: staff first,
    /// then freelancers, each by name. Empty without the right to give work.
    #[serde(default)]
    pub people: Vec<DraftCandidate>,
    pub client_people: Vec<DraftClientView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_note: Option<String>,
    /// What the server filled in because the draft left it out: `template`, `round_limit`,
    /// `round_mode`,
    /// `feedback_send_mode`, `share_by`, `qc_required`, `final_delivery` (a plan with no delivery
    /// milestone gets one), `creator_on_milestones` (an artist who makes a project is on every
    /// milestone).
    pub assumed: Vec<String>,
    pub issues: Vec<DraftIssue>,
    pub suggestions: Vec<DraftSuggestion>,
}

impl DraftIssue {
    pub(crate) fn new(code: &str, field: impl Into<String>, blocking: bool) -> Self {
        Self {
            code: code.to_string(),
            field: field.into(),
            blocking,
            user_id: None,
            company_id: None,
            name: None,
            date: None,
            days: None,
        }
    }
}

impl DraftSuggestion {
    fn new(code: &str, field: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            field: field.into(),
            template_id: None,
            user_id: None,
            company_id: None,
            name: None,
            date: None,
            days: None,
            location: None,
            website: None,
        }
    }
}

/// The company Create uses.
#[derive(Debug, Clone)]
pub(crate) enum CompanyPick {
    Existing(db::companies::Company),
    New(db::companies::NewCompany),
}

/// One milestone as Create writes it.
#[derive(Debug, Clone)]
pub(crate) struct WriteRow {
    pub name: String,
    pub kind: MilestoneKind,
    pub start: NaiveDate,
    pub end: NaiveDate,
    /// The people the draft named (the creator, when added, is not among them).
    pub named: Vec<UserId>,
}

/// Everything Create needs, present only when the draft has no blocking issue.
#[derive(Debug, Clone)]
pub(crate) struct Ready {
    pub company: CompanyPick,
    pub name: String,
    pub code: Option<String>,
    pub delivery: NaiveDate,
    pub template: Option<db::templates::Template>,
    pub rows: Vec<WriteRow>,
    /// An artist creator is put on every milestone.
    pub creator_on_all: bool,
    pub persons: Vec<(usize, Person)>,
    pub settings: DraftSettings,
    pub brief_note: Option<String>,
}

/// The preview, and what Create writes when it is ready.
pub(crate) struct Evaluated {
    pub preview: DraftPreview,
    pub ready: Option<Ready>,
}

/// A studio person work may be given to, as the person sees them.
#[derive(Debug, Clone)]
pub(crate) struct Staff {
    pub id: Uuid,
    pub name: String,
    pub role_name: Option<String>,
    pub admin: bool,
    pub freelancer: bool,
    pub access_ends_on: Option<NaiveDate>,
}

/// The studio people the caller may give work to on `today`: active studio users, freelancers
/// whose access has not ended. Clients and other studios' people are never among them (RLS).
pub(crate) async fn staff(
    c: &mut PgConnection,
    today: NaiveDate,
) -> Result<Vec<Staff>, sqlx::Error> {
    type Row = (
        Uuid,
        String,
        Option<String>,
        Option<String>,
        bool,
        Option<NaiveDate>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "select u.id, u.display_name, r.name, r.builtin_key, m.is_freelancer, m.access_ends_on \
         from app.users u \
         join app.studio_memberships m on m.user_id = u.id \
         left join app.roles r on r.id = m.role_id \
         where u.side = 'studio' and u.status = 'active' \
           and not (m.is_freelancer and m.access_ends_on < $1) \
         order by lower(u.display_name), u.id",
    )
    .bind(today)
    .fetch_all(c)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, role_name, key, freelancer, ends)| Staff {
            id,
            name,
            role_name,
            admin: key.as_deref() == Some("admin"),
            freelancer,
            access_ends_on: if freelancer { ends } else { None },
        })
        .collect())
}

/// What a new project gets when nobody says otherwise. One set, used by the helper's card, the
/// draft and the studio facts the helper reads, so the owner's choice between these fixed values
/// and "copy the latest project" is one change here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usual {
    pub round_limit: i32,
    /// `project` or `milestone` (0125).
    pub round_mode: &'static str,
    pub feedback_send_mode: &'static str,
    pub share_by: &'static str,
    pub qc_required: bool,
}

/// The studio's usual settings for now: 3 review rounds shared across the project (owner answer,
/// 18 Dec 2026), anyone at the client sends feedback, artists share, no QC step.
pub const USUAL: Usual = Usual {
    round_limit: 3,
    round_mode: "project",
    feedback_send_mode: "any_member",
    share_by: "artist",
    qc_required: false,
};

/// The usual template: the one used last, else the first by name (the Create form's rule).
pub fn usual_of(all: &[db::templates::Template]) -> Option<&db::templates::Template> {
    all.iter()
        .filter(|t| t.last_used_at.is_some())
        .max_by_key(|t| t.last_used_at)
        .or_else(|| all.first())
}

/// The usual template, read.
async fn usual_template(
    c: &mut PgConnection,
) -> Result<Option<db::templates::Template>, sqlx::Error> {
    let all = db::templates::list(c).await?;
    Ok(usual_of(&all).cloned())
}

/// A new project's plan from its template (or the person's own milestones): those rows, and a
/// Final delivery when none of them is the delivery and there is a delivery date. The helper's
/// card and the draft both build it here.
pub fn plan_of(
    rows: impl IntoIterator<Item = (String, MilestoneKind)>,
    delivery: Option<NaiveDate>,
) -> Vec<(String, MilestoneKind, bool)> {
    let mut out: Vec<(String, MilestoneKind, bool)> =
        rows.into_iter().map(|(n, k)| (n, k, false)).collect();
    if delivery.is_some() && !out.iter().any(|(_, k, _)| *k == MilestoneKind::Delivery) {
        out.push((FINAL_DELIVERY.to_string(), MilestoneKind::Delivery, true));
    }
    out
}

/// The name of the delivery milestone a plan without one gets.
pub const FINAL_DELIVERY: &str = "Final delivery";

/// Whether `milestones` are `t`'s rows, in order (names and kinds; dates, lengths and people may
/// differ), with the Final delivery a plan without a delivery gets (`plan_of`) allowed at the end.
fn rows_of_template(t: &db::templates::Template, milestones: &[DraftMilestone]) -> bool {
    let want = plan_of(
        t.items.iter().map(|i| (i.name.clone(), i.kind)),
        Some(NaiveDate::MIN),
    );
    let same = |n: usize| {
        milestones.len() == n
            && milestones
                .iter()
                .zip(&want)
                .all(|(m, (name, kind, _))| m.name.trim() == name && m.kind == *kind)
    };
    same(want.len()) || (want.last().is_some_and(|(_, _, added)| *added) && same(want.len() - 1))
}

/// What `name` finds among the companies the person sees.
pub(crate) enum Named {
    None,
    /// The client of that name, or the one prospect.
    One(Box<db::companies::Company>),
    /// Several prospects of that name and no client: which is meant is a question.
    Several(Vec<db::companies::Company>),
}

/// The company `name` names, as the person sees them: a client of that name (client names are
/// unique), else the one prospect; several prospects and no client are never picked silently.
pub(crate) async fn company_named(c: &mut PgConnection, name: &str) -> Result<Named, sqlx::Error> {
    let mut all = db::companies::named(c, name).await?;
    Ok(match all.first() {
        None => Named::None,
        Some(first) if first.is_client() || all.len() == 1 => {
            Named::One(Box::new(all.swap_remove(0)))
        }
        Some(_) => Named::Several(all),
    })
}

/// A name as compared for "looks like the same company": lower case, letters and digits only,
/// without the usual company words.
const NORM: &str = "regexp_replace(regexp_replace(lower({x}), \
     '\\m(pvt|private|ltd|limited|llp|llc|inc|co|corp|company|the|and)\\M', '', 'g'), \
     '[^a-z0-9]+', '', 'g')";

/// Visible companies whose name looks like `name` without being it (letter case aside): the same
/// once the usual company words and punctuation are dropped, or one starting with the other.
async fn similar_companies(
    c: &mut PgConnection,
    name: &str,
) -> Result<Vec<(Uuid, String, bool)>, sqlx::Error> {
    let mine = NORM.replace("{x}", "$1");
    let theirs = NORM.replace("{x}", "c.name");
    sqlx::query_as(&format!(
        "select c.id, c.name, c.client_since is not null from app.companies c \
         where lower(c.name) <> lower(btrim($1)) \
           and ({theirs} = {mine} \
                or (length({mine}) >= 4 and length({theirs}) >= 4 \
                    and ({theirs} like {mine} || '%' or {mine} like {theirs} || '%'))) \
         order by c.client_since is null, lower(c.name), c.id limit 5"
    ))
    .bind(name)
    .fetch_all(c)
    .await
}

/// Every booking (one person, a span of days) of studio people between two days that the caller
/// may know about: work on the projects they see, and when colleagues are busy elsewhere for those
/// who read the whole schedule (`app.studio_busy`, days only).
async fn bookings(
    c: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<BTreeMap<Uuid, Vec<(NaiveDate, NaiveDate)>>, sqlx::Error> {
    type Row = (Uuid, Option<String>, String, bool, NaiveDate, NaiveDate);
    let rows: Vec<Row> = sqlx::query_as(
        "select b.user_id, b.kind, b.status, b.placeholder, \
                greatest(b.planned_start, $1), least(b.planned_end, $2) \
         from (select t.assignee_user_id as user_id, null::text as kind, t.status, \
                      m.dates_placeholder as placeholder, t.planned_start, t.planned_end, \
                      t.project_id \
               from app.tasks t join app.milestones m on m.id = t.milestone_id \
               where t.assignee_user_id is not null \
               union all \
               select a.user_id, m.kind, m.status, m.dates_placeholder, m.planned_start, \
                      m.planned_end, m.project_id \
               from app.milestone_assignees a join app.milestones m on m.id = a.milestone_id \
               where not exists (select 1 from app.tasks t where t.milestone_id = m.id)) b \
         join app.projects p on p.id = b.project_id and p.archived_at is null \
         where b.planned_start <= $2 and b.planned_end >= $1",
    )
    .bind(from)
    .bind(to)
    .fetch_all(&mut *c)
    .await?;
    let mut out: BTreeMap<Uuid, Vec<(NaiveDate, NaiveDate)>> = BTreeMap::new();
    for (user, kind, status, placeholder, f, t) in rows {
        let source = match kind.as_deref().map(MilestoneKind::parse) {
            None => BookingSource::Task,
            Some(Some(k)) => BookingSource::WholeMilestone(k),
            Some(None) => continue,
        };
        let status = WorkStatus::parse(&status).unwrap_or(WorkStatus::InProgress);
        if counts_as_booking(source, status, placeholder) {
            out.entry(user).or_default().push((f, t));
        }
    }
    let elsewhere: Vec<(Uuid, NaiveDate, NaiveDate)> =
        sqlx::query_as("select user_id, from_day, to_day from app.studio_busy($1, $2)")
            .bind(from)
            .bind(to)
            .fetch_all(&mut *c)
            .await?;
    for (user, f, t) in elsewhere {
        out.entry(user).or_default().push((f, t));
    }
    Ok(out)
}

/// The code of a refusal (`ApiError::Unprocessable` / `Conflict`), for an issue.
pub(crate) fn code_of(e: &ApiError) -> Option<&'static str> {
    match e {
        ApiError::Unprocessable(code) | ApiError::Conflict(code) => Some(code),
        _ => None,
    }
}

/// Judge `draft` as `p` sees the studio on the day of `now`. Reads only.
pub(crate) async fn evaluate(
    c: &mut PgConnection,
    p: &Principal,
    workspace_domain: &str,
    draft: &ProjectDraft,
    now: DateTime<Utc>,
) -> Result<Evaluated, ApiError> {
    let today = today_ist(now);
    // Rights are those the person has on the project once made (an artist joins what they make).
    let future = ProjectId::new();
    let me = as_creator(p, future);
    let mut issues: Vec<DraftIssue> = Vec::new();
    let mut suggestions: Vec<DraftSuggestion> = Vec::new();
    let mut assumed: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let block = |issues: &mut Vec<DraftIssue>, code: &str, field: &str| {
        issues.push(DraftIssue::new(code, field, true));
    };

    // The essentials.
    let name = match draft.name.as_deref().map(str::trim) {
        None | Some("") => {
            missing.push("name".into());
            block(&mut issues, "required", "name");
            None
        }
        Some(n) => match clean(n, NAME_MAX_CHARS, "invalid_name") {
            Ok(n) => Some(n),
            Err(e) => {
                block(&mut issues, code_of(&e).unwrap_or("invalid_name"), "name");
                None
            }
        },
    };
    let code = match draft.code.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => {
            let ok = clean(raw, CODE_MAX_CHARS, "invalid_code")
                .ok()
                .filter(|code| {
                    code.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                });
            match ok {
                None => {
                    block(&mut issues, "invalid_code", "code");
                    None
                }
                Some(code) => {
                    let taken: bool = sqlx::query_scalar(
                        "select exists (select 1 from app.projects where lower(code) = lower($1))",
                    )
                    .bind(&code)
                    .fetch_one(&mut *c)
                    .await?;
                    if taken {
                        block(&mut issues, "code_taken", "code");
                    }
                    Some(code)
                }
            }
        }
    };
    let delivery = draft.delivery_date;
    if delivery.is_none() {
        missing.push("delivery_date".into());
        block(&mut issues, "required", "delivery_date");
    }
    if let Some(d) = delivery
        && crate::scope::check_date(d).is_err()
    {
        block(&mut issues, "invalid_date", "delivery_date");
    }

    // A helper's draft makes one project, while it lasts, and only for its maker.
    if let Some(id) = draft.helper_draft_id {
        match db::assistant::draft(c, id).await? {
            None => block(&mut issues, "unknown_helper_draft", "helper_draft_id"),
            Some(d) if d.project_id.is_some() => {
                block(&mut issues, "draft_used", "helper_draft_id");
            }
            Some(d) if d.expires_at <= now => {
                block(&mut issues, "draft_expired", "helper_draft_id");
            }
            Some(_) => {}
        }
    }

    // The company.
    let (company_view, company_pick) = company(
        c,
        draft.company.as_ref(),
        &mut issues,
        &mut suggestions,
        &mut missing,
    )
    .await?;

    // Settings: the person's, else the studio's usual.
    let rounds = match draft.round_limit {
        None => {
            assumed.push("round_limit".into());
            USUAL.round_limit
        }
        Some(n) => round_limit(n).unwrap_or_else(|_| {
            block(&mut issues, "invalid_round_limit", "round_limit");
            n
        }),
    };
    let round_mode = match draft.round_mode.as_deref() {
        None => {
            assumed.push("round_mode".into());
            USUAL.round_mode.to_string()
        }
        Some(m) => match RoundMode::parse(m) {
            Some(m) => m.as_str().to_string(),
            None => {
                block(&mut issues, "invalid_round_mode", "round_mode");
                m.to_string()
            }
        },
    };
    let mode = match draft.feedback_send_mode.as_deref() {
        None => {
            assumed.push("feedback_send_mode".into());
            USUAL.feedback_send_mode.to_string()
        }
        Some(m) => match send_mode(m) {
            Ok(m) => m.to_string(),
            Err(_) => {
                block(&mut issues, "invalid_send_mode", "feedback_send_mode");
                m.to_string()
            }
        },
    };
    let mut share_by = match draft.share_by.as_deref() {
        None => {
            assumed.push("share_by".into());
            USUAL.share_by.to_string()
        }
        Some(s) if s == "artist" || s == "lead" => s.to_string(),
        Some(s) => {
            block(&mut issues, "invalid_share_by", "share_by");
            s.to_string()
        }
    };
    let mut qc_required = match draft.qc_required {
        None => {
            assumed.push("qc_required".into());
            USUAL.qc_required
        }
        Some(q) => q,
    };
    // Sharing and QC are `version.share`'s: without it a new project keeps its own (artists
    // share, no QC), and asking for anything else is refused.
    if !can(&me, Cap::VersionShare, Some(future)) {
        if draft.share_by.as_deref().is_some_and(|s| s != "artist") {
            block(&mut issues, "not_allowed", "share_by");
        } else if draft.qc_required == Some(true) {
            block(&mut issues, "not_allowed", "qc_required");
        }
        if draft.share_by.is_none() {
            share_by = "artist".into();
        }
        if draft.qc_required.is_none() {
            qc_required = false;
        }
    }
    let job = match draft.job_type.as_deref().map(job_type).transpose() {
        Ok(j) => j.flatten(),
        Err(_) => {
            block(&mut issues, "invalid_job_type", "job_type");
            None
        }
    };
    let brief_note = match draft.brief_note.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(b) => {
            let b = domain::text::normalise_newlines(b);
            if b.chars().count() > BRIEF_MAX_CHARS || crate::scope::bad_multiline(&b) {
                block(&mut issues, "invalid_brief_note", "brief_note");
            }
            Some(b)
        }
    };

    // The template and the plan's rows.
    // The person's own milestones are the plan. A template given beside them stays the plan's
    // template only while the milestones are still its rows (the Create screen writes the plan
    // into the draft to set one row's dates); otherwise it is not used (not shown, not marked
    // used, not in the audit entry).
    let explicit_rows = draft.milestones.is_some();
    let template = match draft.template_id {
        Some(Some(id)) if explicit_rows => db::templates::get(c, domain::ids::TemplateId(id))
            .await?
            .filter(|t| {
                draft
                    .milestones
                    .as_deref()
                    .is_some_and(|ms| rows_of_template(t, ms))
            }),
        _ if explicit_rows => None,
        Some(Some(id)) => {
            let t = db::templates::get(c, domain::ids::TemplateId(id)).await?;
            if t.is_none() {
                block(&mut issues, "unknown_template", "template_id");
            }
            t
        }
        Some(None) => None,
        None => {
            let t = usual_template(c).await?;
            if t.is_some() {
                assumed.push("template".into());
            }
            t
        }
    };
    if template.is_none()
        && !explicit_rows
        && let Some(t) = usual_template(c).await?
    {
        let mut s = DraftSuggestion::new("use_template", "template_id");
        s.template_id = Some(t.id.as_uuid());
        s.name = Some(t.name.clone());
        suggestions.push(s);
    }
    struct Row {
        name: String,
        kind: MilestoneKind,
        dates: RowDates,
        people: Vec<Uuid>,
        added: bool,
    }
    let mut rows: Vec<Row> = match (&draft.milestones, &template) {
        (Some(ms), _) => ms
            .iter()
            .map(|m| Row {
                name: m.name.clone(),
                kind: m.kind,
                dates: RowDates {
                    kind: m.kind,
                    length_days: m.length_days,
                    start: m.start,
                    end: m.end,
                },
                people: m.people.clone(),
                added: false,
            })
            .collect(),
        (None, Some(t)) => t
            .items
            .iter()
            .map(|i| Row {
                name: i.name.clone(),
                kind: i.kind,
                dates: RowDates {
                    kind: i.kind,
                    length_days: i.length_days,
                    start: None,
                    end: None,
                },
                people: Vec::new(),
                added: false,
            })
            .collect(),
        (None, None) => Vec::new(),
    };
    if explicit_rows && !can(&me, Cap::MilestoneEdit, Some(future)) {
        block(&mut issues, "not_allowed", "milestones");
    }
    if rows.len() > MAX_MILESTONES {
        block(&mut issues, "too_many_milestones", "milestones");
        rows.truncate(MAX_MILESTONES);
    }
    if plan_of(rows.iter().map(|r| (r.name.clone(), r.kind)), delivery)
        .last()
        .is_some_and(|(_, _, added)| *added)
    {
        assumed.push("final_delivery".into());
        rows.push(Row {
            name: FINAL_DELIVERY.into(),
            kind: MilestoneKind::Delivery,
            dates: RowDates {
                kind: MilestoneKind::Delivery,
                length_days: None,
                start: None,
                end: None,
            },
            people: Vec::new(),
            added: true,
        });
    }
    // At most a milestone's worth of people on each row, and as many assignments as rows, before
    // anything is looked up.
    let max = crate::routes::milestones::MAX_ASSIGNEES;
    for (i, r) in rows.iter_mut().enumerate() {
        if r.people.len() > max {
            block(
                &mut issues,
                "too_many_assignees",
                &format!("milestones[{i}].people"),
            );
            r.people.truncate(max);
        }
    }
    if draft.assignments.len() > MAX_MILESTONES {
        block(&mut issues, "too_many_assignees", "assignments");
    }
    // People put on rows by their place (the template's rows, as the helper names them).
    for (a, assignment) in draft.assignments.iter().take(MAX_MILESTONES).enumerate() {
        if assignment.people.len() > max {
            block(
                &mut issues,
                "too_many_assignees",
                &format!("assignments[{a}].people"),
            );
        }
        match rows.get_mut(assignment.row) {
            Some(r) => {
                let mut there: HashSet<Uuid> = r.people.iter().copied().collect();
                for id in assignment.people.iter().take(max) {
                    if there.insert(*id) {
                        r.people.push(*id);
                    }
                }
            }
            None => block(&mut issues, "unknown_row", &format!("assignments[{a}].row")),
        }
    }
    let mut deliveries = 0;
    for (i, r) in rows.iter_mut().enumerate() {
        let field = format!("milestones[{i}]");
        match clean(&r.name, NAME_MAX_CHARS, "invalid_name") {
            Ok(n) => r.name = n,
            Err(_) => block(&mut issues, "invalid_name", &format!("{field}.name")),
        }
        if r.kind == MilestoneKind::Delivery {
            deliveries += 1;
            if deliveries > 1 {
                block(&mut issues, "delivery_exists", &format!("{field}.kind"));
            }
        }
        if r.dates
            .length_days
            .is_some_and(|l| !(1..=domain::spread::LENGTH_MAX).contains(&l))
        {
            block(
                &mut issues,
                "invalid_length",
                &format!("{field}.length_days"),
            );
            r.dates.length_days = None;
        }
        // A date out of range is refused and not used (no plan is worked out over centuries).
        if r.dates
            .start
            .is_some_and(|d| crate::scope::check_date(d).is_err())
        {
            block(&mut issues, "invalid_date", &format!("{field}.start"));
            r.dates.start = None;
        }
        if r.dates
            .end
            .is_some_and(|d| crate::scope::check_date(d).is_err())
        {
            block(&mut issues, "invalid_date", &format!("{field}.end"));
            r.dates.end = None;
        }
    }

    // The calendar, and the plan's dates.
    let calendar = db::calendar::get(c).await?;
    let holidays: Vec<NaiveDate> = calendar.holidays.iter().map(|(d, _)| *d).collect();
    let cal = Calendar {
        weekdays: &calendar.weekdays,
        holidays: &holidays,
    };
    let mut row_dates: Vec<RowDates> = rows.iter().map(|r| r.dates).collect();
    if explicit_rows && template.is_none() {
        row_dates = plan::with_lengths(&row_dates);
    }
    let dated: Vec<Option<plan::Dated>> = match delivery {
        Some(d) if crate::scope::check_date(d).is_ok() => {
            let (dated, too_soon) = plan::date_rows(&row_dates, today, d, &cal);
            let days = plan::working_days(today, d, &cal);
            if d < today {
                issues.push(DraftIssue::new("delivery_in_past", "delivery_date", false));
            } else if too_soon {
                let mut issue = DraftIssue::new("delivery_too_soon", "delivery_date", false);
                issue.days = Some(days);
                issues.push(issue);
                if let Some(later) =
                    plan::earliest_delivery(plan::needed_days(&row_dates), today, &cal)
                {
                    let mut s = DraftSuggestion::new("later_delivery", "delivery_date");
                    s.date = Some(later);
                    suggestions.push(s);
                }
            }
            if !cal.is_working(d) {
                issues.push(DraftIssue::new(
                    "delivery_not_working_day",
                    "delivery_date",
                    false,
                ));
                if let Some(w) = plan::nearest_working_day(d, today, &cal) {
                    let mut s = DraftSuggestion::new("working_delivery", "delivery_date");
                    s.date = Some(w);
                    suggestions.push(s);
                }
            }
            dated.into_iter().map(Some).collect()
        }
        _ => row_dates
            .iter()
            .map(|r| match (r.start, r.end) {
                (Some(start), Some(end)) => Some(plan::Dated {
                    start,
                    end,
                    worked_out: false,
                }),
                _ => None,
            })
            .collect(),
    };
    for (i, d) in dated.iter().enumerate() {
        let Some(d) = d else { continue };
        let field = format!("milestones[{i}]");
        if d.end < d.start {
            block(&mut issues, "bad_dates", &format!("{field}.end"));
        }
        if d.start < today && delivery.is_some_and(|dl| dl >= today) {
            issues.push(DraftIssue::new(
                "starts_in_past",
                format!("{field}.start"),
                false,
            ));
        }
        if rows[i].kind == MilestoneKind::Delivery && delivery.is_some_and(|dl| d.end != dl) {
            // The project's delivery is its delivery milestone's day: one date, not two.
            block(&mut issues, "delivery_mismatch", &format!("{field}.end"));
        }
        if rows[i].kind != MilestoneKind::Delivery && delivery.is_some_and(|dl| d.end > dl) {
            issues.push(DraftIssue::new(
                "after_delivery",
                format!("{field}.end"),
                false,
            ));
        }
    }

    // People.
    let staff = staff(c, today).await?;
    let creator_on_all = p
        .studio_role
        .as_ref()
        .is_some_and(|r| r.scope == ProjectScope::Assigned);
    if creator_on_all && !rows.is_empty() {
        assumed.push("creator_on_milestones".into());
    }
    let may_assign = can(&me, Cap::TaskAssign, Some(future));
    let named_anywhere: HashSet<Uuid> = rows.iter().flat_map(|r| r.people.clone()).collect();
    let span =
        dated
            .iter()
            .flatten()
            .fold(None, |acc: Option<(NaiveDate, NaiveDate)>, d| match acc {
                None => Some((d.start.min(d.end), d.end.max(d.start))),
                Some((a, b)) => Some((a.min(d.start), b.max(d.end))),
            });
    let read_bookings = span.is_some_and(|(from, to)| (to - from).num_days() <= BUSY_WINDOW_DAYS);
    let booked = match span {
        Some((from, to)) if read_bookings => bookings(c, from, to).await?,
        _ => BTreeMap::new(),
    };
    let none: Vec<(NaiveDate, NaiveDate)> = Vec::new();
    let busy_in = |user: Uuid, d: &plan::Dated| -> u32 {
        plan::busy_days(booked.get(&user).unwrap_or(&none), d.start, d.end, &cal)
    };
    let mut plan_rows = Vec::with_capacity(rows.len());
    let mut write_rows = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let field = format!("milestones[{i}].people");
        let mut seen = BTreeSet::new();
        let mut people = Vec::new();
        let mut named = Vec::new();
        if !r.people.is_empty() && !may_assign {
            // Not theirs to choose: nobody named is looked up or shown.
            block(&mut issues, "not_allowed", &field);
        }
        let asked: &[Uuid] = if may_assign { &r.people } else { &[] };
        for (j, id) in asked.iter().enumerate() {
            if !seen.insert(*id) {
                continue;
            }
            let Some(s) = staff.iter().find(|s| s.id == *id) else {
                let mut issue = DraftIssue::new("invalid_assignee", format!("{field}[{j}]"), true);
                issue.user_id = Some(*id);
                issues.push(issue);
                continue;
            };
            named.push(UserId(*id));
            people.push(s);
        }
        let creator_added = usize::from(creator_on_all && !seen.contains(&p.user_id.as_uuid()));
        if seen.len() + creator_added > crate::routes::milestones::MAX_ASSIGNEES {
            block(&mut issues, "too_many_assignees", &field);
        }
        if creator_on_all
            && !seen.contains(&p.user_id.as_uuid())
            && let Some(mine) = staff.iter().find(|s| s.id == p.user_id.as_uuid())
        {
            people.push(mine);
        }
        let d = dated[i];
        let views: Vec<DraftPersonView> = people
            .iter()
            .map(|s| {
                let busy = d.map_or(0, |d| busy_in(s.id, &d));
                if busy > 0 {
                    let mut issue = DraftIssue::new("person_busy", field.clone(), false);
                    issue.user_id = Some(s.id);
                    issue.name = Some(s.name.clone());
                    issue.days = Some(busy);
                    issues.push(issue);
                }
                if let (Some(ends), Some(d)) = (s.access_ends_on, d)
                    && ends < d.end
                {
                    let mut issue = DraftIssue::new("access_ends_first", field.clone(), false);
                    issue.user_id = Some(s.id);
                    issue.name = Some(s.name.clone());
                    issue.date = Some(ends);
                    issues.push(issue);
                }
                DraftPersonView {
                    user_id: s.id,
                    name: s.name.clone(),
                    role_name: s.role_name.clone(),
                    freelancer: s.freelancer,
                    access_ends_on: s.access_ends_on,
                    busy_days: busy,
                }
            })
            .collect();
        if views.is_empty() && r.kind != MilestoneKind::Delivery {
            issues.push(DraftIssue::new("nobody_on_milestone", field.clone(), false));
            if let (true, Some(d)) = (may_assign, d) {
                // Free staff first; a freelancer only when the draft names them somewhere; never
                // an Admin, nor someone whose access ends before the milestone does.
                let mut candidates: Vec<(u32, &Staff)> = staff
                    .iter()
                    .filter(|s| !s.admin)
                    .filter(|s| !s.freelancer || named_anywhere.contains(&s.id))
                    .filter(|s| s.access_ends_on.is_none_or(|e| e >= d.end))
                    .map(|s| (busy_in(s.id, &d), s))
                    .collect();
                candidates.sort_by(|a, b| {
                    (a.1.freelancer, a.0, a.1.name.to_lowercase()).cmp(&(
                        b.1.freelancer,
                        b.0,
                        b.1.name.to_lowercase(),
                    ))
                });
                for (busy, s) in candidates.into_iter().take(SUGGESTED_PEOPLE) {
                    let mut sug = DraftSuggestion::new("assign", field.clone());
                    sug.user_id = Some(s.id);
                    sug.name = Some(s.name.clone());
                    sug.days = Some(busy);
                    suggestions.push(sug);
                }
            }
        }
        plan_rows.push(DraftPlanRow {
            name: r.name.clone(),
            kind: r.kind,
            start: d.map(|d| d.start),
            end: d.map(|d| d.end),
            length_days: r.dates.length_days,
            dates_worked_out: d.is_some_and(|d| d.worked_out),
            added: r.added,
            people: views,
        });
        if let Some(d) = d {
            write_rows.push(WriteRow {
                name: r.name.clone(),
                kind: r.kind,
                start: d.start,
                end: d.end,
                named,
            });
        }
    }

    // The people picker: who may be given each milestone, and how busy they are in it (nothing
    // said when the plan is too long for the bookings to be read). Staff first, then
    // freelancers (each by name: `staff` is read in that order).
    let mut candidates: Vec<DraftCandidate> = if may_assign {
        staff
            .iter()
            .map(|s| {
                let mine = booked.get(&s.id).unwrap_or(&none);
                DraftCandidate {
                    user_id: s.id,
                    name: s.name.clone(),
                    role_name: s.role_name.clone(),
                    freelancer: s.freelancer,
                    access_ends_on: s.access_ends_on,
                    busy_days: if read_bookings {
                        dated
                            .iter()
                            .map(|d| d.map_or(0, |d| busy_in(s.id, &d)))
                            .collect()
                    } else {
                        Vec::new()
                    },
                    free_from: if read_bookings {
                        dated
                            .iter()
                            .map(|d| d.and_then(|d| plan::free_from(mine, d.start, d.end, &cal)))
                            .collect()
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    candidates.sort_by_key(|c| c.freelancer);

    // Client people.
    let mut client_views = Vec::new();
    let mut persons = Vec::new();
    if draft.client_people.is_empty() {
        issues.push(DraftIssue::new("no_client_person", "client_people", false));
    } else if !can(&me, Cap::ClientInvite, Some(future)) {
        block(&mut issues, "not_allowed", "client_people");
    }
    if draft.client_people.len() > MAX_CLIENT_PEOPLE {
        block(&mut issues, "too_many_client_people", "client_people");
    }
    let lead_role = db::invitations::client_lead_role(c).await?;
    let mut identifiers = HashSet::new();
    for (i, cp) in draft
        .client_people
        .iter()
        .take(MAX_CLIENT_PEOPLE)
        .enumerate()
    {
        let field = format!("client_people[{i}]");
        let person = ClientPerson {
            name: cp.name.clone(),
            contact: cp.contact.clone(),
            phone: cp.phone.clone(),
            role_id: cp.role_id,
            send_now: false,
        };
        let checked = match checked_person_in(workspace_domain, &person) {
            Ok(p) => p,
            Err(e) => {
                let code = code_of(&e).unwrap_or("invalid_identifier");
                let part = match code {
                    "invalid_display_name" => "name",
                    "invalid_phone" => "phone",
                    _ => "contact",
                };
                block(&mut issues, code, &format!("{field}.{part}"));
                continue;
            }
        };
        let role = checked.role.or(lead_role);
        let role_name = match role {
            None => {
                block(&mut issues, "unknown_role", &format!("{field}.role_id"));
                None
            }
            Some(role) => {
                let found: Option<(String, String)> =
                    sqlx::query_as("select name, side from app.roles where id = $1")
                        .bind(role.as_uuid())
                        .fetch_optional(&mut *c)
                        .await?;
                match found {
                    None => {
                        block(&mut issues, "unknown_role", &format!("{field}.role_id"));
                        None
                    }
                    Some((_, side)) if side != "client" => {
                        block(
                            &mut issues,
                            "role_side_mismatch",
                            &format!("{field}.role_id"),
                        );
                        None
                    }
                    Some((name, _)) => Some(name),
                }
            }
        };
        let contact = match &checked.identifier {
            domain::identifier::Identifier::Email(e) | domain::identifier::Identifier::Phone(e) => {
                e.clone()
            }
        };
        if !identifiers.insert(contact.clone()) {
            block(
                &mut issues,
                "duplicate_client_person",
                &format!("{field}.contact"),
            );
        }
        client_views.push(DraftClientView {
            name: checked.name.clone(),
            contact,
            role_id: role.map(|r: RoleId| r.as_uuid()),
            role_name,
        });
        persons.push((i, checked));
    }

    let settings = DraftSettings {
        round_limit: rounds,
        round_mode,
        feedback_send_mode: mode,
        share_by,
        qc_required,
        job_type: job,
    };
    let working_days = delivery
        .filter(|d| *d >= today)
        .map(|d| plan::working_days(today, d, &cal));
    let ready_now = !issues.iter().any(|i| i.blocking);
    let preview = DraftPreview {
        ready: ready_now,
        missing,
        company: company_view,
        name: name.clone(),
        delivery_date: delivery,
        working_days,
        template: template.as_ref().map(|t| DraftTemplateView {
            id: t.id.as_uuid(),
            name: t.name.clone(),
        }),
        settings: settings.clone(),
        plan: plan_rows,
        people: candidates,
        client_people: client_views,
        brief_note: brief_note.clone(),
        assumed,
        issues,
        suggestions,
    };
    let ready = match (ready_now, company_pick, name, delivery) {
        (true, Some(company), Some(name), Some(delivery)) => Some(Ready {
            company,
            name,
            code,
            delivery,
            template,
            rows: write_rows,
            creator_on_all,
            persons,
            settings,
            brief_note,
        }),
        _ => None,
    };
    Ok(Evaluated { preview, ready })
}

/// [`checked_person`] without the whole app state: the Workspace domain is all it reads.
fn checked_person_in(workspace_domain: &str, person: &ClientPerson) -> Result<Person, ApiError> {
    checked_person(workspace_domain, person)
}

/// The company as the draft names it: by id (any the person sees; a prospect becomes a client),
/// or by name (the one of that name the person sees, else a new one, with a warning when another
/// looks like it).
async fn company(
    c: &mut PgConnection,
    wanted: Option<&DraftCompany>,
    issues: &mut Vec<DraftIssue>,
    suggestions: &mut Vec<DraftSuggestion>,
    missing: &mut Vec<String>,
) -> Result<(Option<DraftCompanyView>, Option<CompanyPick>), ApiError> {
    let blank = |s: &Option<String>| s.as_deref().is_none_or(|s| s.trim().is_empty());
    let Some(wanted) = wanted.filter(|w| w.id.is_some() || !blank(&w.name)) else {
        missing.push("company".into());
        issues.push(DraftIssue::new("required", "company", true));
        return Ok((None, None));
    };
    if wanted.id.is_some() && !blank(&wanted.name) {
        issues.push(DraftIssue::new("company_needed", "company", true));
        return Ok((None, None));
    }
    let known = |company: &db::companies::Company, issues: &mut Vec<DraftIssue>, code: &str| {
        let mut issue = DraftIssue::new(code, "company", false);
        issue.company_id = Some(company.id);
        issue.name = Some(company.name.clone());
        issues.push(issue);
    };
    if let Some(id) = wanted.id {
        let Some((company, _)) = db::companies::get(c, id).await? else {
            issues.push(DraftIssue::new("unknown_company", "company.id", true));
            return Ok((None, None));
        };
        if !company.is_client() {
            known(&company, issues, "company_prospect");
        }
        let view = DraftCompanyView {
            id: Some(company.id),
            name: company.name.clone(),
            status: if company.is_client() {
                "client"
            } else {
                "prospect"
            }
            .into(),
        };
        return Ok((Some(view), Some(CompanyPick::Existing(company))));
    }
    let raw = wanted.name.as_deref().unwrap_or_default();
    let name = match crate::routes::companies::clean_name(raw) {
        Ok(n) => n.to_string(),
        Err(e) => {
            issues.push(DraftIssue::new(
                code_of(&e).unwrap_or("invalid_name"),
                "company.name",
                true,
            ));
            return Ok((None, None));
        }
    };
    match company_named(c, &name).await? {
        Named::One(company) => {
            let company = *company;
            known(&company, issues, "company_exists");
            if !company.is_client() {
                known(&company, issues, "company_prospect");
            }
            let view = DraftCompanyView {
                id: Some(company.id),
                name: company.name.clone(),
                status: if company.is_client() {
                    "client"
                } else {
                    "prospect"
                }
                .into(),
            };
            return Ok((Some(view), Some(CompanyPick::Existing(company))));
        }
        Named::Several(all) => {
            // Making a prospect a client cannot be undone: the person picks which.
            let mut issue = DraftIssue::new("company_ambiguous", "company", true);
            issue.name = Some(name.clone());
            issue.days = u32::try_from(all.len()).ok();
            issues.push(issue);
            for company in all {
                let mut s = DraftSuggestion::new("use_company", "company");
                s.company_id = Some(company.id);
                s.name = Some(company.name);
                s.location = company.location;
                s.website = company.website;
                suggestions.push(s);
            }
            let view = DraftCompanyView {
                id: None,
                name,
                status: "ambiguous".into(),
            };
            return Ok((Some(view), None));
        }
        Named::None => {}
    }
    for (id, other, _client) in similar_companies(c, &name).await? {
        let mut issue = DraftIssue::new("company_similar", "company.name", false);
        issue.company_id = Some(id);
        issue.name = Some(other.clone());
        issues.push(issue);
        let mut s = DraftSuggestion::new("use_company", "company");
        s.company_id = Some(id);
        s.name = Some(other);
        suggestions.push(s);
    }
    let mut ok = true;
    let mut detail = |r: Result<Option<String>, ApiError>, field: &str| match r {
        Ok(v) => v,
        Err(e) => {
            ok = false;
            issues.push(DraftIssue::new(
                code_of(&e).unwrap_or("invalid_request"),
                format!("company.{field}"),
                true,
            ));
            None
        }
    };
    let website = detail(
        crate::routes::companies::short_text(&wanted.website, "invalid_website"),
        "website",
    );
    let location = detail(
        crate::routes::companies::short_text(&wanted.location, "invalid_location"),
        "location",
    );
    let country = detail(
        crate::routes::companies::country_of(&wanted.country),
        "country",
    );
    let view = DraftCompanyView {
        id: None,
        name: name.clone(),
        status: "new".into(),
    };
    let pick = ok.then_some(CompanyPick::New(db::companies::NewCompany {
        name,
        website,
        location,
        country,
        as_client: true,
    }));
    Ok((Some(view), pick))
}

/// The side a principal's draft is judged on: the studio's only.
pub(crate) fn studio_side(p: &Principal) -> Result<(), ApiError> {
    if p.side == Side::Studio {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}
