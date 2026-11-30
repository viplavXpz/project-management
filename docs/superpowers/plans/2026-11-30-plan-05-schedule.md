# Plan 5: the schedule, dragging within the date rules, overbooking, and My work

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan slice by slice. Steps use checkbox (`- [ ]`) syntax for tracking. The plan is built as **vertical slices**: one agent builds one slice end to end (domain, db, API, web, tests) on a **long-lived lane** worktree. Slices merge into `plan-05-schedule` in the order of the merge table. The model for each slice is named in its heading (Opus for rules, concurrency and performance work; Sonnet for screens and routine work). **Plan 5 runs in parallel with Plan 4.** The two plans share no source file except the append-only registration files listed under "Living next to Plan 4".

**Goal:** The 3D lead plans the studio's work on one **timeline**. Milestones and tasks are bars across days. The lead switches between **by person** (one row per artist, the spec's artist schedule) and **by project**. A bar is dragged to move its dates, its ends are dragged to resize it, and it is dragged to another person to reassign it. Every drag has a **keyboard and single-pointer alternative** (a Change dialog with date fields, one-day steps and a person picker). Internal dates move freely. A client-agreed date (◆) can never be dragged past. Instead the app offers **"Ask the client"**, which raises a date-change request, or **"They already agreed: record it"**, which uses Plan 3B's record-on-behalf with its required note and moves the bar in the same transaction. When one person's assignments overlap on working days, the row is **highlighted as double-booked**. That is a warning and never a block. Non-working days and holidays come from the studio calendar, and every date is an IST calendar date. Artists (and everyone in the studio) get **My work**: their own open milestones and tasks, grouped Overdue → Today → This week → Later. Once Plan 4 has merged, the client fixes assigned to them join that list. The schedule stays fast for a studio-wide year with many projects. On phones it becomes a list.

**Architecture:**
- **Pure rules** live in two new modules:
  - `domain::schedule`: spans, the window rules, working-day counts, overbooking (a sweep per person over working days), and what a change does (shift with tasks, resize, a task growing its milestone, crossing an agreed date, consents).
  - `domain::my_work`: grouping by due day in IST.
- `domain::planning` is **not edited**. Plan 4 changes it; Plan 5 only calls `milestone_edit_effect`, `check_task_window`, `is_working_day` and `today_ist`.
- **One migration, 0024**, holds GiST indexes on the milestone and task date ranges, plus (from S4) the grant of the new My work status capability to the built-in Artist and Freelancer roles. Fixes after the gate use **0025**.
- **db:**
  - `db::schedule` (the read window) and `db::schedule_change` (the one write path) reuse the crate-private planning helpers: `lock_project`, `apply_effect`, `ensure_member`, `release_if_unassigned`, `date_changes::request` and `date_changes::record_agreed_change`.
  - `milestones.rs`, `tasks.rs` and `date_changes.rs` are **not edited**, because Plan 4 edits them.
- **API:**
  - `GET /api/schedule?from&to` is read-only, `schedule.view_all`, one read-only transaction.
  - `POST /api/projects/{id}/schedule/change` is the single write behind every drag, keyboard change and tray drop.
  - `GET /api/me/work` and `PUT /api/me/work/{tasks|milestones}/{id}/status` serve My work.
- **SvelteKit:**
  - `/schedule` is a windowed, virtualised timeline: rows virtualised vertically, bars clipped to the visible dates, at most about 1,500 bar elements in the DOM. It has a pointer drag state machine that is unit-tested as a pure reducer, a Change dialog (the keyboard alternative), a crossing dialog that reuses `recordDecision()`, and a list view for phones and screen readers.
  - `/my-work` is a phone-first list.
- **Live updates** are Plan 7's job. Until then the schedule refetches after every write, on window focus, and every 60 s while visible.

