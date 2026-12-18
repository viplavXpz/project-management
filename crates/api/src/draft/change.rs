//! One project being set up is one draft: what the helper's model says (`super::resolve`) is a
//! **change** to the open draft, merged here by the server. A field the model leaves out stays as
//! it is, the person's own edits on the Create screen included; a part is emptied only when it is
//! named in `clear`; one milestone or one person is changed without the rest being said again.
//!
//! - **People follow their milestone.** The plan is changed as rows that hold their own people,
//!   dates and marks ([`Row`]), so adding, removing or moving one never leaves anybody on another.
//! - **The final delivery** stays, stays last and stays the delivery; its date is the draft's
//!   delivery date.
//! - **Contacts.** An email or number of a person at the client is taken only as the person typed
//!   it in the conversation. One typed on the screen stays: the model is never told it, only that
//!   there is one.
//! - **Two writers.** When the person saved the draft while the helper was working, the helper's
//!   change is made again on what they saved ([`Meanwhile`]). Where both changed the same part,
//!   the person's stays and a note says so (`changed_meanwhile`).
//! - **Marks** (`helper_fields`) name the parts the helper filled in. They move with their row, and
//!   the model repeating what is already there does not claim it.

use std::collections::BTreeSet;

use chrono::NaiveDate;
use domain::planning::MilestoneKind;
use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use super::resolve::{
    NamedDraft, NamedMilestoneChange, ResolveNote, day, find_person, kind_of, note, person,
    resolve, says_usual, typed, words,
};
use super::{
    DraftAssignment, DraftClientPerson, DraftMilestone, FINAL_DELIVERY, MAX_CLIENT_PEOPLE,
    MAX_MILESTONES, ProjectDraft, Staff, plan_of, staff, usual_of,
};

/// A draft being changed, and the parts of it the helper filled in.
#[derive(Debug, Clone, Default)]
pub struct Working {
    pub draft: ProjectDraft,
    pub marks: Vec<String>,
}

/// What the person saved while the helper worked: the draft as the helper read it, and as it is.
#[derive(Debug, Clone, Copy)]
pub struct Meanwhile<'a> {
    pub was: &'a ProjectDraft,
    pub now: &'a ProjectDraft,
}

/// What names are looked up in, as the person sees the studio.
struct Known {
    people: Vec<Staff>,
    templates: Vec<db::templates::Template>,
    /// The client roles.
    roles: Vec<(Uuid, String)>,
    /// The name of the company the draft holds by its id.
    company: Option<String>,
}

/// Make the change `named` on `base`. `said` is the person's own words in the conversation.
pub async fn apply(
    c: &mut PgConnection,
    base: &Working,
    named: &NamedDraft,
    today: NaiveDate,
    said: &str,
    meanwhile: Option<Meanwhile<'_>>,
) -> Result<(Working, Vec<ResolveNote>), sqlx::Error> {
    let company = match base.draft.company.as_ref().and_then(|x| x.id) {
        Some(id) => db::companies::get(c, id).await?.map(|(co, _)| co.name),
        None => None,
    };
    let known = Known {
        people: staff(c, today).await?,
        templates: db::templates::list(c).await?,
        roles: sqlx::query_as(
            "select id, name from app.roles where side = 'client' order by name, id",
        )
        .fetch_all(&mut *c)
        .await?,
        company,
    };
    Ok(change(&known, base, named, said, meanwhile))
}

/// One row of the plan while it is changed, with everything that goes where it goes.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    name: String,
    kind: MilestoneKind,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    length_days: Option<i32>,
    people: Vec<Uuid>,
    /// The Final delivery a plan without one gets: the evaluation adds it, the draft need not.
    added: bool,
    marked: bool,
    people_marked: bool,
}

impl Row {
    fn new(name: &str, kind: MilestoneKind) -> Self {
        Self {
            name: name.to_string(),
            kind,
            start: None,
            end: None,
            length_days: None,
            people: Vec::new(),
            added: false,
            marked: false,
            people_marked: false,
        }
    }
}

struct Plan {
    rows: Vec<Row>,
    /// The draft holds the rows itself (else they are the template's).
    own: bool,
}

fn row_mark(i: usize) -> String {
    format!("milestones[{i}]")
}
fn people_mark(i: usize) -> String {
    format!("milestones[{i}].people")
}

/// The template a draft's `template_id` means: the usual one when it names none.
fn effective(
    template_id: Option<Option<Uuid>>,
    templates: &[db::templates::Template],
) -> Option<Uuid> {
    match template_id {
        Some(id) => id,
        None => usual_of(templates).map(|t| t.id.as_uuid()),
    }
}

