# Plan 2 — Projects, milestones, tasks, plans and date changes

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A lead can create a project, plan its milestones and tasks, assign artists, send the plan to the client and have it confirmed; agreed dates then lock, and move only through a client-approved date-change request. Stage, health and "whose turn" are computed, never typed in.

**Architecture:** A pure planning module in `domain` holds every rule that decides things (edit effects, health, stage, turn) so they are unit-tested without a database. New `db` modules and two migrations add the tables and **client-aware row-level security** (closing Plan 1's launch blocker 3). New `api` routes follow the Plan 1 pattern: `can()` first, `with_user` transaction, per-audience response structs, identical 404 for anything inaccessible. SvelteKit screens sit on the generated API types.

**Tech Stack:** Same as Plan 1 (Rust 2024, Axum 0.8, sqlx 0.8 runtime queries, utoipa 5, PostgreSQL 18, SvelteKit 3 / Svelte 5, Playwright). No new dependencies expected.

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md` (read §3, §4, §6, §7 "Projects home", §15 first). Plan 1 and its rulings: `docs/superpowers/plans/2026-11-28-plan-01-foundation.md`, `…-record.md`, `…-rulings.md`.

**Plan sequence (Plan 2 of 8):** 1 Foundation (done) · **2 Projects, milestones, tasks, plans, date changes** · 3 Uploads, storage, media processing, watermarks · 4 Review, comments, rounds, fixes · 5 Schedule and My work · 6 Client home/progress, final delivery, brief uploads · 7 Notifications, live updates, reminders · 8 Production hardening.

## Decisions made with the product owner (2026-11-29, binding)

- **D1 Edits after confirmation (the spec's proposal).** Moving an agreed date needs a client-approved date-change request. Adding or removing a client-facing milestone sends the plan back to Draft: the lead presses **Send plan** again and the client confirms again; dates already agreed on untouched milestones stay locked meanwhile. Internal milestones, tasks, artists and internal dates stay free.
- **D2 Stage and health are computed**, nobody sets them. The lead can only post a studio note.
- **D3 Client delays: a manual flag now.** The lead records "expected / arrived / note"; studio-only. Plan 4 will create the same record automatically.

## Decisions made while planning (ledger them as rulings; cheap to reverse)

- **D4** Dates that fall on a non-working day or holiday are **warned about, not blocked** (`warnings` in the send-plan response and shown in the editor).
- **D5** Task dates must lie inside their milestone's planned dates. A locked milestone's `planned_end` may never exceed its `agreed_date` (finish earlier is free; later needs a request).
- **D6** *Any* change to an agreed date, earlier or later, goes through a request. A request to move **earlier** is accepted only when `to_date >= planned_end` (re-plan first). Approval changes only `agreed_date`. Finishing a milestone early needs no approval.
- **D7** While a plan is **Sent** (not yet confirmed), editing client-visible content (names, order, kinds, planned dates of client-facing milestones) withdraws it back to Draft; a client confirming the stale version gets `409 plan_changed` and nothing is locked.
- **D8** Only people with `task.edit` change a task's or milestone's status in this plan; artists completing their own work arrives with My work (Plan 5, which adds the capability).
- **D9** Client companies are created and listed with `project.create` (a studio-global capability the Lead holds). Studio-note, template and delay-flag capabilities are the ones already in the catalogue (see each task).
- **D10** `round_limit` (default 3) and `feedback_send_mode` (`any_member` | `client_lead_only`, default `any_member`) are stored on the project now (set at setup, used by Plan 4).
- **D11** Assigning an artist to a milestone or task also makes them an active project member (studio assignee, no project role), which is what gives an `Assigned`-scope person access.

## Global Constraints

- Every tenant-owned row carries `studio_id uuid not null` and includes it in foreign keys and uniqueness scopes (spec §15).
- Code checks capabilities only through `domain::can()`; never role names (spec §3).
- Anything the caller cannot access returns **404 Not Found**, never 403; the only 403 is `preview_read_only` (spec §3, Plan 1).
- Responses are per-audience structs; restricted fields are **absent, not null** (spec §3). Clients never receive tasks, assignees, artist names, internal files, delay flags, or dates of internal milestones (spec §6).
- The app connects as `xp_app`; every new table has `ENABLE` and `FORCE ROW LEVEL SECURITY` and an `xp_migrator` owner policy exactly like Plan 1's tables (spec §10).
- Studio calculations use `Asia/Kolkata`; the API returns instants as RFC 3339 UTC and plain dates as `YYYY-MM-DD` (spec §15). A deadline runs to the end of the studio day in IST. Time is the injected `Clock` (passed as a parameter), never SQL `now()`.
- Client-agreed dates never change without the client's recorded approval (spec §2 anti-goal).
- Look: neutral grey dark theme, accent `#E26F26` only; periwinkle for "waiting on client"; client flows usable at 375 px; WCAG 2.2 AA; colour never the only signal; visible focus (spec §8).
- No `unwrap()`/`expect()` in non-test Rust reachable from requests; `cargo clippy --all-targets -- -D warnings` clean with and without `--features test-endpoints`.
- Runtime SQL only (no `query!` macros). Every write and its audit entry are one transaction (`db::audit::record`).
- All unit/integration tests run with `cargo test --workspace --no-fail-fast`.

## Review Focus

1. **A client reads internal planning data** (tasks, assignees, internal milestone dates, delay flags, studio staff rows) through the API or straight from the tables as `xp_app` → nothing returned; forged ids → identical 404. Tests: Task 3 `client_sees_no_tasks_assignees_flags_or_studio_members`, Task 9 `client_plan_view_has_no_internal_fields`.
2. **The lead edits or drags a locked date** (PATCH `agreed_date`, or `planned_end` beyond it, or a task beyond its milestone) → `422`, data unchanged. Tests: Task 8 `locked_dates_cannot_be_edited_directly`, `planned_end_beyond_agreed_is_refused`.
3. **Two client leads confirm at the same moment** → exactly one confirmation, agreed dates written once, the other gets `409 already_confirmed`. Test: Task 6 `concurrent_confirmations_record_one`.
4. **A plan is edited after it was sent, then the client confirms the old version** → `409 plan_changed`, nothing locked. Test: Task 9 `confirming_a_withdrawn_plan_is_refused`.
5. **"Late" at the IST day boundary** → a milestone agreed for today is on time at 23:59:59 IST and late from 00:00:00 IST the next day, whatever the server's time zone. Test: Task 1 `late_flips_at_ist_midnight`.
6. **A preview-as session tries any of the new writes** → `403 preview_read_only`. Test: Task 9 `preview_cannot_write_planning`.

---

## File structure

```
crates/domain/src/planning.rs          # pure rules: kinds, statuses, edit effects, health, stage, turn
crates/domain/src/ids.rs               # + MilestoneId, TaskId, PlanSnapshotId, DateChangeId, TemplateId
crates/db/migrations/0006_planning.sql
crates/db/migrations/0007_client_aware_rls.sql
crates/db/src/{companies.rs, templates.rs, calendar.rs, notes.rs, milestones.rs, tasks.rs, plans.rs, date_changes.rs, delay_flags.rs}
crates/db/src/projects.rs              # + create/update/archive, facts for health
crates/db/src/testing.rs               # + milestone(), task() fixtures
crates/db/tests/{planning_rls.rs, client_aware_rls.rs, plans.rs}
crates/api/src/routes/{companies.rs, templates.rs, calendar.rs, milestones.rs, tasks.rs, plans.rs, date_changes.rs, delay_flags.rs, notes.rs}
crates/api/src/routes/projects.rs      # + create/update/archive, richer list/detail
crates/api/tests/{planning_setup.rs, plan_flow.rs, date_changes.rs, planning_isolation.rs}
web/src/routes/(app)/projects/...      # list/board, new, [id] (studio + client views), plan editor
web/src/routes/(app)/admin/{clients,calendar}/...
web/tests/e2e/planning.spec.ts
```

---

### Task 1: Planning rules (pure domain code)

**Files:**
- Create: `crates/domain/src/planning.rs`; modify `crates/domain/src/lib.rs`, `crates/domain/src/ids.rs`
- Test: unit tests in `planning.rs`

**Interfaces:**
- Consumes: `domain::clock::{studio_tz, end_of_day_ist}`; the id macro already in `ids.rs`.
- Produces (exact names; later tasks import these):
  ```rust
  pub enum MilestoneKind { Review, Internal, Delivery }   // db text: 'review' | 'internal' | 'delivery'
  pub enum WorkStatus { NotStarted, InProgress, Done }    // 'not_started' | 'in_progress' | 'done'
  pub enum PlanStatus { Draft, Sent, Confirmed }
  pub enum Health { OnTrack, AtRisk, Late }
  pub enum Stage { SettingUp, InProduction, WithClient, Delivered }
  pub enum Turn { Studio, Client }
  pub struct MilestoneFacts { pub position: i32, pub kind: MilestoneKind, pub status: WorkStatus,
      pub planned_start: NaiveDate, pub planned_end: NaiveDate, pub agreed_date: Option<NaiveDate> }
  pub struct ProjectFacts<'a> { pub plan: PlanStatus, pub milestones: &'a [MilestoneFacts],
      pub pending_date_change: bool, pub awaiting_client_review: bool }
  impl MilestoneKind { pub fn client_facing(self) -> bool }          // Review | Delivery
  pub fn today_ist(now: DateTime<Utc>) -> NaiveDate
  pub fn health(f: &ProjectFacts, today: NaiveDate) -> Health
  pub fn stage(f: &ProjectFacts) -> Stage
  pub fn turn(f: &ProjectFacts) -> Turn
  pub fn delivery_date(f: &ProjectFacts) -> Option<NaiveDate>        // agreed_date, else planned_end, of the Delivery milestone
  pub enum EditEffect { Free, WithdrawsSentPlan, ReopensPlan, Refused(&'static str) }
  pub fn milestone_edit_effect(plan: PlanStatus, before: &MilestoneFacts, after: &MilestoneFacts) -> EditEffect
  pub fn structure_edit_effect(plan: PlanStatus, kind: MilestoneKind) -> EditEffect   // adding or removing a milestone of `kind`
  pub fn check_task_window(milestone: &MilestoneFacts, start: NaiveDate, end: NaiveDate) -> Result<(), &'static str>
  pub fn check_plan_ready(ms: &[MilestoneFacts]) -> Result<(), &'static str>
  pub fn is_working_day(date: NaiveDate, working_weekdays: &[Weekday], holidays: &[NaiveDate]) -> bool
  ```

Rules the code must implement (the tests below pin them):
- `health`: **Late** when a not-done milestone's due date is before `today` (due = `agreed_date` if set, else `planned_end` of a client-facing one; an internal milestone's due = `planned_end`) **and** it is client-facing; **AtRisk** when not Late and (`pending_date_change` or any not-done milestone, of any kind, has `planned_end < today`); otherwise **OnTrack**. "Before today" means `today_ist` is a later calendar day than the date.
- `stage`: Delivered if the Delivery milestone is Done; else SettingUp unless `plan == Confirmed`; else WithClient if `pending_date_change || awaiting_client_review`; else InProduction. `turn`: Client if `plan == Sent || pending_date_change || awaiting_client_review`, else Studio.
- `milestone_edit_effect` (before → after), by `plan`:
  - agreed date differs (either direction) → `Refused("date_locked")`; applies whenever `before.agreed_date` is `Some`.
  - `after.planned_end > agreed_date` when agreed → `Refused("beyond_agreed_date")`.
  - `after.planned_start > after.planned_end` → `Refused("bad_dates")`.
  - changing `kind` between client-facing and internal → as `structure_edit_effect`; changing anything to or from `Delivery` → `Refused("delivery_required")`.
  - plan `Sent` and any client-visible change (position, kind, or `planned_end` of a client-facing milestone) → `WithdrawsSentPlan`; otherwise `Free`.
