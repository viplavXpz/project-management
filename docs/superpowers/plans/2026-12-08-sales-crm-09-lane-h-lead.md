# Sales CRM — Lane H: team board, numbers and onboarding Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** the sales lead sees at a glance how each rep's day is going and what needs her attention, can answer "which lists and reps work" with numbers, and an onboarded company becomes a portal client and project without retyping.

**Architecture:** the board and the numbers are read-only SQL over the foundation's `sales_calls`, `sales_timeline` and `sales_people`; the flag rules are pure functions with thresholds from settings. Onboarding calls the portal's existing company and project functions in one transaction.

**Tech Stack:** as the foundation.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §9.4, §9.5, §9.6, §11.

**Read before starting:** `crates/db/src/{companies,projects}.rs` (`companies::create`, `projects::insert_with_code`), `crates/api/src/routes/{companies,projects}.rs` (how a project is created today, including its code), `crates/domain/src/notify/` (how a notification kind and its wording are defined), `crates/api/src/routes/exports.rs` (CSV conventions).

## Global Constraints

- Overview rules 1–12. Besides its own files, **this lane alone** may add one notification kind in `crates/domain/src/notify/**` (and its wording), for "sales onboarded a company".
- A rep sees only their own numbers; the board and every cut by rep need `sales.numbers` / `sales.see_all`.
- All day boundaries use the rep's time zone (`RepDay.time_zone`) and the clock from `state.clock`; no `now()` in SQL for a business rule.
- Meanings, fixed here so every screen agrees:
  - **Dial** = one row in `sales_calls` with `direction = 'out'`. **Person called** = distinct person per rep per day. **Pick-up** = result `answered`. **Pick-up rate** = answered ÷ dials.
  - **Meeting booked** = a `Status` timeline entry to MS. **Discovery done** = to DC. **Onboarded** = an `Onboarded` entry. **Not going ahead** = a `Status` entry carrying `lost_reason`.
  - **Late follow-up** = `follow_up_on` before today, lane not closed.
  - **Fresh pool** = unassigned people, lane working, status UNKNOWN or FU, with a valid main phone.
- The client is **not** invited at onboarding (design §11).

## Owned files

`crates/db/migrations/0062_sales_lead.sql` (only if needed) · `crates/domain/src/sales/lead/**` · `crates/db/src/sales/lead/**` · `crates/api/src/routes/sales/lead.rs` · `crates/api/src/sales_jobs/lead.rs` · `crates/api/tests/it/sales/{board,numbers,onboard,routes_h}.rs` · `web/src/lib/sales/lead/**` · `web/src/routes/(app)/sales/{team,numbers}/**` · `web/tests/e2e/sales-team.spec.ts`

## Review Focus

1. A rep with 3 dials today and 0 answers is not flagged "pick-up far below team": the flag needs enough dials (the minimum is a setting).
2. A week that spans two months, and reps in different time zones, in the weekly cut.
3. Onboarding pressed twice, or by two people at once: one client company, one project.
4. A company name that already exists among portal clients: the dialog offers "Use the existing client" instead of making a second one.
5. The numbers page over a year of calls (150,000 rows) answers in under a second: grouped in SQL with the right indexes, never row by row in Rust.

---

### Task H1: Team board

**Files:** `crates/domain/src/sales/lead/{mod,flags,settings}.rs`, `crates/db/src/sales/lead/{mod,board}.rs`, `lead.rs` (routes), tests `board.rs`, `routes_h.rs`