impl Plan {
    /// The rows of a template, and the Final delivery a plan without one gets.
    fn of_template(
        id: Option<Uuid>,
        delivery: Option<NaiveDate>,
        templates: &[db::templates::Template],
    ) -> Vec<Row> {
        let items = id
            .and_then(|id| templates.iter().find(|t| t.id.as_uuid() == id))
            .map(|t| t.items.as_slice())
            .unwrap_or_default();
        plan_of(items.iter().map(|i| (i.name.clone(), i.kind)), delivery)
            .into_iter()
            .enumerate()
            .map(|(i, (name, kind, added))| Row {
                length_days: items.get(i).and_then(|x| x.length_days),
                added,
                ..Row::new(&name, kind)
            })
            .collect()
    }

    /// The plan `draft` holds, its people and marks on their rows.
    fn load(
        draft: &ProjectDraft,
        marks: &BTreeSet<String>,
        templates: &[db::templates::Template],
    ) -> Self {
        let mut rows = match &draft.milestones {
            Some(ms) => {
                let mut rows: Vec<Row> = ms
                    .iter()
                    .map(|m| Row {
                        start: m.start,
                        end: m.end,
                        length_days: m.length_days,
                        people: m.people.clone(),
                        ..Row::new(&m.name, m.kind)
                    })
                    .collect();
                let placed = draft.assignments.iter().any(|a| a.row == rows.len());
                if (draft.delivery_date.is_some() || placed)
                    && !rows.iter().any(|r| r.kind == MilestoneKind::Delivery)
                {
                    rows.push(Row {
                        added: true,
                        ..Row::new(FINAL_DELIVERY, MilestoneKind::Delivery)
                    });
                }
                rows
            }
            None => Self::of_template(
                effective(draft.template_id, templates),
                draft.delivery_date,
                templates,
            ),
        };
        for a in &draft.assignments {
            if let Some(r) = rows.get_mut(a.row) {
                for id in &a.people {
                    if !r.people.contains(id) {
                        r.people.push(*id);
                    }
                }
            }
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.marked = marks.contains(&row_mark(i));
            r.people_marked = marks.contains(&people_mark(i));
        }
        Self {
            rows,
            own: draft.milestones.is_some(),
        }
    }

    /// Write the plan into `draft`, and its marks into `marks`.
    fn store(
        mut self,
        draft: &mut ProjectDraft,
        marks: &mut BTreeSet<String>,
        templates: &[db::templates::Template],
    ) {
        marks.retain(|m| !m.starts_with("milestones"));
        // People are kept by their row's place, so the template is named with them: the studio's
        // usual one may be another tomorrow, and their places other milestones.
        if !self.own
            && draft.template_id.is_none()
            && self.rows.iter().any(|r| !r.people.is_empty())
        {
            draft.template_id = effective(None, templates).map(Some);
        }
        if self.own {
            self.rows.retain(|r| !r.added || !r.people.is_empty());
            // The delivery is last.
            let at = self.before_delivery();
            if at < self.rows.len() {
                let mut d = self.rows.remove(at);
                // Its day is the draft's delivery date, said once: so moving that moves it.
                if draft.delivery_date.is_none() && d.end.is_some() {
                    draft.delivery_date = d.end;
                    marks.insert("delivery_date".into());
                }
                // Said as one day, it stays one day wherever it moves.
                if d.start.is_some() && d.start == d.end {
                    d.length_days = Some(1);
                }
                (d.start, d.end) = (None, None);
                self.rows.push(d);
            }
        }
        for (i, r) in self.rows.iter().enumerate() {
            if r.marked && self.own {
                marks.insert(row_mark(i));
            }
            if r.people_marked && !r.people.is_empty() {
                marks.insert(people_mark(i));
            }
        }
        if self.own {
            draft.assignments = Vec::new();
            draft.milestones = Some(
                self.rows
                    .into_iter()
                    .map(|r| DraftMilestone {
                        name: r.name,
                        kind: r.kind,
                        start: r.start,
                        end: r.end,
                        length_days: r.length_days,
                        people: r.people,
                    })
                    .collect(),
            );
        } else {
            draft.milestones = None;
            draft.assignments = self
                .rows
                .into_iter()
                .enumerate()
                .filter(|(_, r)| !r.people.is_empty())
                .map(|(row, r)| DraftAssignment {
                    row,
                    people: r.people,
                })
                .collect();
        }
    }

    /// The one row of exactly this name (any letter case).
    fn exactly(&self, name: &str) -> Option<usize> {
        only(&self.named(name))
    }