- `structure_edit_effect`: kind internal → `Free`; client-facing and `Draft` → `Free`; `Sent` → `WithdrawsSentPlan`; `Confirmed` → `ReopensPlan`. (Deleting/adding a `Delivery` milestone is refused by the caller with `delivery_required`.)
- `check_plan_ready`: exactly one Delivery milestone (`"delivery_required"`), at least one milestone (`"empty_plan"`), client-facing `planned_end` non-decreasing by `position` (`"dates_out_of_order"`).
- `check_task_window`: task `start <= end` (`"bad_dates"`) and inside the milestone's `planned_start..=planned_end` (`"task_outside_milestone"`).

- [ ] **Step 1: Write the failing tests** (all in `planning.rs` `mod tests`), named and asserting:
  - `late_flips_at_ist_midnight`: agreed 2026-12-15, status NotStarted; `today_ist(2026-12-15T18:29:59Z)` (= 23:59:59 IST) → `OnTrack`; `today_ist(2026-12-15T18:30:00Z)` (= 00:00 IST on the 16th) → `Late`. Also pass the same instants converted to other zones' wall clocks and assert identical results.
  - `internal_overrun_is_at_risk_not_late`; `pending_date_change_is_at_risk`; `done_milestones_never_make_a_project_late`.
  - `stage_and_turn_table`: one assertion per row of the stage/turn rules above, including `Sent` ⇒ `SettingUp` + `Client`, and Delivered beating WithClient.
  - `edit_effect_table`: every bullet of `milestone_edit_effect` and `structure_edit_effect`, with plan = Draft/Sent/Confirmed each; moving an agreed date earlier **and** later → `date_locked`; `planned_end` one day past agreed → `beyond_agreed_date`; finishing earlier → `Free`.
  - `plan_ready_rules`, `task_window_rules`, `working_day_respects_weekdays_and_holidays` (Mon–Sat default, Sunday false, a holiday false).