**Tech stack additions:** none. No timeline or virtualisation library: the grid is plain Svelte 5 with absolutely positioned bars, so the drag code and the WCAG behaviour stay ours and testable.

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`:
- §2: the goals "sees double-booking before it happens" and "client-agreed dates never change without approval".
- §3: roles and capabilities.
- §4: the plan and agreed dates, tasks, reassigning freely.
- §7: the artist schedule and My work.
- §8: accessibility, and planning views designed for 1280 px and up.
- §15: IST and the working calendar.

The gate's record task (G4) amends §7 with a dated "Changed (Plan 5)" note. Until then **this plan is the authority where they disagree**.

**Background reading:**
- Format and quality bar: Plan 3 (`2026-11-30-plan-03-media.md`) and Plan 3B (`2026-11-30-plan-03b-client-decisions.md`).
- What Plan 3B requires of Plan 5: `2026-11-30-future-plans-notes.md` §"Plan 5".
- Plan 4 (`../xperienz-plan04/docs/superpowers/plans/2026-11-30-plan-04-review.md` on `plan-04-review`): its File structure (what Plan 5 must not touch) and its "Contracts for later plans" (`GET /api/me/fixes` for S5).
- Lane and test conventions: `.superpowers/sdd/plan-03b-client-decisions/agent-brief.md`. Task 0 copies it into Plan 5's brief, with Plan 5's lanes, ports and migration numbers.
- The Plan 2 review lessons: `.superpowers/sdd/review-2026-11-30/REPORT-v2.md`. The bugs found most often were a missing project lock, a rule enforced on one path only, actions shown that the API refuses, and saves that silently drop.

**Plan sequence:** 1 Foundation · 2 Projects and plans · 3 Media · 3B Client decisions recorded by the studio · 4 Review (parallel) · **5 Schedule and My work** · 6 Client home/progress · 7 Notifications, live updates, reminders · 8 Production hardening.

---

## Owner decisions (30 Nov 2026), binding

- **The schedule** is a timeline of milestones and tasks across dates. It switches between "by project" and "by person (artist)". Artists also get a **"My work"** list.
- **Dragging follows the same rules as editing:**
  - internal dates move freely;
  - agreed client dates cannot be dragged past. Instead the app offers **"ask the client"** (a date-change request) or **"record the client's agreement"** (Plan 3B's record-on-behalf, with a required note).
- **A keyboard alternative for every drag** (WCAG 2.5.7). The ↑/↓ and date-field pattern of the project page (`MilestoneCard.svelte`, `TaskRow.svelte`) is the model.
- **Overbooking** is highlighted per person when assignments overlap. It **warns and never blocks**.
- **Working days and holidays** come from the studio calendar. **Dates are IST.**
- **Parallel with Plan 4:**
  - File sets stay disjoint from Plan 4, which owns review, comments, rounds and approvals, and the project page's review surfaces.
  - Migrations are **0024**, with a fix number of **0025**. Plan 4 has 0022/0023; `main` and `plan-03b-client-decisions` end at 0021, and `plan-04-review` holds only its plan document so far.
- **Workflow:**
  - about 3–5 vertical slices, each built end to end by one agent, with the model named;
  - long-lived lanes, each with its own Docker test database and `E2E_PORT_OFFSET`. **Never `git stash`.**
  - **Lighter gate:** one verification run, then 3 reviewers (security, correctness, product) and one browser QA pass, then **one** fix round.
- **Performance:** a studio-wide schedule over a year with many projects stays fast. This plan specifies query limits, indexes and windowed rendering.
- **Accessibility and phone:** the timeline has a list fallback on phones.

## What earlier plans bind (do not re-decide)

- **Capabilities and responses:**
  - Code checks capabilities only through `domain::can`. Anything inaccessible is the identical 404.
  - Preview-as writes are `403 preview_read_only`. Per-audience structs leave restricted keys out. New refusals are `422 {"error": code}`, each with a sentence in `web/src/lib/admin/errors.ts`.
- **Agreed dates** change only inside the transaction-local window `app.allow_agreed_change` (0006 trigger). That happens through an approved or recorded date-change request, and such an approval moves **only `agreed_date`**. A milestone's planned end can never pass its agreed date (`check (planned_end <= agreed_date)`).
- **Plan effects of an edit** (`domain::planning::milestone_edit_effect`):
  - A planned-date change of a client-facing milestone while the plan is **Sent** withdraws the sent plan.
  - In Draft or Confirmed, a planned-date change within the agreed date is free.
  - Agreed dates are never edited directly.
- **Tasks:**
  - A task lies inside its milestone's planned dates (`check_task_window`).
  - A milestone edit that would strand a task is refused (`tasks_outside_milestone`).
  - A split milestone is assigned per task. A whole milestone may have several assignees.
- **Locking and access:**
  - `lock_project` (`FOR NO KEY UPDATE`) comes first on every planning write.
  - Someone taken off their last assignment on a project loses access (`project_people::release_if_unassigned`, review P-4).
  - A new assignee must be assignable today: active, and not a freelancer whose access ended (`all_assignable`).
- **Record-on-behalf (Plan 3B):**
  - Recording needs `client_decision.record` (plus `date_change.request` for a one-step agreed change) and a validated `Agreement` (via, agreed_on, note).
  - The record, history row and audit entry are written in the same transaction as the decision.
  - Wording: "for the client" in the studio, never "override" or "proxy".
- **Saves and dialogs:** every save goes through `mutate()`. Dialogs come from `confirmAction`, `recordDecision`, `toast` and `FormMessage`, and focus returns to the trigger after every dialog.
- **Studio planning views** are designed for 1280 px and up. Client flows work at 375 px. WCAG 2.2 AA applies, and colour is never the only signal.
- **Tests:**
  - One integration test binary per crate (`crates/{db,api}/tests/it/*.rs`, each registered with `mod x;`).
  - db tests run through `with_user` as `xp_app`; API tests use the harness in `tests/it/common`.
  - Playwright runs on the `chrome` channel. Specs import `{ API, WEB } from './stack'` and use `test.use({ baseURL: WEB })`.
  - vitest covers pure TypeScript.

## Decisions made while planning (ledger them as rulings; each says what changes if it is wrong)

Decisions tagged **(Qn)** depend on an open question for the owner (end of this plan). They follow the recommendation until the owner answers, and the owner is asked before the build starts.

- **D1 Who sees and who edits the schedule.**
  - Viewing `/schedule` and `GET /api/schedule` needs `schedule.view_all`. It is studio-global and held by Lead and Admin. Artists and Freelancers lack it and get the identical 404, which matches spec §7: "Artist schedule (lead and Admin)".
  - Row-level security still limits the bars to projects the person can see. A custom role with `schedule.view_all` and Assigned scope therefore sees only its own projects ("data is removed, not hidden").
  - Names of people appear only with `people.view_artist_names`. Without it, `name` is `null` and the web offers only the by-project view.
  - **Editing** on the schedule needs `schedule.edit` (studio-global) **and** the per-project capability the project page needs for the same change:
    - `milestone.edit` for milestone dates;
    - `task.edit` for task dates (plus `milestone.edit` when a task move grows its milestone);
    - `task.assign` for any assignee change.
  - Someone with `schedule.view_all` and no `schedule.edit` gets a read-only timeline.
  - *If wrong (for example, `schedule.edit` alone should be enough):* the extra `require_in` calls go from one function, `routes::schedule::require_change_caps`.
- **D2 What a bar is.**
  - A milestone **without tasks** is one bar per assignee (by person) or one bar (by project).
  - A milestone **with tasks** is drawn by project as a thin milestone band with its task bars beneath it. By person, only its tasks show (the milestone itself is not anyone's work).
  - Unassigned open milestones (no tasks, no assignees) and unassigned open tasks are in the **Unassigned tray**, grouped by project.
  - Done items are drawn muted with a "Done" label and are **read-only** on the schedule (`done_read_only`), so dragging never rewrites finished work. They stay editable on the project page. A "Hide finished" toggle (off by default, remembered per browser) hides them. **(Q6)**
  - *If wrong:* one predicate in `domain::schedule::draggable`.
- **D3 What a drag does.**
  - **Body drag = shift:** both dates move by the same number of calendar days. Shifting a milestone that has tasks **shifts its tasks with it** by the same number of days, including done tasks, so they stay inside it. **(Q4)**
  - **Edge drag = resize:**
    - A milestone's start or end cannot be pulled over one of its tasks. That is refused as `tasks_outside_milestone`, naming the tasks; the bar snaps back.
    - A task resized or shifted outside its milestone **grows the milestone** to cover it. This needs the consent `extends_milestone` ("This also moves Lighting's end to 14 Dec"), which in turn follows the milestone's rules, crossing included. **(Q4)**
  - **Vertical drag (by person) = reassign:**
    - A task gets the new assignee.
    - A whole-assigned milestone replaces **that one** assignee and keeps the others.
    - A milestone with tasks cannot be reassigned as a whole (`has_tasks`); its tasks can.
  - **Diagonal drag = both**, in one request and one transaction.
  - **Tray drops:** dragging from the tray assigns; dragging to the tray unassigns.
  - Snapping is to whole days. Bars may start or end on a non-working day; that is a **warning**, never a refusal and never a silent snap.
  - *If wrong (for example, shift by working days):* one function, `Span::shifted`, gains a calendar argument.
- **D4 One write endpoint, with consent and optimistic concurrency.**
  - Every change goes through `POST /api/projects/{id}/schedule/change` with:
    - `item` (`{kind: milestone|task, id}`);
    - optional `dates {start, end}`;
    - optional `assignee {from, to}` (`null` on either side means unassigned);
    - `expected` (the dates and assignees the person saw);
    - `accept` (consents already given);
    - from S3, `crossing` (the person's choice when an agreed date is in the way).
  - The answer is one of:
    - `200 {status: "applied", …}`, with what happened and the warnings;
    - `200 {status: "needs_consent", needs, crossing?, warnings}`, with **nothing written**: the UI asks, then re-sends with `accept`, or with `crossing` (S3);
    - `409 schedule_changed`, when `expected` no longer matches the row under the project lock (the UI refetches and says "Someone else just changed this; the schedule is refreshed");
    - `422 <code>`, for a rule refusal;
    - the identical 404.
  - Consents: `withdraws_sent_plan` (a client-facing milestone of a Sent plan) and `extends_milestone` (D3). A free move costs one round trip.
  - *If wrong:* a `dry_run` flag could replace `needs_consent`. The result types stay.
- **D5 Crossing an agreed date (owner decision; S3).** A change whose milestone end (its own, or the end it would grow to) is after the milestone's agreed date never writes the dates. `needs_consent` carries `crossing {milestone, milestone_name, agreed, wanted, can_request, can_record, blocked?}` and the UI offers:
  - **Ask the client** (`date_change.request`):
    - `crossing: {mode: "ask", reason}` raises a **move** request to `wanted` through `db::date_changes::request`, the client's existing flow.
    - The bar's dates do **not** move. Any assignee part of the same drag is applied, since reassigning is always free.
    - The milestone then shows "Change waiting for the client: → 14 Dec", and the project is At risk as before.
  - **They already agreed: record it** (`date_change.request` and `client_decision.record`):
    - `crossing: {mode: "record", agreed: AgreementBody}` validates the agreement (`domain::on_behalf::validate_agreement`).
    - Under one project lock in one transaction, it re-checks the whole change as if the agreed date were `wanted`, calls Plan 3B's `db::date_changes::record_agreed_change(Move(wanted))` (request and recorded approval, on-behalf record, history, audit), then applies the dates.
    - Any refusal on either side writes nothing.
    - It is Plan 3B's primitive, not a new one: the same db function as `POST /api/projects/{id}/date-changes/record`. The only addition is that the bar moves atomically with it.
  - **`blocked`:**
    - `plan_sent`: the plan waits for the client's confirmation, and nothing is asked until they confirm or the studio records it on the project page.
    - `request_pending`: a change already waits for this milestone. The dialog then links to the project page, where Plan 3B's "record their answer" exists.
  - The two choices are shown only to people who may make them. **Never any third way:** no hidden "force" flag exists, and the agreed-date trigger still guards the database.
  - Secondary help in the same dialog **(Q5)**: "Or keep the date: give it to someone free on 3–5 Dec" (people with no open booking on those working days, computed from the loaded window) and "Split it into tasks" (a link to the milestone on the project page).
  - *If wrong (recording should stay a separate step):* the UI calls Plan 3B's route, then the change route (two calls, not atomic). The db function stays.
- **D6 After the client approves an asked move** (S3), the **planned end does not follow automatically**. The approval moves only the agreed date (Plan 2 rule). The ◆ line moves out to the new date, the bar's tooltip says "Client agreed 14 Dec: you can now extend this", and the lead drags again, now freely. **(Q2)**
  - *If wrong:* the request stores the wanted planned span in a new nullable column (0025), and `decide`/`record_decision` would apply it. That touches Plan 4's `date_changes.rs`, so only after Plan 4 merges.
- **D7 How an agreed date was agreed (the ◆ tooltip; Plan 3B note).**
  - The window query returns, per milestone with an agreed date, the decision that set it:
    - the newest **approved move** request for that milestone whose `to_date` equals the agreed date;
    - otherwise the **first confirmed plan snapshot** whose content lists the milestone at that date.
  - It comes with its on-behalf record, if any, as `agreed_how {recorded, via?, on}`.
  - Tooltip wording: "Agreed by the client, 2 Dec", or "Agreed for the client on a call, 2 Dec" (`via_phrase`; `on` = `agreed_on` for a record, else the IST day of the decision). If neither is found (old data), it says "Agreed with the client".
  - Studio-only: the schedule is never served to a client.
- **D8 Overbooking.**
  - A person is **double-booked** on a working day when two or more of their **bookings** cover it.
  - **Bookings** are the open (not done) tasks assigned to them, plus the open milestones without tasks assigned to them whole, on non-archived projects, excluding milestones with placeholder dates (they promise nothing; Plan 3 P3-8).
  - Every kind counts, client-review milestones included. **(Q3)**
  - Consecutive double-booked working days merge into one **interval**. An interval spans the non-working days inside it but never starts or ends on one.
  - Computed server-side for the whole window (`domain::schedule::overbookings`, an O(n log n) sweep per person). Bars overlapping the window's edges are part of the window, so edges are exact.
  - Shown as:
    - a red outline and hatched band on the row for the interval, with a "Double-booked 3–5 Dec" text label;
    - a count in the row header;
    - the bar's accessible name ("…, double-booked");
    - and after a change, a toast warning naming the person, the days and the other work.
  - Never refused.
  - *If wrong (for example, review milestones should not count):* one predicate, `counts_as_booking`.
- **D9 Calendar and IST.**
  - The API sends `today` (the IST day), the working weekdays, and the holidays inside the window. The web **never** computes "today" from the browser clock.
  - All web date maths uses `YYYY-MM-DD` strings converted to whole UTC day numbers (`web/src/lib/schedule/dates.ts`). vitest runs it under `TZ=America/Los_Angeles`, `TZ=Asia/Kolkata` and `TZ=Pacific/Auckland`.
  - Non-working days and holidays are shaded, with the holiday's name as text in the day header tooltip and in the list view.
  - Durations read "5 working days".
  - The header says "Dates are IST".
  - A calendar change never moves a bar: nothing is recomputed into dates (spec §15).
- **D10 Bar colours.**
  - A project's colour is one of 12 palette entries, chosen by a stable hash of its id (`web/src/lib/schedule/colour.ts`). Each entry is tuned for the dark grey theme.
  - Every bar also shows the project **code** as text, and the bar text meets 4.5:1 contrast. Colour is never the only signal.
  - No schema change. A per-project colour picker can come later.
- **D11 Project health and turn on the by-project view.**
  - The row header shows code, name, health and whose turn, taken from the existing `GET /api/projects`. The web joins it client-side.
  - That keeps `crates/api/src/routes/projects.rs`, which Plan 4 edits, untouched.
  - A small summary above the rows ("2 waiting on client · 1 at risk") uses the same data. It is right for projects **without a client login**: the turn still says Client while a plan or request waits, until the studio records it (Plan 3B note). Test: `turn_counts_right_without_client_login`.
- **D12 Windowing, limits and indexes (performance).**
  - The server answers windows of 1–400 days (`bad_window`, `window_too_large`) and at most 20,000 bars (`schedule_too_large`, "Too much to show at once: choose fewer weeks").
  - The read runs in a read-only transaction with `set local statement_timeout = '5s'`, in **four queries**: milestones in the window (with assignees, `agreed_how` and the pending change through lateral joins), tasks in the window, the people, and the holidays.
  - Overlap uses `daterange(planned_start, planned_end, '[]') && daterange($from, $to, '[]')`, served by new **GiST expression indexes** on `app.milestones` and `app.tasks` (0024). Archived projects are excluded in the join.
  - The web fetches the visible range plus one visible width on each side, and refetches when the view comes within a quarter width of the fetched edge (debounced 150 ms; a newer fetch aborts the older one).
  - Rendering is virtualised:
    - rows by prefix-summed heights, with 6 rows of overscan;
    - bars clipped to the fetched range and drawn only for rendered rows;
    - day header cells only for visible days;
    - the focused row is always kept rendered.
  - Drag moves one element by `transform` and updates no other row while the pointer moves.
  - The budgets are in "Timeouts, limits and performance budgets".
- **D13 Phone and list view.**
  - Below 768 px CSS width, and whenever the person picks **List** (a toggle on every width, useful with a screen reader), the schedule renders as a list.
  - The list groups by person or project, then by IST week (Mon–Sun). Each item reads "name · project code · 3–7 Dec (5 working days) · ◆ client date 12 Dec · Double-booked".
  - Tapping an item opens the same Change dialog. **No drag on phones.**
  - The list loads the same window API with a 4-week window that pages forward and back with "Earlier" and "Later" buttons.
- **D14 Keyboard and single-pointer alternative (WCAG 2.5.7, 2.1.1, 2.4.7).**
  - Every bar is a `<button>` with a full accessible name, for example: "Lighting, task of Lumen film, 3 to 7 December, Asha, double-booked, client date 12 December".
  - Rows are `role="group"` with the person's or project's name.
  - The timeline uses **roving focus**: Tab enters at the first bar; ↑/↓ go to the nearest bar in the previous or next row; ←/→ go to the previous or next bar in the row; Home and End go to the first and last bar.
  - **Enter, Space or a click** opens the **Change dialog**, which has:
    - start and end date fields (the project page's pattern);
    - buttons for "1 day earlier", "1 day later", "1 week earlier" and "1 week later" for the whole bar;
    - the same buttons for the end only;
    - a person picker for reassigning (assignable people only), and "Unassign";
    - Save and Cancel.
  - It submits the same `change` request, so consent and crossing dialogs follow just as they do after a drag.
  - Escape cancels a drag in progress. Focus returns to the bar after every dialog.
  - `prefers-reduced-motion` turns the snap animation off.
- **D15 My work (S4).**
  - `GET /api/me/work` returns **the caller's own open bookings**: tasks assigned to them, and milestones without tasks assigned to them whole, on non-archived projects they can see. Any active studio user may call it; no capability is needed, because it only ever returns the caller's own rows.
  - **Grouping by the due day (planned end), in IST** (`domain::my_work::group`):
    - Overdue: end < today.
    - Today: end = today.
    - This week: end ≤ the Sunday of the current IST week.
    - Later.
  - Within a group, items are sorted by end, then start, then project code. Each item says "started 2 Dec" or "starts Mon 8 Dec" and how many working days are left.
  - At most 500 items; beyond that, `truncated: true` and Later is cut.
  - Links:
    - every item links to its project;
    - a **delivery** milestone or its tasks link to the Delivery page as "Upload masters", when the caller holds `final.upload` (Plan 3B note);
    - a review milestone or its tasks link to the project's versions.
  - Each item shows its agreed client date, if any, as "◆ client date 12 Dec".
  - *If wrong (group by start instead):* one function.
- **D16 Artists set the status of their own work from My work (S4). (Q1)**
  - A new capability **`work.status_own`**:
    - group "Planning", label "Update the status of my own work", `StudioOnly`, mutating, not studio-global;
    - added to `ARTIST_CAPS` (Artist and Freelancer); Lead and Admin get it automatically;
    - granted to existing built-in Artist and Freelancer roles by 0024;
    - the catalogue grows from 43 to 44 rows.
  - `PUT /api/me/work/tasks/{tid}/status` and `…/milestones/{mid}/status` succeed only when the caller **is the item's assignee** and holds `work.status_own` on that project. Anything else is the identical 404.
  - They call the existing `db::tasks::set_status` and `db::milestones::set_status`, so every rule stays the project page's:
    - a split milestone's status comes from its tasks;
    - Delivered needs a confirmed plan;
    - whatever Plan 4 adds for review milestones applies unchanged.
  - My work offers milestone status buttons **only for internal milestones**. Review milestones finish by the client's approval (Plan 4), and delivery by release.
  - *If wrong (only Leads set statuses):* drop the capability from `ARTIST_CAPS` and the 0024 grant; My work becomes read-only.
- **D17 Fixes in My work (S5, after Plan 4 merges).**
  - S5 consumes Plan 4's `db::assignments::fixes_for` (served as `GET /api/me/fixes`) and merges the fixes into the same groups. A fix's due day is its version's `feedback_due_on` when set, else its milestone's due date (Plan 4 contract).
  - A fix card shows the number, frame or pin, a snapshot thumbnail, and the deep link `/projects/{p}/versions/{v}?item={file}&comment={id}`.
  - A fix logged by the studio and recorded for the client reads **"From the client's call, 2 Dec"** (`via_phrase` plus `agreed_on`) instead of a client author's name.
  - Logged comments that are **not recorded yet** never appear (Plan 4 D38 guarantees it in SQL; S5 pins it with a test).
  - If Plan 4 has not merged when the gate starts, S5 runs after Plan 4 merges, as its own small follow-up with its own check (G1-style run of its modules, plus one product review).
- **D18 Audit.**
  - Schedule writes reuse the project page's audit actions (`milestone.updated`, `task.updated`, and the assignee actions of `routes/milestones.rs` and `routes/tasks.rs`) with before and after values, plus `data.source = "schedule"`.
  - A shift that moves tasks writes one `milestone.updated` entry, whose `data.tasks_shifted` lists `[{task, before, after}]`.
  - The record and ask paths add Plan 3B's own entries (`date_change.requested`, `date_change.approved` with `on_behalf`).
  - Status changes from My work use `task.status_set` / `milestone.status_set` (the project page's names; the builder checks them in the routes) with `data.source = "my_work"`.
- **D19 Freshness until Plan 7.** The schedule refetches the current window after every write, on window focus, and every 60 s while the page is visible (`document.visibilityState`). My work refetches on focus. Plan 7's live channels replace the timer.
- **D20 Migration 0024 only, with 0025 for fixes.**
  - 0024 is created by S1 (indexes). S4 appends its grant section, which is allowed while no persistent database has applied 0024. The test databases are per run and do not count.
  - After the gate, fixes take 0025. 0024 must not reference anything created by 0022/0023 (Plan 4), so either plan can merge first.
  - Task 0 Step 3 proves the migrator applies a lower-numbered migration added later, for the case where Plan 5 merges into `main` before Plan 4.

## Global Constraints (in addition to Plans 2, 3 and 3B, which all still hold)

- **No edits** to Plan 4's files:
  - `crates/domain/src/planning.rs`;
  - `crates/db/src/{milestones.rs, tasks.rs, date_changes.rs, versions.rs, projects.rs, delay_flags.rs, project_people.rs, testing.rs}`;
  - `crates/api/src/routes/{milestones.rs, tasks.rs, projects.rs, sharing.rs}`;
  - `crates/api/src/test_support.rs`;
  - `web/src/lib/project/{StudioProject.svelte, ClientProject.svelte, ProjectSettings.svelte, VersionEditor.svelte}`;
  - `web/src/routes/(app)/+page.svelte`;
  - `web/src/routes/(app)/projects/**`;
  - `web/src/lib/format.ts`;
  - `web/src/lib/review/**`.
  - The only shared files are the append-only registration files ("Living next to Plan 4"). Plan 5 may **call** public and crate-private functions of the files above.
  - The one exception: S5 may extend Plan 4's fixes query, **after** Plan 4 has merged.
- **Locking:**
  - Every write takes `lock_project` first, then reads the milestone and tasks again and compares them with `expected`, and only then writes.
  - The project lock is the only lock order. The milestone and task rows are written after it, in id order.
  - Reads take no locks (`with_user_read_only`).
- **Per-audience:** the schedule and My work are studio-only responses. A client gets the identical 404 for every Plan 5 route, and tests scan that no Plan 5 struct is reachable from a client session.
- **Rules live once:**
  - Date rules come from `domain::planning` and `domain::schedule`. The web mirrors them only to **preview** (the ghost bar, the crossing hint) and always takes the server's answer.
  - The web never offers an action the API would refuse: `can_edit`, `editable` per bar, and `can_request`/`can_record` per crossing come from the server.
- **Web:**
  - Svelte 5 runes and `mutate()` with `invalidate: false`, followed by a window refetch.
  - The timeline needs no horizontal page scroll at 1280 px. The page itself never scrolls sideways at any width; only the timeline's own scroller does.
  - The list view works at 375 px without horizontal scroll.
  - WCAG 2.2 AA; colour is never the only signal; visible focus everywhere.
- **Wording:** "Ask the client", "They already agreed: record it", "client date" (not "agreed_date"), "double-booked" (not "overbooked") in the UI, and "for the client". Never "override" or "force".
- **Test registration:** `mod` lines in `crates/{db,api}/tests/it/main.rs`. `openapi.json` and `schema.d.ts` are only ever **regenerated** (`npm run gen:api`), never hand-merged.
- **Migrations:** 0024 only (D20); 0025 after the gate.

## Review Focus (what the gate's reviewers must try to break)

1. **An agreed date moved without the client.** Try to drag, resize, shift-with-tasks, grow a milestone through a task, change dates from the keyboard dialog, send forged `accept` values, and call the API directly with `crossing` omitted or malformed, all past an agreed date.
   - Expected: nothing is written unless an approved or recorded request moved the agreed date first in the same transaction. The 0006 trigger still holds.
   - Tests: S2 `cannot_cross_agreed_date_by_any_change`; S3 `record_moves_agreed_then_dates_atomically`, `record_refusal_writes_nothing`.
2. **Recording without the right.** Try an artist, a Lead without `client_decision.record`, a preview of a Lead, and `crossing.mode = record` against another project's milestone.
   - Expected: the identical 404 or `403 preview_read_only`; no record row, no request, no move.
   - Tests: S3 `crossing_needs_the_capabilities`, `preview_cannot_change_the_schedule`.
3. **Lost or merged updates.** Two Leads drag the same bar; a Lead drags while another edits the milestone on the project page; a reassign races a task delete.
   - Expected: exactly one wins; the other gets `409 schedule_changed` or 404; no torn state (a milestone shifted without its tasks).
   - Tests: S2 `concurrent_changes_one_wins`, `shift_with_tasks_is_all_or_nothing`.
4. **Data leaks.** A client calls `/api/schedule`, `/api/projects/{id}/schedule/change` or `/api/me/work`. An artist calls `/api/schedule`. A custom Assigned-scope role with `schedule.view_all` sees other projects' bars. Names leak without `people.view_artist_names`.
   - Tests: S1 `schedule_is_studio_only_and_scoped`, `names_need_the_capability`; S4 `my_work_is_only_mine`.
5. **Access side effects.** Reassigning someone's last assignment on a project from the schedule must end their project access exactly as the project page does. Assigning a freelancer whose access ended is refused.
   - Tests: S2 `reassign_releases_last_assignment`, `cannot_assign_ended_freelancer`.
6. **Overbooking truth.** The sweep must be right: overlaps that touch only on non-working days, three-way overlaps, overlaps at the window edges, done items and placeholders excluded, multi-assignee milestones, and a task plus a whole milestone of the same person.
   - Tests: S1 `overbooking_table` (domain).
7. **IST and calendar.** "Today" and the groups flip at IST midnight whatever the viewer's zone. Holidays shade correctly. Durations count working days.
   - Tests: S1 `dates.test.ts` under three time zones; S4 `groups_flip_at_ist_midnight`.
8. **Performance.** The big seed (G1) for a full year at year zoom: the API stays within budget, the DOM stays under the bar cap, and scrolling does not refetch in a loop.
   - Tests: S1 `year_window_within_budget` (api, generous bound plus a recorded number), Playwright `year_zoom_renders_a_bounded_dom`.
9. **WCAG 2.5.7.** Every drag outcome (move, resize, reassign, assign from the tray, unassign, the crossing choices) can be reached without dragging, by keyboard and by single taps.
   - Tests: S2 `keyboard_alternative_for_every_drag` (Playwright, keyboard only).

---

## File structure

```
crates/domain/src/schedule.rs                     # S1 spans, window, calendar, overbooking · S2 change rules · S3 crossing
crates/domain/src/my_work.rs                      # S4 grouping
crates/domain/src/{lib.rs (lines), capability.rs, can.rs}   # S1/S4 module lines; S4 the capability row and catalogue count
crates/db/migrations/0024_schedule.sql            # S1 GiST indexes; S4 appends the work.status_own grant
crates/db/src/schedule.rs                         # S1 read window
crates/db/src/schedule_change.rs                  # S2 the one write path · S3 crossing modes
crates/db/src/my_work.rs                          # S4 my bookings · S5 fixes merge
crates/db/src/roles.rs                            # S4 ARTIST_CAPS (one line)
crates/db/src/lib.rs                              # module lines
crates/db/tests/it/{schedule_read.rs, schedule_change.rs, schedule_crossing.rs, my_work.rs}
crates/api/src/routes/schedule.rs                 # S1 GET · S2/S3 POST change
crates/api/src/routes/my_work.rs                  # S4 GET /api/me/work, PUT status · S5 fixes
crates/api/src/test_support_schedule.rs           # S1 schedule fixture (small, big) behind `test-endpoints`; S2–S4 extend it
crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}   # register only
crates/api/tests/it/{schedule_read.rs, schedule_change.rs, schedule_crossing.rs, my_work.rs, openapi.rs (route list only)}
web/src/lib/schedule/{types.ts, dates.ts, dates.test.ts, colour.ts, colour.test.ts, layout.ts, layout.test.ts,
                      virtual.ts, virtual.test.ts, window.svelte.ts, Timeline.svelte, TimelineRow.svelte, Bar.svelte,
                      DayHeader.svelte, UnassignedTray.svelte, ScheduleList.svelte, Legend.svelte, BarTooltip.svelte}   # S1
web/src/lib/schedule/{drag.ts, drag.test.ts, change.svelte.ts, change.test.ts, ChangeDialog.svelte, ConsentDialog.svelte}  # S2
web/src/lib/schedule/{crossing.ts, crossing.test.ts, CrossingDialog.svelte}                                      # S3
web/src/routes/(app)/schedule/{+page.server.ts, +page.svelte}                                                    # S1 (S2/S3 extend)
web/src/lib/work/{types.ts, labels.ts, labels.test.ts, WorkList.svelte, WorkItem.svelte}                         # S4
web/src/lib/work/FixItem.svelte                                                                                  # S5
web/src/routes/(app)/my-work/{+page.server.ts, +page.svelte}                                                     # S4
web/src/routes/(app)/+layout.svelte               # S1 "Schedule" link · S4 "My work" link
web/src/lib/project/MilestoneCard.svelte          # S3 only: an `id="milestone-{id}"` anchor if missing (Plan 4 does not touch this file)
web/src/lib/api/{openapi.json, schema.d.ts}       # regenerated by each slice, never hand-merged
web/src/lib/admin/errors.ts                       # one "Plan 5" block, appended per slice
web/tests/e2e/{schedule-read, schedule-change, schedule-crossing, my-work}.spec.ts
```

## Slices, models and merge order

| Slice | What (end to end) | Model | Lane | Depends on |
|---|---|---|---|---|
| **S1** | Read-only schedule: domain spans, calendar, overbooking; 0024 indexes; window query; `GET /api/schedule`; fixtures (small, big); virtualised timeline (by person, by project, zooms), tray (read), ◆ with how agreed, pending-change marker, double-booked bands, list view and phone list; nav link | **Opus** | D | Task 0 |
| **S2** | Changing from the schedule: change rules (shift with tasks, resize, grow milestone, reassign, consents, warnings); `schedule_change::change`; `POST …/schedule/change`; drag state machine; Change dialog (keyboard alternative); consent dialog; tray drops; optimistic save, 409 refresh; who's free | **Opus** | D | S1 merged |
| **S3** | Crossing agreed dates: "Ask the client" and "They already agreed: record it" (atomic with the move), blocked states, the hint after approval (D6), secondary help (Q5) | **Opus** | D | S2 merged |
| **S4** | My work: grouping, `work.status_own` (Q1) and its 0024 grant, `GET /api/me/work`, status updates, the page and nav link, delivery/versions links | **Sonnet** | E | S1 merged (shares `dates.ts`, `colour.ts`) |
| **S5** | Fixes in My work (Plan 4's `fixes_for`), "From the client's call" wording, deep links, unrecorded logged comments never shown | **Sonnet** | E | S4 merged **and Plan 4 merged into `main`** |

Merge order into `plan-05-schedule`: **S1 → (S2 ∥ S4) → S3 → gate (G1–G4) → S5** (S5 goes before the gate only if Plan 4 is already on `main` by then).

**Lanes** (created by Task 0; reused across slices; never a new worktree per slice):

| Lane | Worktree | Test DB (`scripts/test-db.ps1 -Port`) | `E2E_PORT_OFFSET` | `E2E_DB_PORT` |
|---|---|---|---|---|
| D | `../xp-lane-d` | 5571 | 600 | 5571 |
| E | `../xp-lane-e` | 5572 | 800 | 5572 |

Heavy agents across **both** plans stay at most 3 at once. When Plan 4 holds three lanes, Plan 5 waits. When it holds two, Plan 5 runs one slice (lane D first). S2 and S4 run together only when two slots are free. Re-run `test-db.ps1` after pulling 0024. Never `git stash`; save work as a WIP commit or a patch file.

## Concurrency and locking rules

1. **One write path.** `db::schedule_change::change` runs, in one transaction:
   1. `lock_project(project)`;
   2. read the item (and, for a milestone, its tasks; for a task, its milestone and sibling tasks);
   3. compare with `expected` (`Changed` → 409);
   4. `domain::schedule` plans the change;
   5. on `needs_consent` or a crossing without a choice, return **before any write**;
   6. write the milestone, then its tasks in id order (shift), or the task, then its milestone (grow);
   7. apply the plan effect (`apply_effect`) and any assignee change (`ensure_member`, `release_if_unassigned`);
   8. write the audit entries;
   9. compute the warnings for the people touched, from a fresh read inside the same transaction.
2. **Record crossing (S3):**
   1. lock the project;
   2. read and compare;
   3. plan the change as if `agreed = wanted` (a full re-check);
   4. `date_changes::record_agreed_change`, which locks the same project row again (re-entrant in one transaction) and opens and closes `allow_agreed_change` itself;
   5. apply the dates.
   - A refusal at step 3 or 4 returns before any write. A refusal after step 4 is impossible by construction, but if it occurs the whole transaction returns `Err` and rolls back, and a test proves it.
3. **Ask crossing (S3):** lock, read and compare, then `date_changes::request(Move(wanted))`, then the assignee part (if any), then audit.
4. **My work status:** the existing `set_status` functions take the project lock themselves. The route first checks, inside the same transaction, that the caller is the assignee.
5. **Reads:** `with_user_read_only`, no locks, `statement_timeout` 5 s.

## Timeouts, limits and performance budgets

| Where | Value | On exceeding |
|---|---|---|
| `GET /api/schedule` window | `from ≤ to`, 1–400 days, within the existing date bounds (`scope::check_dates`) | `422 bad_window \| window_too_large \| date_out_of_range` |
| Bars per window response | 20,000 (milestones + tasks, counted before loading) | `422 schedule_too_large` |
| Schedule read statement timeout | 5 s (`set local`) | 500, logged with the window size (should never happen within the limits) |
| `GET /api/me/work` items | 500 | `truncated: true`; Later is cut |
| Ask-the-client reason | the existing date-change reason rule | `422 invalid_reason` |
| Agreement (record) | Plan 3B's rules (`validate_agreement`) | Plan 3B's codes |
| Web refetch | visible range ± 1 width; refetch at ¼ width from the edge; debounce 150 ms; aborts stale; refresh every 60 s while visible | — |
| DOM | ≤ 1,500 bar elements at any zoom; 6 rows of overscan | Playwright asserts it |
| **Big seed** (fixture `big`) | 30 people, 250 projects across 14 months, 8 milestones each, half split into 3 tasks (about 2,000 milestones and 3,000 tasks) | — |
| API budget, big seed, full-year window | p50 ≤ 150 ms and p95 ≤ 300 ms on the lane's test DB; JSON ≤ 1.5 MB uncompressed (Caddy compresses in production) | The test asserts **< 1 s** (no flakes) and records the measured p50/p95 in the ledger; over budget is a gate finding |
| Web budget, big seed, year zoom | first timeline paint ≤ 300 ms of scripting after data arrives; no long task > 50 ms while scrolling (one recorded Chrome trace) | Recorded in the ledger; over budget is a gate finding |
| Drag | 60 fps target: one element moved by `transform`, no store writes per pointer move except the drag state | — |

---

### Task 0: Preconditions, branch, lanes (orchestrator; no agent)

**Files:** ledger only: `.superpowers/sdd/plan-05-schedule/{progress.md, agent-brief.md}`.

- [ ] **Step 1:** Confirm that Plan 3B is merged into `main` and its gate passed, and that `main`'s highest migration is `0021_client_decisions.sql`.
  - Check whether Plan 4 is being built and which lanes and ports it holds. If Plan 3B fixes took 0022 and Plan 4 shifted to 0023/0024, Plan 5 shifts to **0025/0026**. The rule: Plan 5 takes the first number after Plan 4's fix number. Ledger it.
- [ ] **Step 2:** Create `plan-05-schedule` from `main`.
  - Create lanes D and E (`git worktree add ../xp-lane-d -b p5-lane-d plan-05-schedule`, and the same for E), or reuse free existing lanes. Copy `.env` into each.
  - Write `agent-brief.md`: Plan 3B's brief with Plan 5's lanes, ports, offsets, migration numbers, the "Living next to Plan 4" rules, and the owner's answers to the open questions.
- [ ] **Step 3: The out-of-order migration check.** On a throwaway database (`scripts/test-db.ps1 -Port 5579`):
  - apply `0001–0021` plus a dummy `0024`;
  - then add a dummy `0022`, run the migrator again, and record whether it applies 0022 or refuses.
  - If it refuses, ledger it: **Plan 4 must merge into `main` before Plan 5**, or Plan 5 renumbers at merge time. Plan 5's work is unaffected.
  - Delete the dummies.
- [ ] **Step 4:** Ask the owner the open questions (end of this plan) **before S1 starts**. Ledger the answers as binding. Commit nothing yet.

---

### S1: The read-only schedule (Opus, lane D)

**Files:**
- Create:
  - `crates/domain/src/schedule.rs`;
  - `crates/db/migrations/0024_schedule.sql`;
  - `crates/db/src/schedule.rs`;
  - `crates/api/src/routes/schedule.rs`;
  - `crates/api/src/test_support_schedule.rs`;
  - `crates/db/tests/it/schedule_read.rs`;
  - `crates/api/tests/it/schedule_read.rs`;
  - the S1 web files of the File structure;
  - `web/src/routes/(app)/schedule/{+page.server.ts, +page.svelte}`;
  - `web/tests/e2e/schedule-read.spec.ts`.
- Modify (register only):
  - `crates/domain/src/lib.rs`;
  - `crates/db/src/lib.rs`;
  - `crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}`;
  - `crates/{db,api}/tests/it/main.rs`;
  - `crates/api/tests/it/openapi.rs` (route list only).
- Modify:
  - `web/src/routes/(app)/+layout.svelte` (the "Schedule" link, shown when `me.studio_caps` contains `schedule.view_all`);
  - `web/src/lib/admin/errors.ts` (Plan 5 block);
  - regenerate `web/src/lib/api/{openapi.json, schema.d.ts}`.

**Interfaces:**
```rust
// domain/src/schedule.rs
pub const MAX_WINDOW_DAYS: i64 = 400;
pub const MAX_BARS: usize = 20_000;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span { pub start: NaiveDate, pub end: NaiveDate }           // inclusive; start <= end
impl Span {
    pub fn new(start: NaiveDate, end: NaiveDate) -> Option<Span>;
    pub fn overlaps(&self, o: &Span) -> bool;
    pub fn contains(&self, o: &Span) -> bool;
    pub fn days(&self) -> i64;                                         // calendar days, inclusive
    pub fn shifted(&self, days: i64) -> Span;
}
pub fn check_window(from: NaiveDate, to: NaiveDate) -> Result<Span, &'static str>;   // "bad_window" | "window_too_large"
pub struct Calendar<'a> { pub weekdays: &'a [Weekday], pub holidays: &'a [NaiveDate] }
impl Calendar<'_> {
    pub fn is_working(&self, d: NaiveDate) -> bool;                    // planning::is_working_day
    pub fn working_days(&self, s: Span) -> u32;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemRef { Milestone(MilestoneId), Task(TaskId) }
pub struct Booking { pub person: UserId, pub item: ItemRef, pub span: Span }
pub fn counts_as_booking(status: WorkStatus, dates_placeholder: bool) -> bool;     // D8
pub struct Overbooking { pub person: UserId, pub span: Span, pub items: Vec<ItemRef> }   // span starts and ends on working days
pub fn overbookings(bookings: &[Booking], cal: &Calendar) -> Vec<Overbooking>;     // sorted by person, start

// db/src/schedule.rs
pub struct AgreedHow { pub recorded: bool, pub via: Option<Channel>, pub on: NaiveDate }
pub struct PendingChange { pub kind: ChangeKind, pub to_date: Option<NaiveDate>, pub requested_at: DateTime<Utc> }
pub struct WindowMilestone { pub id: MilestoneId, pub project_id: ProjectId, pub name: String, pub kind: MilestoneKind,
    pub status: WorkStatus, pub span: Span, pub agreed_date: Option<NaiveDate>, pub agreed_how: Option<AgreedHow>,
    pub dates_placeholder: bool, pub pending_change: Option<PendingChange>, pub assignees: Vec<UserId>, pub task_count: i32 }
pub struct WindowTask { pub id: TaskId, pub milestone_id: MilestoneId, pub project_id: ProjectId, pub name: String,
    pub status: WorkStatus, pub span: Span, pub assignee: Option<UserId> }
pub struct WindowPerson { pub id: UserId, pub name: String, pub is_freelancer: bool, pub access_ends_on: Option<NaiveDate> }
pub struct WindowProject { pub id: ProjectId, pub code: String, pub name: String, pub plan_status: PlanStatus }
pub struct Window { pub people: Vec<WindowPerson>, pub projects: Vec<WindowProject>, pub milestones: Vec<WindowMilestone>,
    pub tasks: Vec<WindowTask>, pub weekdays: Vec<Weekday>, pub holidays: Vec<(NaiveDate, String)> }
pub enum WindowOutcome { Rows(Window), TooLarge }
pub async fn window(conn: &mut PgConnection, span: Span) -> Result<WindowOutcome, sqlx::Error>;
    // people = active studio users assignable within the window ∪ anyone booked in it (deactivated ones are never booked: 0013)
```
```
GET /api/schedule?from=YYYY-MM-DD&to=YYYY-MM-DD      schedule.view_all; read-only
200 ScheduleView { from, to, today, weekdays: [1..7], holidays: [{date, name}], can_edit: bool, names_visible: bool,
                   people: [{id, name|null, is_freelancer, access_ends_on?}], projects: [{id, code, name, plan_status}],
                   milestones: [{id, project_id, name, kind, status, start, end, agreed_date?, agreed_how?, dates_placeholder,
                                 pending_change?, assignees: [id], task_count, editable}],
                   tasks: [{id, milestone_id, project_id, name, status, start, end, assignee?, editable}],
                   overbooked: [{person, start, end, items: [{kind, id}]}] }
422 bad_window | window_too_large | date_out_of_range | schedule_too_large      404 (no schedule.view_all, or client)
```
- `editable`: `can_edit` and the per-project capability (D1), and not done.
- `0024_schedule.sql` (S1 part):
  - `create index milestones_dates_gist on app.milestones using gist (daterange(planned_start, planned_end, '[]'));`
  - `create index tasks_dates_gist on app.tasks using gist (daterange(planned_start, planned_end, '[]'));`
  - A header comment for S4's section.
- `test_support_schedule.rs` (feature `test-endpoints`): `POST /api/test/schedule-fixture {size: "small" | "big"}`.
  - **small:** 1 Lead, 3 artists (one freelancer ending in 10 days), 3 projects:
    - project A with a confirmed plan and one agreed review recorded on a call;
    - project B with a Sent plan;
    - project C with a Draft plan and no client login.
    - It also has one double-booking, one holiday in the window, one unassigned task, and one pending date change.
  - **big:** see the budgets table. Answers the ids.

- [ ] **Step 1: Failing tests.**
  - domain:
    - `window_rules` (0 days, 400 and 401 days, reversed);
    - `working_days_count_holidays_and_weekdays`;
    - `overbooking_table`: two bookings sharing only a Sunday → none; Fri–Mon over a Sunday → one interval Fri–Mon; three-way; touching end and start the same day → overlap; done and placeholder excluded through `counts_as_booking`; one milestone with two assignees and each assignee's other task; window-edge bars;
    - `span_shift_and_contains`.
  - db `schedule_read.rs`:
    - `window_returns_overlapping_bars_only`;
    - `archived_projects_are_left_out`;
    - `agreed_how_portal_and_recorded` (one portal approval and one recorded on a call → `recorded` and `via` correct);
    - `pending_change_is_returned`;
    - `artist_context_sees_only_assigned_projects` (RLS);
    - `too_large_is_counted_before_loading`;
    - `client_context_reads_nothing`.
  - api `schedule_read.rs`:
    - `schedule_is_studio_only_and_scoped` (client 404, artist 404, Assigned-scope custom role with `schedule.view_all` sees only its projects);
    - `names_need_the_capability`;
    - `window_limits`;
    - `today_is_ist` (fixed clock at 18:29:59 and at 18:30:00 UTC);
    - `overbooked_intervals_in_response`;
    - `turn_counts_right_without_client_login` (`/api/projects` for project C: plan Sent, no client members → turn `client`);
    - `year_window_within_budget` (big fixture, 5 calls, assert < 1 s each, print p50/p95 for the ledger).
  - vitest:
    - `dates.test.ts` (day numbers, week starts, IST strings, under three `TZ` values);
    - `colour.test.ts` (stable, 12 entries, text contrast ≥ 4.5:1 on each);
    - `layout.test.ts` (rows by person and by project, lane stacking for overlapping bars in one row, tray contents, the D2 rules);
    - `virtual.test.ts` (visible range for scroll offsets, overscan, the focused row kept).
- [ ] **Step 2: Run them.**
  - `cargo test -p domain schedule`, `cargo test -p db --test it schedule_read::`, `cargo test -p api --test it schedule_read::`, `npx vitest run src/lib/schedule`.
  - Expected: FAIL (missing modules or assertions).
- [ ] **Step 3: Implement the backend.**
  - The window query runs `select count(*)` over both tables first (cheap with the GiST indexes), then the four queries.
  - Use lateral joins for `assignees` (array_agg), `agreed_how` (D7) and `pending_change`.
  - Overbookings are computed in the route from the window's bookings.
  - Ledger `EXPLAIN (ANALYZE, BUFFERS)` of the milestone query on the big fixture.
- [ ] **Step 4: Implement the web.**
  - `/schedule` takes the query parameters `view=person|project`, `zoom=week|2w|month|quarter|year` (default `2w`), `from` and `list=1`.
  - The server load fetches the first window (fast first paint); `window.svelte.ts` does the refetching after that (D12).
  - Day widths: week 120 px, 2w 64 px, month 32 px, quarter 12 px, year 4 px. At quarter and year zoom, bars show code labels only when wide enough; the accessible name always has everything.
  - The left column holds names (sticky) and the header holds days (sticky), with weekend and holiday shading, a today line, ◆ lines (with how it was agreed on hover and focus, in `BarTooltip`), a pending-change marker, and double-booked bands with text.
  - The **Unassigned tray** is a collapsible panel under the rows.
  - **Legend** and the "Dates are IST" note.
  - **List** toggle; at < 768 px the list is forced (D13).
  - Roving focus and accessible names (D14); bars open a read-only details popover in S1 (S2 turns it into the Change dialog).
  - The nav link.
- [ ] **Step 5: Playwright** `schedule-read.spec.ts` (small fixture unless stated):
  - `lead_sees_people_rows_and_double_booking_text`;
  - `by_project_shows_health_and_turn`;
  - `agreed_tooltip_says_recorded_on_a_call`;
  - `holiday_is_shaded_and_named`;
  - `artist_gets_not_found`;
  - `phone_shows_the_list` (375×812, no horizontal page scroll);
  - `keyboard_roving_focus_reads_bar_names`;
  - `year_zoom_renders_a_bounded_dom` (big fixture: count of `[data-bar]` ≤ 1,500 after scrolling across the year).
- [ ] **Step 6: Run** the subsets above plus `npm run check`, then `npx playwright test schedule-read` with `E2E_PORT_OFFSET=600 E2E_DB_PORT=5571`.
  - Expected: PASS; clippy clean.
- [ ] **Step 7: Commit** `feat(schedule): studio timeline by person and project, windowed and virtualised, double-booking, IST calendar, phone list`.

### S2: Changing from the schedule (Opus, lane D)

**Files:**
- Modify: `crates/domain/src/schedule.rs`, `crates/api/src/routes/schedule.rs`, `crates/api/src/test_support_schedule.rs`, and the S1 web components and page.
- Create:
  - `crates/db/src/schedule_change.rs`;
  - `crates/db/tests/it/schedule_change.rs`;
  - `crates/api/tests/it/schedule_change.rs`;
  - the S2 web files;
  - `web/tests/e2e/schedule-change.spec.ts`.
- Register: `lib.rs` and `main.rs` lines; regenerate the contract; extend `errors.ts`.

**Interfaces:**
```rust
// domain/src/schedule.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")] pub enum Consent { WithdrawsSentPlan, ExtendsMilestone }
pub struct Crossing { pub milestone: MilestoneId, pub agreed: NaiveDate, pub wanted: NaiveDate }
pub struct DatePlan {
    pub milestone_span: Option<Span>,     // the milestone's new span, when it changes (directly, or grown by a task)
    pub task_span: Option<Span>,          // the task's new span (task changes)
    pub shift_tasks_by: i64,              // a milestone shift moves its tasks by this many days (0 otherwise)
    pub effect: EditEffect,               // from planning::milestone_edit_effect on the milestone (Free for internal)
    pub needs: Vec<Consent>,
    pub crossing: Option<Crossing>,
}
pub fn plan_milestone_dates(plan: PlanStatus, m: &MilestoneFacts, id: MilestoneId, tasks: &[Span], to: Span)
    -> Result<DatePlan, &'static str>;    // "done_read_only" | "bad_dates" | "tasks_outside_milestone" | planning refusals
pub fn plan_task_dates(plan: PlanStatus, parent: &MilestoneFacts, parent_id: MilestoneId, siblings: &[Span],
    task_status: WorkStatus, to: Span) -> Result<DatePlan, &'static str>;
pub fn draggable(status: WorkStatus) -> bool;

// db/src/schedule_change.rs
pub enum Item { Milestone(MilestoneId), Task(TaskId) }
pub struct Expected { pub span: Span, pub assignees: Vec<UserId> }     // sorted; a task has 0 or 1
pub struct AssigneeChange { pub from: Option<UserId>, pub to: Option<UserId> }
pub struct ChangeInput { pub item: Item, pub dates: Option<Span>, pub assignee: Option<AssigneeChange>,
                         pub expected: Expected, pub accept: Vec<Consent>, pub crossing: Option<CrossingChoice> /* S3 */ }