    fn named(&self, name: &str) -> Vec<usize> {
        let want = name.trim().to_lowercase();
        (0..self.rows.len())
            .filter(|i| self.rows[*i].name.trim().to_lowercase() == want)
            .collect()
    }

    /// The row `given` names: the one of that name, else the only one like it. Which is meant when
    /// two share the name is a question: said in `notes`, as an unknown one is.
    fn find(&self, given: &str, field: String, notes: &mut Vec<ResolveNote>) -> Option<usize> {
        let exact = self.named(given);
        if exact.len() > 1 {
            notes.push(note(
                "ambiguous_milestone",
                field,
                given,
                exact
                    .iter()
                    .map(|i| format!("{} (row {})", self.rows[*i].name, i + 1))
                    .collect(),
            ));
            return None;
        }
        let want = given.trim().to_lowercase();
        let like: Vec<usize> = (0..self.rows.len())
            .filter(|i| {
                let have = self.rows[*i].name.trim().to_lowercase();
                !want.is_empty()
                    && !have.is_empty()
                    && (have.contains(&want) || want.contains(&have))
            })
            .collect();
        let found = only(&exact).or_else(|| only(&like));
        if found.is_none() {
            notes.push(note(
                "unknown_milestone",
                field,
                given,
                self.rows.iter().map(|r| r.name.clone()).collect(),
            ));
        }
        found
    }

    /// Where the final delivery stands; the end of the plan without one.
    fn before_delivery(&self) -> usize {
        self.rows
            .iter()
            .position(|r| r.kind == MilestoneKind::Delivery)
            .unwrap_or(self.rows.len())
    }

    /// Other rows in place of these: people stay on the milestones of the same name, and those
    /// whose milestone is gone are said in `notes`, never dropped in silence.
    fn replace(&mut self, mut rows: Vec<Row>, people: &[Staff], notes: &mut Vec<ResolveNote>) {
        for (i, old) in self.rows.iter().enumerate() {
            if old.people.is_empty() {
                continue;
            }
            let name = old.name.trim().to_lowercase();
            let there: Vec<usize> = (0..rows.len())
                .filter(|k| rows[*k].name.trim().to_lowercase() == name)
                .collect();
            let alone = self.exactly(&old.name) == Some(i);
            match only(&there).filter(|_| alone) {
                // Given people of its own: those are who is on it.
                Some(k) if !rows[k].people.is_empty() => {}
                Some(k) => {
                    rows[k].people = old.people.clone();
                    rows[k].people_marked = old.people_marked;
                }
                None => {
                    let names = old
                        .people
                        .iter()
                        .filter_map(|id| people.iter().find(|s| s.id == *id))
                        .map(|s| s.name.clone())
                        .collect();
                    notes.push(note("people_left_out", "milestones", &old.name, names));
                }
            }
        }
        self.rows = rows;
    }
}

fn only(found: &[usize]) -> Option<usize> {
    match found {
        [one] => Some(*one),
        _ => None,
    }
}

/// The parts of a `ProjectDraft` that are lists or the plan: changed below, not field by field.
const BY_HAND: &[&str] = &[
    "template_id",
    "milestones",
    "assignments",
    "client_people",
    "helper_draft_id",
];

/// The fields a draft holds, by name.
fn fields(draft: &ProjectDraft) -> Map<String, Value> {
    match serde_json::to_value(draft) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Whether `key` is a plain field of a draft (a draft refuses fields it does not know).
fn plain_field(key: &str) -> bool {
    let mut one = Map::new();
    one.insert(key.to_string(), Value::Null);
    !BY_HAND.contains(&key) && serde_json::from_value::<ProjectDraft>(Value::Object(one)).is_ok()
}

fn kept_theirs(part: &str) -> ResolveNote {
    note("changed_meanwhile", part, part, vec![])
}

/// What was asked of the plan as a whole.
struct PlanAsked {
    /// The studio's usual template.
    usual: bool,
    /// The template's own milestones again.
    template_rows: bool,
    /// Everyone off every milestone.
    nobody: bool,
}

/// The draft while one change is made to it.
struct Changing<'a> {
    known: &'a Known,
    base: &'a Working,
    named: &'a NamedDraft,
    /// What `named` sets outright, with ids.
    set: ProjectDraft,
    said: &'a str,
    meanwhile: Option<Meanwhile<'a>>,
    draft: ProjectDraft,
    marks: BTreeSet<String>,
    notes: Vec<ResolveNote>,
}