- [ ] **Step 2: Run** `cargo test -p domain planning` → FAIL (module missing).
- [ ] **Step 3: Implement** `planning.rs` per the signatures above; add the five ids with the existing macro; re-export in `lib.rs`.
- [ ] **Step 4: Run** `cargo test -p domain` → PASS; `cargo clippy -p domain --all-targets -- -D warnings` clean.
- [ ] **Step 5: Commit** `feat(domain): planning rules — edit effects, health, stage, turn`.

---

### Task 2: Planning schema and row-level security for the new tables

**Files:**
- Create: `crates/db/migrations/0006_planning.sql`, `crates/db/tests/planning_rls.rs`
- Modify: `crates/db/src/testing.rs` (fixtures)

**Interfaces:**
- Consumes: Plan 1's `app.visible_project_ids()`, `app.current_studio_id()`, `app.current_user_id()`, the `owner_all` policy pattern, `StudioFixture`.
- Produces tables (every one: `studio_id`, composite FKs `(…, studio_id)`, `enable`+`force` RLS, `owner_all` policy for `xp_migrator`, `xp_app` grants listed):
  - `app.projects` + columns: `job_type text`, `round_limit int not null default 3 check (round_limit >= 0)`, `feedback_send_mode text not null default 'any_member' check (in ('any_member','client_lead_only'))`, `plan_status text not null default 'draft' check (in ('draft','sent','confirmed'))`, `delivered_at timestamptz`, `archived_at timestamptz`, `updated_at timestamptz`. `xp_app`: insert (id, studio_id, client_company_id, code, name, job_type, round_limit, feedback_send_mode, created_at, updated_at) and update (name, job_type, round_limit, feedback_send_mode, plan_status, delivered_at, archived_at, updated_at).
  - `app.milestones(id, studio_id, project_id, position int, name, kind, status, planned_start date, planned_end date, agreed_date date null, completed_at timestamptz null, created_at)`: `check (planned_start <= planned_end)`, `check (agreed_date is null or planned_end <= agreed_date)`, `check (agreed_date is null or kind <> 'internal')`, unique `(project_id, position) deferrable initially deferred`, at most one `delivery` per project (partial unique index).
  - `app.tasks(id, studio_id, milestone_id, project_id, position, name, status, planned_start, planned_end, assignee_user_id null, created_at)`; FK `(assignee_user_id, studio_id)` to users.
  - `app.milestone_assignees(milestone_id, user_id, studio_id, project_id)` primary key `(milestone_id, user_id)`.
  - `app.plan_snapshots(id, studio_id, project_id, version int, status ('sent'|'confirmed'|'withdrawn'|'superseded'), content jsonb, sent_by, sent_at, confirmed_by null, confirmed_at null)`, unique `(project_id, version)`.
  - `app.date_change_requests(id, studio_id, project_id, milestone_id, from_date, to_date, reason text not null, status ('pending'|'approved'|'declined'|'withdrawn'), requested_by, requested_at, decided_by null, decided_at null, decision_note null)`; partial unique index on `(milestone_id) where status = 'pending'`.
  - `app.client_delay_flags(id, studio_id, project_id, milestone_id null, expected_on date, arrived_on date, note text, source ('manual'|'auto'), flagged_by null, created_at)`.
  - `app.studio_notes(id, studio_id, project_id, body text check (char_length(body) <= 200), posted_by, posted_at)`; the current note is the newest row; an empty body clears it.
  - `app.milestone_templates(id, studio_id, name, created_at)` unique `(studio_id, lower(name))`; `app.template_milestones(template_id, studio_id, position, name, kind)`.
  - `app.working_calendar(studio_id primary key, working_weekdays smallint[] not null default '{1,2,3,4,5,6}', day_start time default '09:00', day_end time default '18:00')`; `app.holidays(studio_id, on_date, name, primary key (studio_id, on_date))`. A calendar row is created for the existing studio by the migration and by `seed_builtin_roles`' bootstrap path (so a new studio always has one).
- RLS (`xp_app` policies, written once for the table kinds):
  - **client-visible, project-scoped** (milestones, plan_snapshots, date_change_requests, studio_notes): `project_id in (select app.visible_project_ids())`.
  - **studio-only, project-scoped** (tasks, milestone_assignees, client_delay_flags): the same **and** `app.current_side() = 'studio'`.
  - **studio-only, studio-wide** (templates, template_milestones, working_calendar, holidays): `studio_id = current_studio_id()` and `current_side() = 'studio'`.
  - Add `app.current_side() returns text` (SECURITY DEFINER, pinned `search_path`, reads `users.side` for `app.current_user_id()`).
  - **Creating a project:** add a second, `for insert` policy on `app.projects` for `xp_app`: `studio_id = current_studio_id()` and the user's studio role has `project_scope = 'all'` (new definer function `app.can_create_projects()`; the capability itself is still checked by `can()`). The row's own visibility is evaluated before it exists, so the application inserts with a client-generated id and **no `RETURNING`**, then reads it back in a later statement.