pub enum Warning { DoubleBooked { person: UserId, span: Span, with: Vec<ItemRef> },
                   NonWorkingDay { date: NaiveDate, holiday: Option<String> },
                   PastAccessEnd { person: UserId, ends_on: NaiveDate } }
pub struct CrossingInfo { pub milestone: MilestoneId, pub milestone_name: String, pub agreed: NaiveDate,
                          pub wanted: NaiveDate, pub blocked: Option<&'static str> }   // "plan_sent" | "request_pending"
pub enum ChangeOutcome {
    Applied { plan_status: PlanStatus, shifted_tasks: u32, grown_milestone: Option<Span>, released: Vec<UserId>,
              requested: Option<DateChangeId> /* S3 */, recorded: Option<DateChangeId> /* S3 */, warnings: Vec<Warning> },
    NeedsConsent { needs: Vec<Consent>, crossing: Option<CrossingInfo>, warnings: Vec<Warning> },
    Changed, NotFound, Refused(&'static str),
}
pub async fn change(conn: &mut PgConnection, project: ProjectId, input: &ChangeInput, by: UserId,
                    today: NaiveDate, now: DateTime<Utc>) -> Result<ChangeOutcome, sqlx::Error>;
```
```
POST /api/projects/{id}/schedule/change   schedule.edit + D1 per-project caps (checked before the transaction from the body's
                                          kind; the grow-milestone case re-checks milestone.edit inside, from the plan)
body  { item: {kind, id}, dates?: {start, end}, assignee?: {from: id|null, to: id|null},
        expected: {start, end, assignees: [id]}, accept: [consent], crossing?: (S3) }
200   { status: "applied", plan_status, shifted_tasks, grown_milestone?, released: [{id, name|null}], warnings: [...] }
200   { status: "needs_consent", needs: [...], crossing?: {..., can_request, can_record}, warnings: [...] }
409   schedule_changed     404     403 preview_read_only
422   done_read_only | bad_dates | tasks_outside_milestone | has_tasks | invalid_assignee | not_an_assignee
      | nothing_to_change | date_out_of_range | beyond_agreed_date (only if `crossing` is absent on a re-send that still crosses)
```
- The web drag state machine (`drag.ts`, a pure reducer) works as follows:
  - **States:** `idle → pressed → dragging{mode: shift|start|end|row, deltaDays, targetRow} → dropped | cancelled`.
  - **Threshold:** 4 px.
  - **Snapping:** dayWidth.
  - **Escape** cancels.
  - A pointer leaving the timeline auto-scrolls at the edges (at most 1 day width per frame).
  - It outputs a `ChangeInput`.
- `change.svelte.ts` sends it through `mutate()` and handles each answer:
  - **Optimistic:** the bar stays in a "Saving…" state.
  - **`applied`:** refetch the window; toast with the warnings ("Asha is now double-booked 3–5 Dec with Nova stills · 2 others free then: Ravi, Meera").
  - **`needs_consent`:** open `ConsentDialog` ("Lumen film's plan waits for the client's confirmation. Moving Review 1 takes it back: you will send it again.", or "This also moves Lighting's end to 14 Dec."); Confirm re-sends with `accept`.
  - **`409`:** refetch and toast.
  - **`422`:** snap back, with a `FormMessage` sentence near the bar and an announcement in a polite live region.
- `ChangeDialog.svelte` is the keyboard alternative (D14) and replaces S1's details popover.

- [ ] **Step 1: Failing tests.**
  - domain:
    - `shift_moves_tasks_with_the_milestone`;
    - `resize_cannot_strand_tasks`;
    - `task_outside_grows_the_milestone_with_consent`;
    - `grow_that_crosses_is_a_crossing`;
    - `client_facing_on_sent_plan_needs_consent`;
    - `confirmed_plan_inside_agreed_is_free`;
    - `earlier_is_always_free`;
    - `done_is_read_only`;
    - `cannot_cross_agreed_date_by_any_change` (table over every change kind; `crossing` set, no `DatePlan` writes).
  - db `schedule_change.rs`:
    - `shift_with_tasks_is_all_or_nothing` (a failure injected after the milestone write, through a constraint, rolls back the tasks);
    - `expected_mismatch_is_changed`;
    - `concurrent_changes_one_wins` (two connections; one Applied, one Changed);
    - `needs_consent_writes_nothing`;
    - `reassign_one_of_several_assignees`;
    - `milestone_with_tasks_cannot_be_reassigned_whole`;
    - `reassign_releases_last_assignment`;
    - `cannot_assign_ended_freelancer`;
    - `assign_from_tray_and_unassign_to_tray`;
    - `warnings_name_double_booking_and_holiday`;
    - `audit_has_before_after_and_source`.
  - api `schedule_change.rs`:
    - `needs_schedule_edit_and_project_caps` (view-only custom role → 404; Lead without `task.assign` cannot reassign);
    - `preview_cannot_change_the_schedule`;
    - `client_gets_not_found`;
    - `forged_ids_from_another_project_are_404`;
    - `consent_round_trip`;
    - `409_on_stale_expected`.
  - vitest:
    - `drag.test.ts` (threshold, snapping at every zoom, Escape, row change only by person, the tray target, edge handles);
    - `change.test.ts` (answer handling: applied, needs_consent, 409, 422).
- [ ] **Step 2: Run** `cargo test -p domain schedule`, `cargo test -p db --test it schedule_change::`, `cargo test -p api --test it schedule_change::`, `npx vitest run src/lib/schedule`.
  - Expected: FAIL.
- [ ] **Step 3: Implement** the domain and db layers (Concurrency rule 1), the route, the web drag (pointer events with pointer capture; `touch-action: none` on bars only on fine pointers), the dialogs, and the tray drops. Who's free: a client-side helper over the loaded window, `freePeople(span)`, tested in `layout.test.ts`.
- [ ] **Step 4: Playwright** `schedule-change.spec.ts`:
  - `drag_moves_an_internal_milestone_and_its_tasks`;
  - `resize_end_and_snap_back_on_refusal`;
  - `drag_to_another_person_reassigns`;
  - `tray_to_person_assigns`;
  - `sent_plan_asks_before_moving`;
  - `double_booking_warning_after_move`;
  - `two_tabs_second_save_refreshes` (409);
  - `keyboard_alternative_for_every_drag` (keyboard only: move, resize end, reassign, assign from the tray, unassign; asserts the same server state as the pointer tests);
  - `phone_list_change_dialog`.
- [ ] **Step 5: Run** all S1 and S2 subsets, `npm run check`, and Playwright with lane D's offsets.
  - Expected: PASS; clippy clean.
- [ ] **Step 6: Commit** `feat(schedule): drag, resize and reassign within the planning rules, keyboard Change dialog, consent, double-booking warnings`.

### S3: Crossing agreed dates (Opus, lane D)

**Files:**
- Modify:
  - `crates/domain/src/schedule.rs` (the full re-check helper);
  - `crates/db/src/schedule_change.rs` (`CrossingChoice`);
  - `crates/api/src/routes/schedule.rs`;
  - the S2 web files;
  - `web/src/lib/project/MilestoneCard.svelte` (only the `id` anchor, if missing).
- Create:
  - `crates/db/tests/it/schedule_crossing.rs`;
  - `crates/api/tests/it/schedule_crossing.rs`;
  - `web/src/lib/schedule/{crossing.ts, crossing.test.ts, CrossingDialog.svelte}`;
  - `web/tests/e2e/schedule-crossing.spec.ts`.
- Register: test `main.rs` lines; contract; `errors.ts`.

**Interfaces:**
```rust
// db/src/schedule_change.rs
pub enum CrossingChoice { Ask { reason: String }, Record(Agreement) }
// change(): crossing present in the plan →
//   no choice       → NeedsConsent { crossing: Some(info), .. }  (blocked: plan_sent / request_pending)
//   Ask             → date_changes::request(Move(wanted)); dates not applied; assignee part applied; Applied { requested: Some(id) }
//   Record(a)       → plan again with agreed = wanted (must pass fully) → date_changes::record_agreed_change(Move(wanted), a)
//                      → apply the dates → Applied { recorded: Some(id) }; any refusal writes nothing
```
```
body.crossing = { mode: "ask", reason } | { mode: "record", agreed: AgreementBody }
caps: ask → date_change.request; record → date_change.request + client_decision.record (identical 404 otherwise)
needs_consent.crossing = { milestone, milestone_name, agreed, wanted, blocked?, can_request, can_record }
422 adds: plan_sent | request_pending | dates_out_of_order | earlier_than_planned_end | invalid_reason | Plan 3B agreement codes
```
- `CrossingDialog.svelte`:
  - title "Past the client date";
  - text: "Lighting review's client date is 12 Dec. You moved its end to 14 Dec.";
  - choices: **Ask the client** (a reason field, required, "The client sees this reason"), **They already agreed: record it** (opens `recordDecision()` with the summary "The client agreed to move Lighting review from 12 Dec to 14 Dec" and the confirm label "Record and move"), and **Cancel**, which snaps back;
  - secondary help (Q5): "Or keep the date: free on 3–5 Dec: Ravi, Meera" (a select to reassign, which sends a change without dates) and "Split it into tasks →" (to `/projects/{id}#milestone-{mid}`);
  - blocked states, each with its sentence and a link to the project page;
  - choices the person may not make are not shown.
- After an Ask, the bar shows "Waiting for the client: → 14 Dec" (S1's pending marker).
- After the client approves (D6), the bar's tooltip reads "Client agreed 14 Dec: you can now extend this".

- [ ] **Step 1: Failing tests.**
  - db `schedule_crossing.rs`:
    - `ask_raises_a_move_request_and_keeps_dates`;
    - `ask_applies_the_assignee_part`;
    - `record_moves_agreed_then_dates_atomically` (one transaction: the agreed date, the planned dates and the tasks shifted; one record; one history row `date_change_approved` with `on_behalf`; audits `date_change.requested`, `date_change.approved` and `milestone.updated` with source `schedule`);
    - `record_refusal_writes_nothing` (`dates_out_of_order`, a bad agreement, and a stale `expected`: no record row, no request, no history, no move);
    - `blocked_when_plan_sent_or_request_pending`;
    - `task_crossing_through_its_milestone` (a task grown past the milestone's agreed date: record moves the milestone's agreed date and grows the milestone, with consent);
    - `client_decide_and_schedule_record_race_one_wins` (a client approving a pending request while a Lead records through the schedule: `request_pending` or one decision).
  - api `schedule_crossing.rs`:
    - `crossing_needs_the_capabilities` (Lead without `client_decision.record`: `can_record = false`, and a forced record is 404);
    - `artist_and_client_get_404`;
    - `preview_cannot_record`;
    - `no_client_login_project_can_record` (project C);
    - `crossing_info_is_studio_only`.
  - vitest `crossing.test.ts` (which choices show for which caps and `blocked`; summary wording).
- [ ] **Step 2: Run** the new modules plus `schedule_change::`, `recorded_decisions::` and `record_decisions::` (Plan 3B's suites, to prove nothing of 3B changed).
  - Expected: FAIL for the new modules only.
- [ ] **Step 3: Implement** (Concurrency rules 2 and 3). The record path calls `domain::on_behalf::validate_agreement` with the project's creation day in IST (`db::on_behalf::project_created_ist`), like Plan 3B's route.
- [ ] **Step 4: Playwright** `schedule-crossing.spec.ts`:
  - `drag_past_client_date_offers_two_choices`;
  - `ask_the_client_leaves_bar_and_shows_waiting`;
  - `record_moves_bar_and_diamond_and_tooltip_says_recorded`;
  - `cancel_snaps_back`;
  - `artist_lead_without_record_sees_only_ask` (a custom role);
  - `keyboard_crossing_from_change_dialog`;
  - `sent_plan_crossing_is_blocked_with_sentence`.
- [ ] **Step 5: Run** all schedule subsets plus Plan 3B's `recorded_decisions::`, `record_decisions::`, `history::`, then `npm run check` and Playwright (all schedule specs).
  - Expected: PASS; clippy clean.
- [ ] **Step 6: Commit** `feat(schedule): crossing a client date asks the client or records their agreement, atomically with the move`.

### S4: My work (Sonnet, lane E)

**Files:**
- Create:
  - `crates/domain/src/my_work.rs`;
  - `crates/db/src/my_work.rs`;
  - `crates/api/src/routes/my_work.rs`;
  - `crates/db/tests/it/my_work.rs`;
  - `crates/api/tests/it/my_work.rs`;
  - `web/src/lib/work/{types.ts, labels.ts, labels.test.ts, WorkList.svelte, WorkItem.svelte}`;
  - `web/src/routes/(app)/my-work/{+page.server.ts, +page.svelte}`;
  - `web/tests/e2e/my-work.spec.ts`.
- Modify:
  - `crates/domain/src/capability.rs` (one row, `WorkStatusOwn`, Q1);
  - `crates/domain/src/can.rs` (`CATALOGUE_ROWS` 43 → 44);
  - `crates/db/src/roles.rs` (`ARTIST_CAPS`, one line);
  - `crates/db/migrations/0024_schedule.sql` (append the grant section);
  - `crates/api/src/test_support_schedule.rs` (seed My work states);
  - the `+layout.svelte` "My work" link (any studio user);
  - registration lines, contract, `errors.ts`.
  - Fix any test that counts capabilities or built-in role caps; the builder greps for `43` and `ARTIST_CAPS` in tests.

**Interfaces:**
```rust
// domain/src/my_work.rs
pub enum WorkGroup { Overdue, Today, ThisWeek, Later }
pub fn week_end(today: NaiveDate) -> NaiveDate;                          // Sunday of the ISO week, IST day in
pub fn group(end: NaiveDate, today: NaiveDate) -> WorkGroup;              // D15
// db/src/my_work.rs
pub struct WorkRow { pub item: ItemRef, pub project_id: ProjectId, pub project_code: String, pub project_name: String,
    pub milestone_id: MilestoneId, pub milestone_name: String, pub milestone_kind: MilestoneKind, pub name: String,
    pub status: WorkStatus, pub span: Span, pub agreed_date: Option<NaiveDate> }
pub async fn mine(conn: &mut PgConnection, me: UserId, limit: i64) -> Result<(Vec<WorkRow>, bool /* truncated */), sqlx::Error>;
pub async fn is_assignee(conn: &mut PgConnection, item: ItemRef, me: UserId) -> Result<Option<ProjectId>, sqlx::Error>;
```
```
GET /api/me/work            any active studio user; 404 for clients
200 { today, week_end, truncated, groups: [{group, items: [{kind, id, project: {id, code, name}, milestone: {id, name, kind},
      name, status, start, end, working_days_left, agreed_date?, can_set_status, links: {project, delivery?, versions?}}]}] }
PUT /api/me/work/tasks/{tid}/status        {status}   assignee + work.status_own on the project; existing task rules
PUT /api/me/work/milestones/{mid}/status   {status}   internal milestones without tasks only (`status_not_here` otherwise)
204 | 404 | 403 preview_read_only | 422 plan_not_confirmed | has_tasks | milestone_done | status_not_here
```
- 0024, S4 section: `insert into app.role_capabilities (role_id, studio_id, cap_key) select r.id, r.studio_id, 'work.status_own' from app.roles r where r.is_builtin and r.builtin_key in ('artist', 'freelancer') on conflict do nothing;`. Lead and Admin get it through re-seeding rules: Admin is a fixed set and is topped up. Lead's set is `AllStudioExcept`, so **existing** Lead roles also need the row: include `'lead', 'admin'` in the same insert (the Plan 3B D2 lesson: re-seeding never tops up Lead).
- The page is phone-first:
  - the group headings Overdue, Today, This week and Later, each with a count;
  - each item card has a project colour swatch and code (S1's `colour.ts`), the milestone and task name, dates with "5 working days left" or "2 days overdue", "◆ client date 12 Dec", the status buttons (`Not started` / `In progress` / `Done`, a radio group) when allowed, and the links;
  - empty state: "Nothing assigned to you right now."

- [ ] **Step 1: Failing tests.**
  - domain: `groups_flip_at_ist_midnight`, `week_end_is_sunday`, `group_table`.
  - db: `mine_lists_tasks_and_whole_milestones_not_split_ones`, `done_and_archived_left_out`, `limit_truncates_later`, `is_assignee_only_for_mine`.
  - api:
    - `my_work_is_only_mine` (another artist's items never appear; a client gets 404);
    - `artist_sets_own_task_status` (and a lead's milestone status rule: `has_tasks`);
    - `cannot_set_someone_elses_status_404`;
    - `review_and_delivery_milestones_not_settable_here`;
    - `preview_is_read_only`;
    - `builtin_roles_gain_work_status_own_custom_roles_do_not` (migration on existing roles);
    - `delivery_link_needs_final_upload`.
  - vitest `labels.test.ts` ("started 2 Dec", "starts Mon 8 Dec", "2 days overdue", working days left).
- [ ] **Step 2: Run** `cargo test -p domain my_work`, `cargo test -p db --test it my_work::`, `cargo test -p api --test it my_work:: roles_admin::`, `npx vitest run src/lib/work`.
  - Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Playwright** `my-work.spec.ts`:
  - `artist_sees_groups_in_order`;
  - `marks_task_in_progress_and_done`;
  - `delivery_item_links_to_delivery_page`;
  - `phone_375_no_horizontal_scroll`;
  - `keyboard_status_radio_group`.
- [ ] **Step 5: Run** the subsets, `npm run check`, and Playwright with lane E's offsets (800 / 5572).
  - Expected: PASS; clippy clean.
- [ ] **Step 6: Commit** `feat(work): My work grouped by due day in IST, artists update the status of their own work`.

### S5: Client fixes in My work (Sonnet, lane E; only after Plan 4 is on `main`)

**Files:**
- Modify:
  - `crates/db/src/my_work.rs` (merge fixes);
  - `crates/api/src/routes/my_work.rs`;
  - `web/src/lib/work/WorkList.svelte`;
  - tests `my_work.rs` (db, api);
  - `web/tests/e2e/my-work.spec.ts`.
- Create: `web/src/lib/work/FixItem.svelte`.
- May modify Plan 4's fixes query (`db::assignments::fixes_for`) **only** to add the on-behalf `via` and `agreed_on`, if Plan 4 did not include them.
- Merge `main` (with Plan 4) into `plan-05-schedule` first; regenerate the contract.

- [ ] **Step 1: Failing tests:**
  - `fixes_join_my_work_groups` (due by Plan 4's rule);
  - `recorded_feedback_reads_from_the_clients_call` (no client name; "From the client's call, 2 Dec");
  - `unrecorded_logged_comments_never_appear` (SQL and API);
  - `fix_card_deep_link_opens_the_frame` (Playwright: click → the review page at the comment).
- [ ] **Step 2: Run** them and see them fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the S4 and S5 subsets, Plan 4's `comments::` and `rounds::`, and Playwright `my-work`.
  - Expected: PASS.
- [ ] **Step 5: Commit** `feat(work): client fixes in My work with recorded-feedback wording and deep links`.

---

## The gate (lighter gate; one fix round)

### G1: One verification run (Sonnet)

- [ ] On `plan-05-schedule` with every slice merged (S5 if ready):
  - `cargo test --workspace --no-fail-fast`, in the background with output to a file; read the tail;
  - `cargo clippy --workspace --all-targets -- -D warnings`, with and without `--features test-endpoints`;
  - `cd web && npm run check && npx vitest run && npx playwright test` (lane D offsets).
  - Record the counts.
- [ ] Load the **big** fixture and record: API p50/p95 for 2-week, quarter and full-year windows; the DOM bar count at year zoom; and a 10-second scroll trace (the longest task). Compare with the budgets.
- [ ] Apply 0024 to a **copy** of the dev database (`pg_dump` into a throwaway container) and check: the indexes exist; existing built-in roles gained `work.status_own`; custom roles are untouched.

### G2: Three reviewers and one browser QA pass (in parallel; at most 3 heavy agents with Plan 4)

- [ ] **Reviewers (Opus, read-only)**, each with the spec, this plan, the Review Focus and the branch diff. Each writes `.superpowers/sdd/review-plan-05/<lens>.md` with a verdict and IDs:
  - **S security:** capabilities on every route, including the crossing's double capability; identical 404s; preview; RLS for an Assigned-scope schedule viewer; names; client reachability; the agreed-date guarantee (Review Focus 1, 2, 4, 5).
  - **C correctness:** locking and races, all-or-nothing writes, the record crossing's transaction, the overbooking sweep, IST and calendar maths, the query limits and indexes against the big fixture, refetch loops (Review Focus 1, 3, 6, 7, 8).
  - **P product:** the owner decisions met, every sentence, the crossing dialog's honesty, double-booking legibility, My work grouping, phone list, WCAG 2.5.7 by keyboard and single taps, Plan 3B's Plan 5 notes all met (Review Focus 9).
- [ ] **Browser QA (Sonnet)**, one tester on the small and big fixtures. It writes `.superpowers/sdd/plan-05-qa/REPORT.md` with steps, severity and screenshots. It covers:
  - desktop 1280 and 1920: by person and by project, every zoom, drag, resize, reassign, tray, consent, both crossing choices, two tabs at once;
  - keyboard only, the same flows;
  - phone 375×812 (`chrome` with mobile emulation, plus WebKit for layout): the list and the Change dialog;
  - an artist's My work;
  - the accessibility tree of bars and dialogs.

### G3: One fix round (model by finding: Opus for backend and concurrency, Sonnet for web)

- [ ] Merge the reviewer and QA reports, keeping duplicates merged and IDs kept.
- [ ] Fix every Critical and Important item **test-first** (a failing Rust or Playwright test, then the fix). Schema fixes go in **0025**.
- [ ] The fix round's own test run is the only re-verification: the touched modules, clippy, `npm run check`, and the touched Playwright specs.
- [ ] Minors are deferred with a line in the record. Anything that needs a product decision goes to the owner and is **not** decided silently.

### G4: Record, spec amendment, README (Sonnet)

- [ ] `docs/superpowers/plans/2026-11-30-plan-05-record.md` covers:
  - what exists;
  - D1–D20, the rulings and the owner's answers;
  - the measured performance numbers;
  - QA and review results;
  - deferred items: live updates → Plan 7; notifications for assignments and schedule changes → Plan 7; production-scale performance check → Plan 8; per-project colour picker; creating or splitting tasks on the timeline;
  - **never verified here:** real phones; a real studio's year of data.
- [ ] Spec §7, marked "Changed (Plan 5)":
  - the schedule also has a by-project view and a list view on phones;
  - crossing a locked date offers "ask the client" or "record the client's agreement" (Plan 3B), plus "give it to someone free" and "split into tasks";
  - double-booking is a warning;
  - artists set their own work's status (Q1).
- [ ] README: the Schedule and My work features and the fixture endpoint for tests.
- [ ] Commit `docs: Plan 5 record, spec amendment and README`. Do not merge into `main`: the orchestrator merges in the order set in Task 0 Step 3.

---

## Living next to Plan 4 (shared files and merge rules)

- **Shared, append-only files** (both plans add lines; the second merge keeps both):
  - `crates/domain/src/lib.rs`;
  - `crates/db/src/lib.rs`;
  - `crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}`;
  - `crates/{db,api}/tests/it/main.rs`;
  - `crates/api/tests/it/openapi.rs` (route list);
  - `web/src/lib/admin/errors.ts` (Plan 5 keeps its codes in one block headed `// Plan 5: schedule and My work`).
- **Generated:** `web/src/lib/api/{openapi.json, schema.d.ts}` are never hand-merged. After any merge, run `npm run gen:api` and commit the result. `openapi_lists_all_routes` must pass.
- **`+layout.svelte`:** Plan 5 adds two nav links. Plan 4 does not list this file. If Plan 4's T15 does change it, keep both.
- **Functions Plan 5 calls from Plan 4's files** must keep their signatures, or the second merge adapts the call sites. These are: `milestones::{get, lock_project, apply_effect, ensure_member}`, `tasks::{get, set_status}`, `milestones::set_status`, `date_changes::{request, record_agreed_change, RequestInput, Asked}`, `project_people::{release_if_unassigned, all_assignable}`, and `planning::{milestone_edit_effect, check_task_window, is_working_day, today_ist, MilestoneFacts}`. Plan 4's T2 changes `ProjectFacts` only, which Plan 5 never constructs (D11).
- **Migrations:** Plan 4 has 0022/0023 and Plan 5 has 0024/0025. Neither references the other's objects. Merge order follows Task 0 Step 3.

## Contracts for later plans

- **Plan 6 (client home):** nothing from the schedule reaches clients. A move request raised from the schedule is an ordinary date-change request, so "Needs you" and "Approve date change" work unchanged. A recorded crossing is an ordinary Plan 3B history entry.
- **Plan 7 (notifications and live updates):**
  - Events derive from the audit actions with `data.source = "schedule"`:
    - an assignee change → "assigned to you" for the new assignee;
    - a shift or resize of someone's work → "your dates changed" for its assignees, batched per person per 10 minutes;
    - a newly double-booked person → the Leads (once a day per interval, never the artist).
  - Live studio channels replace the 60 s refresh. A schedule channel carries project ids whose bars changed; the client refetches its window.
- **Plan 8 (hardening):**
  - Re-measure the budgets on production hardware with a realistic year of data.
  - Consider a materialised booking table if the sweep shows in traces.
  - The audit viewer filters `source = schedule`.
  - Rate-limit `schedule/change` (bursty dragging is normal: 10 per second per user).

## Open questions for the owner (ask in one batch before S1; recommendations in bold)

1. **Can artists mark their own work In progress or Done from My work?** Today only Leads can change statuses (artists lack `task.edit`). **Recommendation: yes**, through a new narrow capability, "Update the status of my own work". It covers their own tasks and internal milestones only; review milestones finish by the client's approval and delivery by release. Artists and freelancers get it by default; custom roles can be given it. (D16)
2. **When the client approves a move the studio asked for, should the bar extend by itself?** The approval moves the client date; the planned end the lead dragged to was not kept. **Recommendation: no.** The client date moves, the bar says "Client agreed 14 Dec: you can now extend this", and the lead drags once more. It is simpler and never surprises a lead who re-planned in the meantime. Auto-extend would need a schema change after Plan 4 lands. (D6)
3. **Does a client-review milestone count toward double-booking for its whole window?** An artist's review milestone often includes days spent waiting on the client. **Recommendation: yes, count everything assigned and not done.** It is simple and predictable, and the lead can split the milestone into tasks to show the real working days. The alternative (review milestones never count) could hide real clashes. (D8)
4. **Dragging a milestone that has tasks moves its tasks with it, and dragging a task outside its milestone grows the milestone (after a confirmation).** **Recommendation: yes to both.** The alternative is to refuse both, which forces the lead to the project page for every such change. Tasks shift by calendar days, so a task keeps its weekday pattern, and bars that land on a holiday get a warning. (D3)
5. **The spec also offers "give it to a free artist" and "split into tasks" when a move hits a client date.** You named "ask the client" and "record the client's agreement". **Recommendation: keep both spec offers as small secondary links** in the same dialog ("free on 3–5 Dec: Ravi, Meera" and "Split it into tasks →"). They are cheap and helpful, and they never move the client date. (D5)
6. **Finished work on the timeline:** should done bars show (greyed, read-only), or be hidden by default? **Recommendation: show them greyed with a "Hide finished" toggle, off by default.** The lead then sees what happened in the past weeks, and finished work is never draggable. (D2)

## Self-review (done while writing)

- **Owner decisions covered:**
  - timeline by project and by person (S1);
  - My work (S4, S5);
  - drag rules: internal free (S2), agreed dates never crossed, ask or record (S3, D5);
  - keyboard alternative for every drag (D14, S2 `keyboard_alternative_for_every_drag`, S3 `keyboard_crossing_from_change_dialog`);
  - overbooking warns and never blocks (D8, S1, S2);
  - studio calendar and IST (D9, S1, S4);
  - parallel with Plan 4 with disjoint files and migrations 0024/0025 (Global Constraints, Living next to Plan 4, D20);
  - vertical slices with models and lanes (merge table);
  - lighter gate (G1–G4);
  - performance limits, indexes and windowing (D12, budgets table, S1 tests, G1);
  - phone list fallback (D13).
- **Plan 3B notes for Plan 5:**
  - locked dates with "how agreed" tooltips (D7, S1);
  - "They already agreed: record it" through `record_agreed_change`, never any other way (D5, S3);
  - My work with recorded-feedback wording and unrecorded logged comments hidden (D17, S5);
  - delivery tasks link to the Delivery page (D15, S4);
  - counters right without a client login (D11, S1 `turn_counts_right_without_client_login`).
- **Type consistency:** `Span`, `ItemRef`, `Booking`, `Overbooking`, `Consent`, `Crossing`, `DatePlan`, `ChangeInput`, `ChangeOutcome`, `Warning`, `CrossingInfo`, `CrossingChoice`, `WorkGroup` and `WorkRow` are defined once (S1, S2, S3, S4) and used verbatim after. The new error codes are `bad_window`, `window_too_large`, `schedule_too_large`, `schedule_changed` (409), `done_read_only`, `not_an_assignee`, `nothing_to_change` and `status_not_here`; existing codes are reused with their current sentences.
- **Biggest risks to watch:**
  - the record crossing's single transaction around Plan 3B's function (S3 atomicity tests);
  - a drag reducer that diverges from the server rules (the server always decides; the reducer only previews);
  - DOM size and refetch loops at year zoom (S1 Playwright bound, G1 trace);
  - the out-of-order migration merge (Task 0 Step 3);
  - Plan 4 changing a called signature (the second merge adapts call sites).

---

## Owner answers (30 Nov) — binding
1. Artists set status of their own work from My work: **yes**, own tasks and internal milestones only (new narrow capability).
2. Moving a milestone carries its tasks; dragging a task outside its milestone stretches the milestone after a confirmation: **yes to both** (never crossing an agreed client date).
3. When the client approves a requested move, the bar **extends automatically** (the milestone's planned end moves to the newly agreed date) — Plan 5 implements this in its own module, calling into the decide path without editing Plan 4's files; coordinate the hook with Plan 4's merge order.
4. Finished work: **greyed with "Hide finished"**, never draggable.
5. Overbooking: **client-review windows do not count** as the artist being busy (other open assigned work does).
6. The crossing prompt also offers **"give it to someone free" and "split into tasks"** as small secondary links.