**Interfaces:**
- Consumes: C3 `RepDay`, `NumberHealth`; C4 `sales_reps`, `settings`.
- Produces:
  - Setting `lead.board` → `BoardRules { pickup_ratio: f32 /*0.5*/, pickup_days: u8 /*3*/, pickup_min_dials: u32 /*60*/, late_follow_ups: u32 /*5*/, fresh_days: u8 /*5*/ }`.
  - `pub fn rep_flags(rep: &RepStats, team: &TeamStats, rules: &BoardRules) -> Vec<RepFlag>` with `enum RepFlag { PickupFarBelowTeam, BehindOnFollowUps }` (both can apply; pick-up first);
  - `GET|PUT /api/sales/settings/lead` (`sales.settings`) → `{ board: BoardRules, lost_reasons: string[] }` (writes the foundation's `LostReasons` key and `lead.board`); `pub fn alerts(pool: u32, team_daily_target: u32, parked: u32, health: &NumberHealth, rules: &BoardRules) -> Vec<Alert>` with `Alert::{ FreshLeadsLow { days_left, left }, ParkedWaiting { count }, NumberRatingDropped { rating } }`.
  - `GET /api/sales/board` (`sales.see_all`) → `{ reps: [{ rep_id, name, called_today, target, dials_today, pickup_rate_3d, team_pickup_rate_3d, meetings_week, late_follow_ups, flags: [] , away_today: bool }], alerts: [] }`.
- [ ] **Step 1: Failing unit tests** (`flags.rs`): `pickup_flag_needs_the_minimum_dials`; `pickup_flag_when_under_half_the_team_over_three_days`; `more_than_five_late_follow_ups_flags`; `both_flags_can_show`; `fresh_leads_low_when_under_five_days_of_targets` (310 left, team target 80 a day → `days_left` 3); `no_alert_when_the_pool_is_healthy`; `a_red_or_yellow_rating_alerts_and_green_does_not`.
- [ ] **Step 2: Failing API tests:** `the_board_counts_each_rep_in_their_own_day`; `people_called_counts_a_person_once_and_dials_count_every_call`; `a_rep_gets_404`; `an_away_rep_is_marked_and_not_flagged`.
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p domain sales::lead && cargo test -p api --test it sales::board` — PASS. **Commit.**

### Task H2: Numbers and CSV

**Files:** `crates/db/src/sales/lead/numbers.rs`, `crates/domain/src/sales/lead/numbers.rs`, `lead.rs`, test `numbers.rs`

**Interfaces:**
- Produces: `GET /api/sales/numbers?from&to&by=rep|list|segment|country|week&rep_id` → `{ rows: [{ key, label, dials, people_called, pickups, pickup_rate, talk_minutes, meetings, discovery_done, onboarded, not_going_ahead, per_100_people?: { pickups, meetings } }], totals, reasons: [{ reason, count }] }`. Without `sales.numbers` the caller gets only their own row whatever `by` says (`by` is forced to `week`, `rep_id` to themselves). `per_100_people` is filled for `by=list` (people in the list as the base). Range at most 400 days. `GET /api/sales/numbers.csv` with the same query (`sales.numbers`), writing an audit event `sales.numbers.exported`.
  - `pub fn week_key(day: NaiveDate) -> (i32, u32)` — ISO week, Monday start.
- [ ] **Step 1: Failing unit tests:** `week_key` across a year end (2026-12-31 → week 53; 2027-01-04 → week 1); `rate(0, 0)` is 0, not NaN.
- [ ] **Step 2: Failing API tests:** `by_rep_adds_up_to_the_totals`; `by_list_gives_per_100_people`; `by_week_groups_on_monday_weeks`; `a_rep_sees_only_their_own_numbers`; `reasons_are_counted_from_lost_reason`; `csv_has_a_header_and_one_line_per_row_and_is_audited`; `a_range_over_400_days_is_refused`; `no_sequential_scan_on_sales_calls_for_a_month_range` (`EXPLAIN`).
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::numbers` — PASS. **Commit.**

### Task H3: Onboarding into the portal

**Files:** `crates/domain/src/sales/lead/onboard.rs`, `crates/db/src/sales/lead/onboard.rs`, `lead.rs`, `crates/domain/src/notify/**` (one new kind), test `onboard.rs`

**Interfaces:**
- Consumes: `db::companies::{by_name,create}`, `db::projects::insert_with_code` (or the same path the projects route uses for a new project and its code), C4 `set_status` (CO), `timeline::add` (kind `Onboarded`), `hint_all`.
- Produces:
  - `GET /api/sales/onboard/{company_id}/check` → `{ already_onboarded: bool, project_id?, existing_clients: [{ id, name }] /* portal clients with the same name, case-insensitive */, people: [{ id, name, email, phone }] }`.
  - `POST /api/sales/onboard { company_id, project_name, contact_person_ids: [], use_client_company_id?: uuid }` → `201 { client_company_id, project_id }`; `409 { code: "already_onboarded", project_id }`. In one transaction, under a row lock on the sales company: create or reuse the client company; create the project (draft plan, generated code, no members, no invitation); set `sales_companies.client_company_id`; set CO on the chosen contacts; one `Onboarded` timeline entry per contact ("Onboarded. Project: <name>"); store the contacts' names, emails and phones on the project as a studio note "Client contacts from sales: …" so the studio can invite them; enqueue the notification "Sales onboarded <company>. Set up the project." to holders of `project.create`.
  - Allowed for the company's owner and for `sales.see_all`. The answer includes `project_id` for everyone, but the web only links to it for a caller who has `project.view` on the studio side.
- [ ] **Step 1: Failing unit tests:** `project_name_is_required_and_trimmed`; `at_least_one_contact`.
- [ ] **Step 2: Failing API tests:** `onboarding_creates_one_client_and_one_draft_project_and_links_them`; `the_contacts_become_co_with_a_timeline_entry`; `no_invitation_is_sent` (the fake email and WhatsApp senders recorded nothing to the client); `admins_and_leads_are_notified`; `a_second_press_answers_already_onboarded`; `two_at_once_make_one_project`; `an_existing_client_can_be_reused`; `another_reps_company_is_404`; `a_sales_only_rep_can_onboard_without_any_studio_capability` (the handler does not require `project.create` from the caller).
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::onboard && cargo test -p notify` — PASS. **Commit.**

### Task H4: Team, Numbers, onboarding dialog and lead settings (web)

**Files:** `web/src/lib/sales/lead/{TeamBoard,AlertList,NumbersTable,NumbersFilters,OnboardButton,OnboardDialog,LeadSettings}.svelte`, routes `team/+page`, `numbers/+page`

**Interfaces:** Consumes the endpoints above; live topic `sales_board` (refetch the board on a hint, at most once every 10 seconds). Produces the board of design §9.4 (a row per rep; the Check column says "On track" or the flag in words; clicking a rep opens `/sales/today?rep=<id>`), alerts as plain sentences ("Fresh leads will run out in about 4 days (310 left)."), the Numbers page (date range, "Cut by" select, table, Download CSV), `OnboardButton { companyId }` (shown when a person at the company is at DC or MS, or always under "⋯"; after onboarding it becomes "Onboarded · Open project" for those who may), `LeadSettings` (board thresholds, reasons for "not going ahead").

- [ ] **Step 1: Failing unit tests:** `TeamBoard.test.ts` (the Check text for no flag, each flag, both flags; an away rep shows "Away today"); `AlertList.test.ts` (the three sentences, singular and plural); `OnboardDialog.test.ts` (an existing client offers "Use the existing client"; Save disabled without a project name or a contact).
- [ ] **Step 2: Run** `npx vitest run src/lib/sales/lead` — FAIL. **Step 3: Implement** with the UI kit (`List`, `ListRow`, `Status`, `Select`, `DatePicker`). **Step 4: Run** vitest, `npm run check` — PASS.
- [ ] **Step 5: Write** `sales-team.spec.ts`: the board shows the fixture's reps and a flag; clicking a rep opens their day read-only `@integration`; the numbers table changes with "Cut by"; onboarding a company creates the project and an Admin sees the notice; a rep cannot open Team; phone width; axe clean. **Commit.**

### Done when

`cargo test -p domain sales::lead`, `cargo test -p api --test it sales::board sales::numbers sales::onboard`, `cargo test -p notify`, `npx vitest run src/lib/sales/lead`, `npm run check` pass; the spec is written; the report lists rulings.