- [ ] **Step 1: Write the failing tests** in `planning_rls.rs` (use `TestDb`, an `app_pool` as `xp_app`, fixtures for a studio, a Lead with scope `all`, an Artist assigned to P1 only, a client lead on P1, a second client on P2):
  - `lead_can_insert_a_project_without_returning`; `artist_cannot_insert_a_project`; `client_cannot_insert_a_project`; `cross_studio_insert_is_refused`.
  - `milestone_constraints_hold`: end-before-start, agreed beyond end, agreed on internal, second delivery in one project, duplicate position — each fails with a constraint error.
  - `studio_only_tables_are_invisible_to_clients`: seed a task, assignee, delay flag as owner; as the client member of P1 `select count(*)` on each returns 0 while milestones of P1 return rows and P2's return 0.
  - `artist_sees_only_assigned_project_rows`.
  - `a_second_pending_date_change_for_the_same_milestone_is_refused`.
- [ ] **Step 2: Run** `cargo test -p db --test planning_rls` → FAIL.
- [ ] **Step 3: Write** the migration and the fixtures `StudioFixture::milestone(project, position, name, kind, start, end) -> MilestoneId` and `::task(milestone, name, start, end, assignee: Option<UserId>) -> TaskId` (owner-side inserts).
- [ ] **Step 4: Run** `cargo test -p db` → PASS (all of Plan 1's db tests still pass).
- [ ] **Step 5: Commit** `feat(db): planning schema with client-aware row-level security`.

---

### Task 3: Close Plan 1's RLS gap on the existing tables

**Files:**
- Create: `crates/db/migrations/0007_client_aware_rls.sql`, `crates/db/tests/client_aware_rls.rs`

**Interfaces:**
- Consumes: Task 2's `app.current_side()`; existing policies from `0002_rls.sql`.
- Produces: tightened policies (replace, never add a looser permissive policy beside them):
  - `audit_events`: `select` only for studio-side users; `insert` for any user in the studio (clients' actions are audited).
  - `invitations`: studio users: studio-wide as today. Client users: only rows whose `project_id in visible_project_ids()` and `side = 'client'`.
  - `project_members`: client users see only client-side rows (`role_id is not null`) of their visible projects; never studio assignees. Studio users unchanged.
  - `users`: client users see themselves and the **client-side** users who are active members of a project they can see; never a studio-side user. Studio users unchanged.
  - `roles`/`role_capabilities`: unchanged (role names are not secrets).

- [ ] **Step 1: Write the failing tests** (as `xp_app` with a context user):
  - `client_sees_no_tasks_assignees_flags_or_studio_members`: a client of P1 reads `project_members` of P1 → only client rows; `users` → themselves and fellow client members only, **no artist or lead**; `audit_events` select → 0 rows while their own insert succeeds.
  - `client_invitations_limited_to_their_projects`; `studio_user_still_sees_everything_in_the_studio`; `artist_cannot_read_audit_events` is **not** asserted (artists are studio users; the application's `audit.view` check governs them): add a comment saying so.
- [ ] **Step 2: Run** `cargo test -p db --test client_aware_rls` → FAIL.
- [ ] **Step 3: Write** `0007_client_aware_rls.sql`.
- [ ] **Step 4: Run the whole suite** `cargo test --workspace --no-fail-fast` → PASS. Any Plan 1 test that reads a now-hidden row as a client is a finding: fix the *query* to the audience-correct one and note it in the ledger, never loosen the policy.
- [ ] **Step 5: Remove the "Row-level security covers projects and project members only" launch blocker** from `README.md` and `docs/superpowers/plans/2026-11-28-plan-01-foundation-record.md` (replace with a dated note that Plan 2 closed it). Commit `feat(db): client-aware row-level security on audit, invitations, members, users`.

---

### Task 4: Companies, project writes, templates, calendar, notes (db)

**Files:**
- Create: `crates/db/src/{companies.rs, templates.rs, calendar.rs, notes.rs}`; modify `crates/db/src/{lib.rs, projects.rs}`
- Test: `crates/db/tests/planning_setup.rs`

**Interfaces:**
- Produces:
  ```rust
  // companies.rs
  pub struct Company { pub id: Uuid, pub name: String }
  pub async fn list(conn) -> Result<Vec<Company>>; pub async fn create(conn, name: &str) -> Result<Company>   // unique per studio, case-insensitive: Err on duplicate
  // projects.rs additions
  pub struct NewProject<'a> { pub id: ProjectId, pub company: ClientCompanyId, pub code: &'a str, pub name: &'a str,
      pub job_type: Option<&'a str>, pub round_limit: i32, pub feedback_send_mode: &'a str, pub now: DateTime<Utc> }
  pub async fn insert(conn, p: &NewProject<'_>) -> Result<()>                 // no RETURNING (Task 2)
  pub struct ProjectPatch<'a> { pub name: Option<&'a str>, pub job_type: Option<Option<&'a str>>, pub round_limit: Option<i32>, pub feedback_send_mode: Option<&'a str> }
  pub async fn update(conn, id, patch: &ProjectPatch<'_>, now) -> Result<bool>
  pub async fn set_archived(conn, id, archived: bool, now) -> Result<bool>
  pub async fn facts(conn, id: ProjectId) -> Result<Option<(PlanStatus, Vec<MilestoneFacts>, bool /*pending_date_change*/)>>
  // templates.rs
  pub struct TemplateItem { pub name: String, pub kind: MilestoneKind }
  pub async fn list/get/create(name, items)/delete; pub async fn apply_to_project(conn, template: TemplateId, project: ProjectId, start: NaiveDate) -> Result<()>
  // calendar.rs
  pub struct Calendar { pub weekdays: Vec<Weekday>, pub day_start: NaiveTime, pub day_end: NaiveTime, pub holidays: Vec<(NaiveDate, String)> }
  pub async fn get(conn) -> Result<Calendar>; pub async fn put(conn, c: &Calendar) -> Result<()>
  // notes.rs
  pub async fn post(conn, project, body: &str, by: UserId, now) -> Result<()>; pub async fn current(conn, project) -> Result<Option<(String, DateTime<Utc>)>>
  ```
  `apply_to_project` creates milestones at consecutive positions, all dated `start..=start` (the lead edits dates next); the template must contain exactly one `delivery` item.

- [ ] **Step 1: Write the failing tests** in `planning_setup.rs`: `company_names_unique_ignoring_case`; `project_code_unique_per_studio`; `insert_then_read_back_in_one_transaction` (as a Lead via `with_user`); `update_changes_only_given_fields`; `archived_projects_stay_readable`; `template_applies_in_order_with_one_delivery`; `calendar_put_replaces_holidays_and_weekdays`; `note_clears_with_empty_body_and_caps_at_200_chars`; `facts_report_pending_date_change`.
- [ ] **Step 2: Run** `cargo test -p db --test planning_setup` → FAIL.
- [ ] **Step 3: Implement** the modules; each function takes the `with_user` connection and `now` where it stamps time.
- [ ] **Step 4: Run** `cargo test -p db` → PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(db): companies, project writes, templates, calendar, studio notes`.

---

### Task 5: Milestones, tasks and assignees (db)

**Files:**
- Create: `crates/db/src/{milestones.rs, tasks.rs}`; modify `lib.rs`
- Test: `crates/db/tests/planning_edit.rs`

**Interfaces:**
- Consumes: `domain::planning::{milestone_edit_effect, structure_edit_effect, check_task_window, EditEffect}`.
- Produces:
  ```rust
  pub struct MilestoneRow { pub id, pub project_id, pub position: i32, pub name: String, pub kind: MilestoneKind,
      pub status: WorkStatus, pub planned_start: NaiveDate, pub planned_end: NaiveDate,
      pub agreed_date: Option<NaiveDate>, pub completed_at: Option<DateTime<Utc>> }
  pub struct MilestoneClientRow { /* id, position, name, kind, status, and — only for client-facing — dates; internal ones carry no dates */ }
  pub async fn list_studio(conn, project) -> Result<Vec<MilestoneRow>>
  pub async fn list_client(conn, project) -> Result<Vec<MilestoneClientRow>>   // separate query, never selects internal dates
  pub struct MilestoneInput<'a> { pub name: &'a str, pub kind: MilestoneKind, pub planned_start: NaiveDate, pub planned_end: NaiveDate }
  pub struct MilestonePatch<'a> { /* every field Option; includes agreed_date: Option<Option<NaiveDate>> only so the rule can refuse it */ }
  pub enum EditOutcome { Applied { plan_changed_to: Option<PlanStatus> }, Refused(&'static str), NotFound }
  pub async fn create(conn, project, input, plan: PlanStatus, now) -> Result<EditOutcome>     // appends at the end
  pub async fn update(conn, id, patch, plan, now) -> Result<EditOutcome>
  pub async fn delete(conn, id, plan, now) -> Result<EditOutcome>
  pub async fn reorder(conn, project, ordered_ids: &[MilestoneId], plan, now) -> Result<EditOutcome>
  pub async fn set_status(conn, id, status: WorkStatus, now) -> Result<bool>                   // sets completed_at; Delivery done sets projects.delivered_at
  pub async fn set_assignees(conn, id, users: &[UserId]) -> Result<()>                         // D11: also upserts project_members
  // tasks.rs
  pub struct TaskRow { id, milestone_id, position, name, status, planned_start, planned_end, assignee_user_id: Option<UserId> }
  pub async fn list(conn, milestone) / create / update / delete / set_status, each returning Applied|Refused("task_outside_milestone"|"bad_dates")|NotFound
  ```
  Every mutating function applies `milestone_edit_effect`/`structure_edit_effect`/`check_task_window`; on `WithdrawsSentPlan` it marks the sent snapshot `withdrawn` and sets `projects.plan_status = 'draft'`; on `ReopensPlan` it sets `plan_status = 'draft'` (agreed dates untouched). A split milestone (≥1 task) derives `Done` only when all tasks are done: `set_status` on such a milestone is refused with `has_tasks`.

- [ ] **Step 1: Write the failing tests** (`planning_edit.rs`, drive through `with_user` as a Lead):
  - `draft_plan_edits_are_free`; `locked_dates_cannot_be_edited_directly` (agreed moved earlier and later → `Refused("date_locked")`, row unchanged); `planned_end_beyond_agreed_is_refused`; `finishing_early_is_allowed`.
  - `editing_while_sent_withdraws_to_draft` (snapshot becomes `withdrawn`); `internal_edit_while_sent_does_not_withdraw`.
  - `adding_a_review_milestone_to_a_confirmed_plan_reopens_it_and_keeps_other_agreed_dates`; `removing_the_delivery_milestone_is_refused`.
  - `task_outside_milestone_is_refused`; `milestone_with_tasks_cannot_be_set_done_directly`; `milestone_done_when_all_tasks_done` (via `tasks::set_status`).
  - `assigning_an_artist_makes_them_a_project_member`; `unassigned_artist_loses_nothing_but_keeps_membership` (membership is not removed automatically).
  - `client_milestone_rows_carry_no_internal_dates`.
- [ ] **Step 2: Run** `cargo test -p db --test planning_edit` → FAIL.
- [ ] **Step 3: Implement** both modules. The unique `(project_id, position)` is deferred, so `reorder` rewrites positions in one statement.
- [ ] **Step 4: Run** `cargo test -p db` → PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(db): milestones, tasks and assignees with locked-date rules`.

---

### Task 6: Plan send/confirm, date changes, delay flags (db)

**Files:**
- Create: `crates/db/src/{plans.rs, date_changes.rs, delay_flags.rs}`; modify `lib.rs`
- Test: `crates/db/tests/plans.rs`

**Interfaces:**
- Produces:
  ```rust
  // plans.rs
  pub struct PlanContentMilestone { pub name: String, pub kind: MilestoneKind, pub position: i32, pub status: WorkStatus,
      pub start: Option<NaiveDate>, pub due: Option<NaiveDate> }   // dates present only for client-facing
  pub struct SnapshotRow { pub id, pub version: i32, pub status: String, pub milestones: Vec<PlanContentMilestone>,
      pub sent_at: DateTime<Utc>, pub confirmed_at: Option<DateTime<Utc>>, pub confirmed_by: Option<UserId> /* studio-only fields stripped in the client query */ }
  pub enum SendOutcome { Sent { snapshot: SnapshotId, version: i32 }, Refused(&'static str) }   // plan_incomplete codes from check_plan_ready, or "no_client_lead"
  pub async fn send(conn, project, by: UserId, now) -> Result<SendOutcome>        // supersedes an earlier sent snapshot; sets plan_status 'sent'
  pub enum ConfirmOutcome { Confirmed { locked: Vec<MilestoneId> }, AlreadyConfirmed, PlanChanged, NotSent }
  pub async fn confirm(conn, project, version: i32, by: UserId, now) -> Result<ConfirmOutcome>
  pub async fn current_for_studio(conn, project) / current_for_client(conn, project) -> Result<Option<SnapshotRow>>
  // date_changes.rs
  pub struct RequestInput { pub milestone: MilestoneId, pub to_date: NaiveDate, pub reason: String }
  pub enum RequestOutcome { Created(DateChangeId), Refused(&'static str) }   // not_agreed, same_date, earlier_than_planned_end, request_pending
  pub async fn request(conn, project, input, by, now) -> Result<RequestOutcome>
  pub enum DecideOutcome { Approved, Declined, AlreadyDecided, NotFound }
  pub async fn decide(conn, id, approve: bool, note: Option<&str>, by, now) -> Result<DecideOutcome>
  pub async fn withdraw(conn, id, by, now) -> Result<bool>; pub async fn list(conn, project) -> Result<Vec<DateChangeRow>>
  // delay_flags.rs
  pub async fn create(conn, project, milestone: Option<MilestoneId>, expected_on, arrived_on, note: &str, by, now) -> Result<DelayFlagId>
  pub async fn list(conn, project) -> Result<Vec<DelayFlagRow>>      // DelayFlagRow has days_late: i64 = arrived_on - expected_on
  ```
  `send` snapshots the client-facing view (D7's stale-version check compares `version`). `confirm` locks `FOR UPDATE` on the project row first; it sets `agreed_date = planned_end` for every client-facing milestone whose `agreed_date` is null, marks the snapshot `confirmed`, and sets `plan_status = 'confirmed'`. Every function writes its audit entry (`plan.sent`, `plan.confirmed`, `date_change.requested|approved|declined|withdrawn`, `delay_flag.created`).

- [ ] **Step 1: Write the failing tests** (`plans.rs`):
  - `send_refuses_incomplete_plans` (no delivery milestone → `delivery_required`; dates out of order → `dates_out_of_order`); `send_refuses_without_a_client_lead`; `resending_supersedes_the_earlier_snapshot`.
  - `confirm_locks_client_facing_dates_only`; `confirm_keeps_already_agreed_dates_after_reopening`; `confirming_a_stale_version_is_plan_changed`; `confirm_when_not_sent_is_not_sent`; `concurrent_confirmations_record_one` (two tasks race on the same version: exactly one `Confirmed`, the other `AlreadyConfirmed`, one audit entry, `agreed_date` written once).
  - `date_change_request_rules` (not agreed, same date, earlier than `planned_end`, second pending → each refused with its code); `approve_changes_only_agreed_date_and_clears_pending`; `decline_leaves_dates`; `double_decide_is_already_decided`; `concurrent_decisions_one_wins`.
  - `delay_flag_days_late_is_arrived_minus_expected`; `client_snapshot_has_no_confirmed_by_or_internal_dates`.
- [ ] **Step 2: Run** `cargo test -p db --test plans` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p db` → PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(db): plan send/confirm, date-change requests, client delay flags`.

---

### Task 7: API — companies, project writes, templates, calendar, enriched project reads

**Files:**
- Create: `crates/api/src/routes/{companies.rs, templates.rs, calendar.rs}`; modify `routes/projects.rs`, `routes/mod.rs`, `lib.rs`, `openapi.rs`
- Test: `crates/api/tests/planning_setup.rs`

**Interfaces:**
- Consumes: Tasks 1, 4; `scope::load_in_project`, `Authed`, `ApiError`.
- Produces (all JSON; errors per Global Constraints; each write audited; each router registers its `Doc` in `openapi.rs`):

| Method and path | Capability (checked in code) | Notes |
|---|---|---|
| `GET /api/companies`, `POST /api/companies {name}` | `project.create` (global) | studio users only |
| `POST /api/projects {company_id, code, name, job_type?, round_limit?, feedback_send_mode?, template_id?}` | `project.create` | id minted in Rust; `201 {id}`; `409 code_taken` |
| `PATCH /api/projects/{id}` | `project.edit` | partial |
| `POST /api/projects/{id}/archive`, `/unarchive` | `project.archive` | |
| `GET/POST/DELETE /api/templates…`, `POST /api/projects/{id}/templates/{tid}/apply` | `project.create` / `milestone.edit` | |
| `GET/PUT /api/admin/calendar` | `settings.manage` | |
| `GET /api/projects`, `GET /api/projects/{id}` | `project.view` | **adds** per audience: `stage`, `health`, `turn`, `delivery_date`, `round_limit`, `rounds_used: 0` (Plan 4 fills it), `plan_status`, `studio_note`; studio shape adds `code`, `client_company_name`, `job_type`, `counters` on the list |

  Studio list response also returns `counters: { waiting_on_client, at_risk, late, due_this_week }` (due this week = delivery date within the current IST Mon–Sun week). Health/stage/turn come from `db::projects::facts` + `domain::planning`, with today from the injected clock.

- [ ] **Step 1: Write the failing tests** (`planning_setup.rs`, using `harness`/`session_for`): `lead_creates_project_from_template`; `artist_cannot_create_project_404`; `client_cannot_call_company_or_template_routes_404`; `duplicate_code_is_409_code_taken`; `list_counters_match_projects`; `studio_and_client_project_detail_shapes_differ` (client body has none of `code`, `client_company_name`, `job_type`, `counters`); `archived_project_hidden_by_default_but_readable`; `calendar_round_trip_requires_settings_manage`; `every_write_is_audited`.
- [ ] **Step 2: Run** `cargo test -p api --test planning_setup` → FAIL.
- [ ] **Step 3: Implement** the routes.
- [ ] **Step 4: Run** `cargo test -p api` → PASS; clippy clean (both feature settings).
- [ ] **Step 5: Commit** `feat(api): project setup, companies, templates, calendar, computed stage and health`.

---

### Task 8: API — milestones, tasks, assignees

**Files:**
- Create: `crates/api/src/routes/{milestones.rs, tasks.rs}`
- Test: `crates/api/tests/plan_flow.rs` (first half)

**Interfaces:**
- Produces:

| Method and path | Capability | Notes |
|---|---|---|
| `GET /api/projects/{id}/milestones` | `project.view` | studio: full rows, tasks nested, assignee names only with `people.view_artist_names`; client: `MilestoneClient` (name, kind, status, dates for client-facing only), **no tasks** |
| `POST /api/projects/{id}/milestones`, `PATCH`/`DELETE /api/projects/{id}/milestones/{mid}`, `POST …/milestones/reorder {ids}` | `milestone.edit` | `422` with the rule's code on refusal; response includes `plan_status` after the edit so the editor can show "plan withdrawn" |
| `PUT /api/projects/{id}/milestones/{mid}/assignees {user_ids}` | `task.assign` | users must be active studio users |
| `PUT /api/projects/{id}/milestones/{mid}/status {status}` | `task.edit` | |
| `POST/PATCH/DELETE /api/projects/{id}/milestones/{mid}/tasks[/{tid}]`, `PUT …/tasks/{tid}/status` | `task.edit` (assignee field also needs `task.assign`) | |

- [ ] **Step 1: Write the failing tests:** `locked_dates_cannot_be_edited_directly` (PATCH `agreed_date` → 422 `date_locked`, GET unchanged); `planned_end_beyond_agreed_is_refused`; `editing_a_sent_plan_reports_plan_status_draft`; `artist_sees_tasks_of_assigned_project_only`; `client_milestone_list_has_no_tasks_or_internal_dates`; `assignee_names_hidden_without_view_artist_names`; `forged_milestone_id_from_another_project_is_404`; `lead_without_task_assign_cannot_set_assignee_403_is_404`.
- [ ] **Step 2: Run** `cargo test -p api --test plan_flow` → FAIL.
- [ ] **Step 3: Implement.** Reuse `load_in_project` for the project then verify the milestone belongs to it (404 otherwise).
- [ ] **Step 4: Run** `cargo test -p api` → PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(api): milestone, task and assignee routes`.

---

### Task 9: API — plan send/confirm, date changes, delay flags, studio note

**Files:**
- Create: `crates/api/src/routes/{plans.rs, date_changes.rs, delay_flags.rs, notes.rs}`
- Test: `crates/api/tests/plan_flow.rs` (second half), `crates/api/tests/planning_isolation.rs`, `crates/api/tests/date_changes.rs`

**Interfaces:**
- Produces:

| Method and path | Capability | Notes |
|---|---|---|
| `POST /api/projects/{id}/plan/send` | `plan.send` | `200 {version, warnings:[{milestone_id,date,reason}]}` (D4); `422` with the readiness code |
| `GET /api/projects/{id}/plan` | `project.view` | studio: snapshot + draft diff flag; client: `PlanClient` (milestones by name/kind/status, dates only for client-facing, `version`, `status`) |
| `POST /api/projects/{id}/plan/confirm {version}` | `plan.confirm` | `409 plan_changed | already_confirmed | not_sent` |
| `POST /api/projects/{id}/date-changes {milestone_id,to_date,reason}` | `date_change.request` | `422`/`409` with the db code |
| `GET /api/projects/{id}/date-changes` | `project.view` | client rows omit `requested_by` name |
| `POST /api/date-changes/{id}/decide {approve, note?}` | `date_change.decide` | project resolved from the request; `409 already_decided` |
| `POST /api/date-changes/{id}/withdraw` | `date_change.request` | |
| `POST/GET /api/projects/{id}/delay-flags` | `date_change.request` to create / `delay_flag.view` to read | studio only |
| `PUT /api/projects/{id}/note {body}` | `studio_note.post` | |

  Preview sessions get `403 preview_read_only` on every write through the existing middleware; nothing new is needed beyond tests.

- [ ] **Step 1: Write the failing tests:** `send_then_client_confirm_locks_dates` (full path with a client lead session; milestone `agreed_date` visible to client afterwards); `confirming_a_withdrawn_plan_is_refused` (send, lead edits a client-facing date, client confirms old version → 409 `plan_changed`, no `agreed_date`); `client_plan_view_has_no_internal_fields` (JSON key scan: no `assignee`, `task`, `confirmed_by`, no dates on internal milestones); `reviewer_without_plan_confirm_gets_404`; `uninvited_same_company_client_gets_404_for_plan` (identical body to an unknown id); `date_change_flow_end_to_end` (request → project health `at_risk`, turn `client` → approve → agreed date moved, health recomputed); `decline_keeps_date`; `client_cannot_request_date_change_404`; `delay_flag_visible_to_studio_only`; `preview_cannot_write_planning` (start a preview as a Lead, attempt send/confirm/note/date-change → 403 `preview_read_only`, no rows written); `new_writes_appear_in_the_audit_log`.
- [ ] **Step 2: Run** `cargo test -p api --test plan_flow --test planning_isolation --test date_changes` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace --no-fail-fast` → PASS; clippy clean with and without `--features test-endpoints`; `cargo run -p api --bin openapi` regenerates the contract; `cd web && npm run gen:api && npm run check` has no errors.
- [ ] **Step 5: Commit** `feat(api): plan send/confirm, date changes, delay flags, studio note` (include the regenerated `openapi.json` and `schema.d.ts`).

---

### Task 10: Web — studio projects home and new project

**Files:**
- Create/modify under `web/src/routes/(app)/projects/` (`+page.server.ts`, `+page.svelte`, `new/+page.server.ts`, `new/+page.svelte`) and `web/src/lib/components/{ProgressLine.svelte, HealthBadge.svelte, TurnBadge.svelte}`
- Test: `web/tests/e2e/planning.spec.ts` (first journeys)

**Interfaces:**
- Consumes: the Task 7 endpoints through `web/src/lib/api/client.ts` and generated types.
- Produces: spec §7 "Projects home": a **list** by default (one row: name and code, mini progress line, whose turn with Studio / Client, rounds `0 of N`, delivery date, health); counters at the top ("2 waiting on client", "1 at risk", "1 late", "3 due this week") filter the list; a **board** switch with columns Setting up → In production → With client → Delivered; "New project" form (company picker with inline "Add a client company", code, name, job type, template choice, round limit, who may send feedback). Badges use colour **and** a text label. Submit buttons stay disabled until hydrated (Plan 1 finding).

- [ ] **Step 1: Write the failing browser tests:** `lead_creates_a_project_from_a_template` (sign in as the seeded Admin, create company "Kestrel Films" is already seeded: choose it, create; land on the new project); `counter_filters_the_list`; `board_switch_groups_by_stage`; `projects_home_usable_at_375px` (no horizontal scroll at width 375).
- [ ] **Step 2: Run** `cd web && npx playwright test planning.spec.ts` → FAIL.
- [ ] **Step 3: Implement** the screens; extend `/api/test/seed` (feature-gated) with a lead, an artist, a template "3D product video", and two projects at different stages.
- [ ] **Step 4: Run** `npm run check` → 0 errors; the new tests PASS; the Plan 1 browser tests still PASS.
- [ ] **Step 5: Commit** `feat(web): projects home with counters, board and new project`.

---

### Task 11: Web — project setup: plan editor, assignments, plan send, date changes, flags, note

**Files:**
- Create/modify under `web/src/routes/(app)/projects/[id]/` (`+page.server.ts`, `+page.svelte`, `MilestoneEditor.svelte`, `TaskList.svelte`, `DateChangePanel.svelte`, `DelayFlags.svelte`, `StudioNote.svelte`)
- Test: `web/tests/e2e/planning.spec.ts`

**Interfaces:**
- Produces (studio view of `/projects/[id]`): a milestone table (name, kind, assigned artists, planned dates, agreed date shown as a ◆ and **disabled** with a lock icon and the text "Locked: ask the client to move it"), add/remove/reorder, split-into-tasks rows with per-task artist and dates, **Send plan to client** (shows `warnings`, and a banner "Plan changed since it was sent — send again" when withdrawn), a date-change panel (raise request with reason; shows pending/decided history), the client-delay flag form and list, the one-line studio note. Dates are `<input type="date">`; all times shown with `Intl` in the viewer's zone, plain dates verbatim.

- [ ] **Step 1: Write the failing browser tests:** `lead_builds_a_plan_assigns_and_sends_it` (add milestones including one Delivery, assign the seeded artist, send; the status chip reads "Sent — waiting for client"); `locked_date_input_is_disabled_after_confirmation` (seed helper confirms via API; the agreed date field is disabled and the request form is offered instead); `editing_after_send_shows_the_withdrawn_banner`; `lead_raises_a_date_change_request`; `studio_note_saves_and_clears`; `artist_sees_the_project_read_only` (no add/remove controls).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4:** `npm run check` 0 errors; PASS. 
- [ ] **Step 5: Commit** `feat(web): project plan editor, assignments, plan send, date changes, delay flags`.

---

### Task 12: Web — client project page and admin screens

**Files:**
- Create/modify: client branch of `web/src/routes/(app)/projects/[id]/+page.svelte` (shared route, per-audience component `ClientProject.svelte`), `web/src/routes/(app)/admin/clients/…`, `web/src/routes/(app)/admin/calendar/…`
- Test: `web/tests/e2e/planning.spec.ts`

**Interfaces:**
- Produces: **Client project page** (spec §6, the part Plan 2 can feed): status chip with delivery date, the progress line of **every milestone by name and status** (current one marked, no artist names), the orange **"Your action"** box when the plan awaits confirmation (button **Confirm plan** shows the dates being agreed) or a date-change request awaits (**Approve / Decline** with the reason and old → new date), the studio note. The remaining parts of §6 (next review, latest version, rounds) arrive with Plans 4 and 6. **Admin → Clients** (list and add companies) and **Admin → Calendar** (working weekdays, hours, holiday list); both Admin/`settings.manage`-gated with the Plan 1 admin layout.

- [ ] **Step 1: Write the failing browser tests:** `client_confirms_the_plan_on_a_phone` (viewport 375×812; seeded sent plan; tap Confirm; the "Your action" box disappears and dates show as agreed); `client_declines_a_date_change_with_the_old_date_standing`; `client_never_sees_artist_names_or_tasks` (page text scan); `uninvited_client_gets_the_not_found_page`; `admin_edits_the_calendar_and_adds_a_holiday`; `admin_adds_a_client_company`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4:** PASS, `npm run check` 0 errors, axe-style check: every interactive control reachable by keyboard in the confirm flow (assert with `page.keyboard`).
- [ ] **Step 5: Commit** `feat(web): client plan confirmation and date-change decisions; admin clients and calendar`.

---

### Task 13: Whole-plan verification and records

**Files:**
- Modify: `README.md`, `docs/superpowers/plans/2026-11-28-plan-01-foundation-record.md` (cross-reference), create `docs/superpowers/plans/2026-11-29-plan-02-record.md`
- Test: full suites; Docker stack check

- [ ] **Step 1: Run** `cargo test --workspace --no-fail-fast`, clippy (both feature settings), `cd web && npm run check && npx playwright test`; all PASS, counts recorded.
- [ ] **Step 2: Docker:** `docker compose -f deploy/docker-compose.yml --env-file <temp env> build`, `up -d`, run migrate + bootstrap, `curl -k https://localhost/api/openapi.json` shows the new paths; stop the stack. Use a throwaway env file outside the repo.
- [ ] **Step 3: Write** the Plan 2 record (decisions D1–D11, findings, anything deferred, what is still unverified), update the README feature list and launch blockers (Plan 2 closed the RLS gap; the other two remain).
- [ ] **Step 4: Commit** `docs: Plan 2 record and README`.

---

## Self-review (done while writing)

- **Spec coverage:** §4 milestones/tasks/templates/plan/agreed dates/date changes/delay flags/health (Tasks 1, 4–9, 11, 12); §6 progress line, status, delivery date, your-action, studio note (Task 12; the rest is explicitly Plans 4/6); §7 Projects home list/board/counters (Task 10); §15 IST, working calendar admin-editable and "never silently move agreed dates" (Tasks 1, 4, 7, 12); §3 "data removed, not hidden" (Tasks 2, 3, 5, 9); client-aware RLS (Task 3). **Deferred on purpose:** Artist schedule view and drag-planning (Plan 5), My work and artists completing work (Plan 5), notifications for plan/date events (Plan 7: Plan 2 only audits), versions/rounds (Plan 4).
- **Type consistency:** `MilestoneKind`, `WorkStatus`, `PlanStatus`, `MilestoneFacts`, `EditEffect` defined in Task 1 are used with those names in Tasks 4–6; error codes (`date_locked`, `beyond_agreed_date`, `bad_dates`, `delivery_required`, `task_outside_milestone`, `plan_changed`, `already_confirmed`, `not_sent`, `already_decided`, `request_pending`, `code_taken`, `no_client_lead`, `dates_out_of_order`, `empty_plan`, `has_tasks`) are the same strings in domain, db and API tasks.
- **Open implementation risk to watch:** Task 2's insert-without-RETURNING under forced RLS, and Task 3 tightening policies that Plan 1 queries may rely on; both have a test that fails first and the whole suite as the gate.