fn change(
    known: &Known,
    base: &Working,
    named: &NamedDraft,
    said: &str,
    meanwhile: Option<Meanwhile<'_>>,
) -> (Working, Vec<ResolveNote>) {
    let mut notes = Vec::new();
    let set = resolve(named, &known.people, &known.templates, &mut notes);
    let mut w = Changing {
        known,
        base,
        named,
        set,
        said,
        meanwhile,
        draft: base.draft.clone(),
        marks: base.marks.iter().cloned().collect(),
        notes,
    };
    let (asked, no_clients) = w.fields();
    w.plan(&asked);
    w.client_people(no_clients);
    (
        Working {
            draft: w.draft,
            marks: w.marks.into_iter().collect(),
        },
        w.notes,
    )
}

impl Changing<'_> {
    /// Whether the person changed the plain field `key` while the helper worked.
    fn person_changed(&self, key: &str) -> bool {
        self.meanwhile
            .is_some_and(|m| fields(m.was).get(key) != fields(m.now).get(key))
    }

    /// The company named is the one the draft holds (picked from the list, or typed with details).
    fn same_company(&self) -> bool {
        let given = self.set.company.as_ref().and_then(|c| c.name.as_deref());
        let held = self.known.company.as_deref().or_else(|| {
            let company = self.base.draft.company.as_ref()?;
            company.name.as_deref()
        });
        matches!((given, held), (Some(a), Some(b)) if words(a) == words(b))
    }

    /// The plain fields: those emptied, then those given. What was asked of the plan as a whole,
    /// and whether the people at the client all go, is handed on.
    fn fields(&mut self) -> (PlanAsked, bool) {
        let mut asked = PlanAsked {
            usual: self.named.template.as_deref().is_some_and(says_usual),
            template_rows: false,
            nobody: false,
        };
        let mut no_clients = false;
        let mut now = fields(&self.draft);
        for (i, raw) in self.named.clear.iter().enumerate() {
            let key = raw.trim().to_lowercase().replace([' ', '-'], "_");
            match key.as_str() {
                "" => {}
                "template" | "template_id" => asked.usual = true,
                "milestones" | "plan" => asked.template_rows = true,
                "people" | "assignments" => asked.nobody = true,
                "client_people" => no_clients = true,
                key if !plain_field(key) => {
                    let n = note("unknown_field", format!("clear[{i}]"), raw, vec![]);
                    self.notes.push(n);
                }
                key if !now.contains_key(key) => {}
                key if self.person_changed(key) => self.notes.push(kept_theirs(key)),
                key => {
                    now.remove(key);
                    self.marks.remove(key);
                }
            }
        }
        for (key, value) in fields(&self.set) {
            // What is there already stays as it is, and whose it is.
            if BY_HAND.contains(&key.as_str())
                || now.get(&key) == Some(&value)
                || (key == "company" && now.contains_key("company") && self.same_company())
            {
                continue;
            }
            if self.person_changed(&key) {
                self.notes.push(kept_theirs(&key));
                continue;
            }
            now.insert(key.clone(), value);
            self.marks.insert(key);
        }
        let more = self.named.brief_note_add.as_deref().map(str::trim);
        if let Some(more) = more.filter(|t| !t.is_empty()) {
            let old = now.get("brief_note").and_then(Value::as_str);
            let old = old.unwrap_or_default().trim().to_string();
            if old.is_empty() {
                self.marks.insert("brief_note".into());
                now.insert("brief_note".into(), more.into());
            } else if !old.ends_with(more) {
                // Added to what the person wrote, the note stays theirs.
                now.insert("brief_note".into(), format!("{old}\n{more}").into());
            }
        }
        if let Ok(draft) = serde_json::from_value(Value::Object(now)) {
            self.draft = draft;
        }
        self.draft.helper_draft_id = None;
        (asked, no_clients)
    }

    /// The plan becomes the draft's own rows, and keeps saying which template they came from.
    fn own_rows(&mut self, plan: &mut Plan) {
        if !plan.own {
            plan.own = true;
            if self.draft.template_id.is_none() {
                self.draft.template_id = Some(effective(None, &self.known.templates));
            }
        }
    }

    /// Put the people named on a row, beside those on it.
    fn put_on(&mut self, row: &mut Row, given: &[String], field: &str) {
        let max = crate::routes::milestones::MAX_ASSIGNEES;
        if given.len() > max {
            let n = given.len().to_string();
            self.notes.push(note("too_many", field, &n, vec![]));
        }
        for (j, name) in given.iter().take(max).enumerate() {
            let field = format!("{field}[{j}]");
            if let Some(id) = find_person(&self.known.people, name, field, &mut self.notes)
                && !row.people.contains(&id)
            {
                row.people.push(id);
                row.people_marked = true;
            }
        }
    }

    /// Where a milestone goes: after or before the one named, never past the final delivery.
    fn place_of(&mut self, plan: &Plan, x: &NamedMilestoneChange, at: &str) -> Option<usize> {
        let place = match (&x.after, &x.before) {
            (Some(a), _) => plan.find(a, format!("{at}.after"), &mut self.notes)? + 1,
            (None, Some(b)) => plan.find(b, format!("{at}.before"), &mut self.notes)?,
            (None, None) => return None,
        };
        Some(place.min(plan.before_delivery()))
    }

    /// Dates given for the final delivery: its day is the draft's delivery date.
    fn set_delivery(&mut self, x: &NamedMilestoneChange, at: &str) {
        let given = x.end.as_deref().or(x.start.as_deref());
        let Some(d) = day(given, format!("{at}.end"), &mut self.notes) else {
            return;
        };
        if self.draft.delivery_date == Some(d) {
            return;
        }
        if self.person_changed("delivery_date") {
            self.notes.push(kept_theirs("delivery_date"));
            return;
        }
        self.draft.delivery_date = Some(d);
        self.marks.insert("delivery_date".into());
    }

    fn plan(&mut self, asked: &PlanAsked) {
        let known = self.known;
        let templates = &known.templates;
        let named = self.named;
        let mut plan = Plan::load(&self.draft, &self.marks, templates);
        let none = BTreeSet::new();
        let saved = self.meanwhile.map(|m| {
            (
                Plan::load(m.was, &none, templates),
                Plan::load(m.now, &none, templates),
                effective(m.was.template_id, templates) != effective(m.now.template_id, templates),
            )
        });
        let plan_changed_by_person = saved
            .as_ref()
            .is_some_and(|(was, now, template)| *template || was.rows != now.rows);
        // Whether the person changed this part of a milestone while the helper worked.
        type Part = (String, Option<NaiveDate>, Option<NaiveDate>);
        let theirs = |name: &str, part: fn(&Row) -> Part| {
            saved.as_ref().is_some_and(|(was, now, _)| {
                match (was.exactly(name), now.exactly(name)) {
                    (Some(a), Some(b)) => part(&was.rows[a]) != part(&now.rows[b]),
                    _ => false,
                }
            })
        };

        // The delivery moved: a day of its own on the delivery row would contradict it.
        if self.draft.delivery_date != self.base.draft.delivery_date {
            for r in &mut plan.rows {
                if r.kind == MilestoneKind::Delivery {
                    (r.start, r.end) = (None, None);
                }
            }
        }

        // The template. Naming the one the plan already comes from changes nothing: the person's
        // own rows stay (`clear: milestones` goes back to the template's).
        let listed = self.set.milestones.take().filter(|ms| !ms.is_empty());
        let template = if asked.usual {
            Some(None)
        } else {
            self.set.template_id.map(Some)
        };
        let mut restart = asked.template_rows && plan.own;
        let mut to_template = None;
        if let Some(t) = template {
            if effective(t, templates) != effective(self.draft.template_id, templates) {
                to_template = Some(t);
                restart = true;
            } else if t.is_some() && self.draft.template_id != t {
                self.draft.template_id = t;
                self.marks.insert("template_id".into());
            }
        }
        if (restart || listed.is_some()) && plan_changed_by_person {
            self.notes.push(kept_theirs("milestones"));
        } else {
            if let Some(t) = to_template {
                self.draft.template_id = t;
                if t.is_some() {
                    self.marks.insert("template_id".into());
                } else {
                    self.marks.remove("template_id");
                }
            }
            if let Some(ms) = listed {
                let kinds: Vec<bool> = named
                    .milestones
                    .iter()
                    .flatten()
                    .map(|m| m.kind.is_some())
                    .collect();
                let fresh = fields(&self.base.draft).is_empty();
                let rows = listed_rows(&plan, &ms, &kinds, fresh);
                let rows = self.one_delivery(rows, &kinds);
                if fresh {
                    plan.rows = rows;
                } else {
                    plan.replace(rows, &known.people, &mut self.notes);
                }
                plan.own = true;
            } else if restart {
                let rows = Plan::of_template(
                    effective(self.draft.template_id, templates),
                    self.draft.delivery_date,
                    templates,
                );
                plan.replace(rows, &known.people, &mut self.notes);
                plan.own = false;
            }
        }

        // People.
        if asked.nobody {
            let mut others = false;
            for r in &mut plan.rows {
                // Someone the person put on it while the helper worked stays.
                match &saved {
                    Some((was, ..)) => {
                        let before = was.exactly(&r.name).map(|i| &was.rows[i].people);
                        r.people
                            .retain(|id| before.is_none_or(|people| !people.contains(id)));
                        others |= !r.people.is_empty();
                    }
                    None => r.people.clear(),
                }
            }
            if others {
                self.notes.push(kept_theirs("milestones"));
            }
        }
        if named.assignments.len() > MAX_MILESTONES {
            let n = named.assignments.len().to_string();
            self.notes.push(note("too_many", "assignments", &n, vec![]));
        }
        for (a, x) in named.assignments.iter().take(MAX_MILESTONES).enumerate() {
            let field = format!("assignments[{a}].milestone");
            if let Some(i) = plan.find(&x.milestone, field, &mut self.notes) {
                let field = format!("assignments[{a}].people");
                self.put_on(&mut plan.rows[i], &x.people, &field);
            }
        }

        // Single milestones, in order.
        let changes = &named.milestone_changes;
        if changes.len() > MAX_MILESTONES {
            let n = changes.len().to_string();
            let n = note("too_many", "milestone_changes", &n, vec![]);
            self.notes.push(n);
        }
        for (n, x) in changes.iter().take(MAX_MILESTONES).enumerate() {
            let at = format!("milestone_changes[{n}]");
            let action = x
                .action
                .as_deref()
                .unwrap_or("change")
                .trim()
                .to_lowercase();
            // Adding one that is there is changing it (the model sending its list again, fixed).
            let there = plan.exactly(&x.milestone);
            if action == "add" && there.is_none() {
                self.add_milestone(&mut plan, x, &at);
                continue;
            }
            let field = format!("{at}.milestone");
            let Some(i) = there.or_else(|| plan.find(&x.milestone, field, &mut self.notes)) else {
                continue;
            };
            let name = plan.rows[i].name.clone();
            let delivery = plan.rows[i].kind == MilestoneKind::Delivery;
            let stays = || note("final_delivery_stays", at.clone(), &name, vec![]);
            if action == "remove" {
                if delivery {
                    self.notes.push(stays());
                } else if theirs(&name, |r| {
                    (format!("{:?} {:?}", r.kind, r.people), r.start, r.end)
                }) {
                    self.notes.push(kept_theirs(&name));
                } else {
                    self.own_rows(&mut plan);
                    plan.rows.remove(i);
                }
                continue;
            }
            // The people: added to or taken off those on it.
            self.put_on(
                &mut plan.rows[i],
                &x.add_people,
                &format!("{at}.add_people"),
            );
            for (j, given) in x.remove_people.iter().enumerate() {
                // Of those on it, when it names one of them; else anyone, so a wrong name is said.
                let on_it: Vec<Staff> = known
                    .people
                    .iter()
                    .filter(|s| plan.rows[i].people.contains(&s.id))
                    .cloned()
                    .collect();
                let id = match person(&on_it, given) {
                    Ok(Some(s)) => Some(s.id),
                    _ => {
                        let field = format!("{at}.remove_people[{j}]");
                        find_person(&known.people, given, field, &mut self.notes)
                    }
                };
                plan.rows[i].people.retain(|x| Some(*x) != id);
            }
            // Its name, kind and dates.
            let new_name = x.new_name.as_deref().map(str::trim);
            if let Some(new) = new_name.filter(|s| !s.is_empty() && *s != name) {
                self.own_rows(&mut plan);
                plan.rows[i].name = new.to_string();
                plan.rows[i].marked = true;
            }
            let kind = x.kind.as_deref().map(|k| kind_of(Some(k), &name));
            if let Some(kind) = kind.filter(|k| *k != plan.rows[i].kind) {
                if delivery || kind == MilestoneKind::Delivery {
                    self.notes.push(stays());
                } else if theirs(&name, |r| (format!("{:?}", r.kind), None, None)) {
                    self.notes.push(kept_theirs(&name));
                } else {
                    self.own_rows(&mut plan);
                    plan.rows[i].kind = kind;
                    plan.rows[i].marked = true;
                }
            }
            if delivery {
                self.set_delivery(x, &at);
            } else {
                let start = day(x.start.as_deref(), format!("{at}.start"), &mut self.notes);
                let end = day(x.end.as_deref(), format!("{at}.end"), &mut self.notes);
                let again = x.work_out_dates == Some(true);
                if start.is_none() && end.is_none() && !again {
                } else if theirs(&name, |r| (String::new(), r.start, r.end)) {
                    self.notes.push(kept_theirs(&name));
                } else {
                    self.own_rows(&mut plan);
                    let r = &mut plan.rows[i];
                    if again {
                        (r.start, r.end) = (None, None);
                    }
                    r.start = start.or(r.start);
                    r.end = end.or(r.end);
                    r.marked = true;
                }
            }
            // Its place.
            if x.after.is_none() && x.before.is_none() {
            } else if delivery {
                self.notes.push(stays());
            } else if let Some(to) = self.place_of(&plan, x, &at) {
                self.own_rows(&mut plan);
                let row = plan.rows.remove(i);
                plan.rows.insert(if to > i { to - 1 } else { to }, row);
            }
        }
        plan.store(&mut self.draft, &mut self.marks, templates);
    }

    /// A listed plan has one final delivery: the last of those said to be one, else the last whose
    /// name reads like one. The others are work like any other, and a date of its own that is not
    /// the draft's delivery date is said back, not used.
    fn one_delivery(&mut self, mut rows: Vec<Row>, kind_given: &[bool]) -> Vec<Row> {
        let said = |i: usize| kind_given.get(i).copied().unwrap_or(false);
        let found: Vec<usize> = (0..rows.len())
            .filter(|i| rows[*i].kind == MilestoneKind::Delivery)
            .collect();
        let keep = found
            .iter()
            .copied()
            .rfind(|i| said(*i))
            .or(found.last().copied());
        let Some(keep) = keep else { return rows };
        for i in found {
            if i != keep {
                rows[i].kind = MilestoneKind::Internal;
                if said(i) {
                    let n = note("final_delivery_stays", "milestones", &rows[i].name, vec![]);
                    self.notes.push(n);
                }
            }
        }
        let own = rows[keep]
            .end
            .filter(|_| self.draft.delivery_date.is_some());
        if own.is_some() && own != self.draft.delivery_date {
            let n = note(
                "final_delivery_stays",
                "milestones",
                &rows[keep].name,
                vec![],
            );
            self.notes.push(n);
        }
        rows
    }

    fn add_milestone(&mut self, plan: &mut Plan, x: &NamedMilestoneChange, at: &str) {
        let name = x.milestone.trim();
        if plan.rows.len() >= MAX_MILESTONES {
            self.notes.push(note("too_many", at, name, vec![]));
            return;
        }
        self.own_rows(plan);
        let mut kind = kind_of(x.kind.as_deref(), name);
        if kind == MilestoneKind::Delivery {
            if plan.rows.iter().any(|r| r.kind == kind && !r.added) {
                let n = note("final_delivery_stays", at, name, vec![]);
                self.notes.push(n);
                kind = MilestoneKind::Internal;
            } else {
                plan.rows.retain(|r| !r.added);
            }
        }
        let mut row = Row {
            marked: true,
            ..Row::new(name, kind)
        };
        if kind == MilestoneKind::Delivery {
            self.set_delivery(x, at);
        } else {
            row.start = day(x.start.as_deref(), format!("{at}.start"), &mut self.notes);
            row.end = day(x.end.as_deref(), format!("{at}.end"), &mut self.notes);
        }
        self.put_on(&mut row, &x.add_people, &format!("{at}.add_people"));
        let place = self.place_of(plan, x, at);
        plan.rows
            .insert(place.unwrap_or(plan.before_delivery()), row);
    }

    /// The people at the client: one named that is there is changed, another is added.
    fn client_people(&mut self, nobody: bool) {
        let mut list: Vec<(DraftClientPerson, bool)> =
            std::mem::take(&mut self.draft.client_people)
                .into_iter()
                .enumerate()
                .map(|(i, p)| (p, self.marks.contains(&format!("client_people[{i}]"))))
                .collect();
        self.marks.retain(|m| !m.starts_with("client_people"));
        // Whether the person added or changed this one while the helper worked: then they stay.
        let meanwhile = self.meanwhile;
        let theirs = |p: &DraftClientPerson| {
            meanwhile.is_some_and(|m| {
                let same = |x: &DraftClientPerson| {
                    words(&x.name) == words(&p.name) && x.contact.trim() == p.contact.trim()
                };
                !m.was.client_people.iter().any(same)
            })
        };
        if nobody {
            list.retain(|(p, _)| theirs(p));
            if !list.is_empty() {
                self.notes.push(kept_theirs("client_people"));
            }
        }
        for (i, name) in self.named.remove_client_people.iter().enumerate() {
            match client_named(&list, name) {
                Some(k) if theirs(&list[k].0) => {
                    let n = kept_theirs(&list[k].0.name);
                    self.notes.push(n);
                }
                Some(k) => {
                    list.remove(k);
                }
                None => self.notes.push(note(
                    "unknown_client_person",
                    format!("remove_client_people[{i}]"),
                    name,
                    vec![],
                )),
            }
        }
        for (i, cp) in self.named.client_people.iter().enumerate() {
            let field = format!("client_people[{i}]");
            let there = client_named(&list, &cp.name);
            if there.is_none() && list.len() >= MAX_CLIENT_PEOPLE {
                self.notes.push(note("too_many", field, &cp.name, vec![]));
                continue;
            }
            let given = cp.contact.as_deref().map(str::trim);
            let given = given.filter(|c| !c.is_empty());
            let contact = given.filter(|c| typed(c, self.said));
            if contact.is_none() && (given.is_some() || there.is_none()) {
                // One already there keeps the contact it has.
                let code = if given.is_some() {
                    "contact_not_typed"
                } else {
                    "contact_missing"
                };
                let n = note(code, format!("{field}.contact"), &cp.name, vec![]);
                self.notes.push(n);
                if there.is_none() {
                    continue;
                }
            }
            let role = cp.role.as_deref().map(str::trim);
            let role_id = role.filter(|r| !r.is_empty()).and_then(|r| {
                let roles = &self.known.roles;
                let found = roles.iter().find(|(_, n)| n.eq_ignore_ascii_case(r));
                if found.is_none() {
                    self.notes.push(note(
                        "unknown_role",
                        format!("{field}.role"),
                        r,
                        roles.iter().map(|(_, n)| n.clone()).collect(),
                    ));
                }
                found.map(|(id, _)| *id)
            });
            let Some(k) = there else {
                list.push((
                    DraftClientPerson {
                        name: cp.name.trim().to_string(),
                        contact: contact.unwrap_or_default().to_string(),
                        role_id,
                    },
                    true,
                ));
                continue;
            };
            let (p, marked) = &mut list[k];
            if let Some(c) = contact.filter(|c| *c != p.contact.trim()) {
                let of = |d: &ProjectDraft| {
                    let same = |x: &&DraftClientPerson| words(&x.name) == words(&p.name);
                    d.client_people.iter().find(same).map(|x| x.contact.clone())
                };
                if self.meanwhile.is_some_and(|m| of(m.was) != of(m.now)) {
                    self.notes.push(kept_theirs(&p.name));
                } else {
                    p.contact = c.to_string();
                    *marked = true;
                }
            }
            if role_id.is_some() && p.role_id != role_id {
                p.role_id = role_id;
                *marked = true;
            }
        }
        for (i, (_, marked)) in list.iter().enumerate() {
            if *marked {
                self.marks.insert(format!("client_people[{i}]"));
            }
        }
        self.draft.client_people = list.into_iter().map(|(p, _)| p).collect();
    }
}

/// The one person at the client `name` names: the whole name, else every word of it.
fn client_named(list: &[(DraftClientPerson, bool)], name: &str) -> Option<usize> {
    let want = words(name);
    if want.is_empty() {
        return None;
    }
    let of = |fits: &dyn Fn(&[String]) -> bool| -> Vec<usize> {
        (0..list.len())
            .filter(|i| fits(&words(&list[*i].0.name)))
            .collect()
    };
    only(&of(&|have| have == want)).or_else(|| {
        let like = of(&|have| want.iter().all(|w| have.contains(w)));
        only(&like)
    })
}

/// A listed plan's rows, after what the plan held: a milestone kept by name keeps the dates, the
/// length and the kind not said again, and the final delivery stays.
fn listed_rows(plan: &Plan, ms: &[DraftMilestone], kind_given: &[bool], fresh: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::with_capacity(ms.len());
    for (k, m) in ms.iter().enumerate() {
        let mut r = Row {
            start: m.start,
            end: m.end,
            length_days: m.length_days,
            people: m.people.clone(),
            marked: true,
            people_marked: !m.people.is_empty(),
            ..Row::new(&m.name, m.kind)
        };
        let old = plan.exactly(&m.name).map(|i| &plan.rows[i]);
        if let Some(old) = old.filter(|_| !fresh) {
            if !kind_given.get(k).copied().unwrap_or(false) {
                r.kind = old.kind;
            }
            if r.start.is_none() && r.end.is_none() {
                (r.start, r.end) = (old.start, old.end);
            }
            r.length_days = r.length_days.or(old.length_days);
            r.marked = old.marked || (r.kind, r.start, r.end) != (old.kind, old.start, old.end);
            if r.people == old.people {
                r.people_marked = old.people_marked;
            }
        }
        rows.push(r);
    }
    if !fresh && !rows.iter().any(|r| r.kind == MilestoneKind::Delivery) {
        let delivery = plan.rows.get(plan.before_delivery());
        rows.extend(delivery.cloned());
    }
    rows
}
