# Sales redesign, roles and statuses — design and build plan (10 Dec 2026)

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development
> (recommended) or superpowers:executing-plans. This document fixes the decisions; the
> implementer expands each part into task briefs with tests first (TDD), as in the sales CRM
> plans of 8 Dec.

**Goal:** make the sales area easy for reps and the sales lead to use, consistent with the rest
of the portal, with one role per person and editable statuses, and ready for Exotel.

**Why:** the owner's audit of 10 Dec ("settings is crammed", "no back button", "numbers and
imports are broken", "not consistent with the rest of the website", statuses and roles) and two
audits by the controller with sample data: 34 screens, then four journeys (rep's day, lead's
morning, leave cover, won deal) on desktop and phone.

**Evidence (screenshots):** `E:\Xplorazzi\project-management-cgi\ux-review\sales-audit-10-dec\`
(screens) and `…\journeys\` (each step of J1–J4, desktop and phone).

**Spec this builds on:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md`. Where this
plan differs, this plan wins (owner, 10 Dec).

## Owner decisions (10 Dec 2026, verbatim intent)

- "do all this yourself … implement it": every finding below is approved to build.
- Roles: "one role each and lets call lead a Lead Artist so sales lead does not get confused".
- PR #20 (5 tries then reshuffle, Later today, WhatsApp after email, closure hand-over): "Yes,
  merge it first"; the redesign is built on top.
- Roll-out: "One release at the end". Nothing is merged to main or deployed until the owner
  says so (PR #20's merge is the one exception, approved above).
- Exotel values: the owner supplies them; nobody prints them. They are in a file outside every
  repository for the owner to copy to the server.
- Earlier decisions still stand: settings (quick buttons, target, reasons) are the sales
  lead's to set; park after the second rep's tries; never call a live provider in tests.

## Global constraints

- No native browser controls in the sales area or anywhere in the app: no `<select>`,
  `<datalist>`, `type="time"`, `type="date"`, visible `type="file"`. Use `Select`,
  `SuggestInput`, `DatePicker`, a time `Select` (`$lib/admin/hours.ts`), and the drop zone
  pattern of `projects/new` / `BriefFiles`. Extend `lib/sales/kit-guard.test.ts` to enforce it.
- One main (orange) button per view; a side panel or dialog is its own view.
- Lists are `List` / `ListRow` (boxed), not hand-made tables or rows. A real data grid
  (Numbers) may stay a table but takes one shared table style in `ui-kit.css`.
- Checkboxes and radios: one shared style in `ui-kit.css` (aligned to the text line); delete the
  eight per-file `.check` styles. On/off settings use `input.switch`.
- Reordering is "Move up" / "Move down" in the row's "…" menu, as milestones do; no "Up" /
  "Down" button pairs.
- A status is always shown by its name ("Call back"); the code ("CB") may follow in small text.
  Never the raw code alone, never "UNKNOWN".
- Option rows never wrap a label onto a second line at 1280 px; at phone width they stack.
- Every string in plain words; sentence case; no exclamation marks.
- Rust: `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`. Web:
  `npm run check`, `npx vitest run`. New `security definer` functions go in the list in
  `crates/db/tests/it/rls.rs`. Migrations are expand-only; record the real release order in
  `crates/db/tests/it/upgrade_order.rs` (main has released 0080–0087 after 0051–0067).
- Never read or print `deploy/.env`. Never call Google, Exotel, Meta or Apollo in tests.

## Part 0 — base

1. Bring `claude/sales-followups` (PR #20) up to main (14968af), settle the migration order,
   run its tests, merge it into main.
2. Fix what is still red on main's CI (run 14968af): `preview_as::preview_as_a_role_reads_the_
   app_with_that_roles_caps_read_only` and `admin.spec.ts:47`, `:196` (they expect the role
   name "Artist"; the fixtures' artist is "Artist (limited)", see
   `StudioFixture::limited_artist`), and `sales-calling.spec.ts:110`. `media-review.spec.ts:352`
   is the known 3D flake.
3. Branch `claude/sales-redesign` from the result. Everything below lands there; one PR.

## Part 1 — roles: one role per person

- A person holds exactly one role: Admin, Lead Artist, Artist, Freelancer, Sales lead, Sales
  rep, or a custom role. Sales roles are ordinary roles: the same Role dropdown in Admin >
  People and in the invite dialog, listed in Admin > Roles, changed like any other role (the
  person's sessions end, as today).
- The "sales role is changed on the Sales team page" path goes away, and so does "sales access
  beside a studio role" in the product. How it is stored is the builder's call (keeping
  `app.sales_grants` behind one API is fine) as long as the database refuses a non-Admin
  holding both.
- Admin keeps every sales right and sees every sales tab. An Admin can take leads: a "Takes
  leads" switch per Admin under Sales settings > Team (off by default). On: they appear among
  the reps, get a Today list and can be given leads.
- Migration for people who hold both today: Admin stays Admin (and gets "Takes leads" if they
  owned leads); anyone else keeps the sales role and loses the studio role.
- Live counts (server session, 10 Dec 2026, read-only): the only people holding both are 2
  Admins with the Sales lead role; nobody holds a sales role alone; 16 of the 17 leads are
  owned by an Admin and 1 has no owner. So on the live studio the migration turns "Takes
  leads" on for those 2 Admins and removes their extra sales grant; no lead changes owner.
  The general rule above still has to hold for any other studio.
- The built-in studio Lead role is named "Lead Artist": seed name, a migration that renames
  it where it is still called "Lead", and every string in the web and in notifications that
  names the role ("a Lead" → "a Lead Artist"). `builtin_key = 'lead'`, code identifiers and
  "Sales lead" do not change.
- Freelancers: unchanged (never a sales role, never more than the Freelancer list).

## Part 2 — statuses

- The code is a field: shown and editable on every status, suggested while the name is typed
  on a new one (initials, at most four letters: "Hot prospect" → `HP`; if taken, add a digit),
  always editable by hand. Rule: 1–12 of A–Z, 0–9, `_`; unique in the studio.
- Changing a code renames it everywhere it is stored (people, quick buttons, rules), in one
  transaction. Old timeline entries keep the words they were written with.
- Any status can be deleted except the eight the tool relies on (UNKNOWN, NR, RE, NNF, MS, CO,
  DC, FU): those can be renamed, re-coded and hidden. Deleting a status people are on asks "Move
  its N people to…" and moves them in the same transaction; the timeline of each records it.
- UI: `List` rows; name and code fields, lane, "Needs a date", "Quick button", "Hidden" in a
  row menu or a small edit panel (not three checkboxes per row); reorder in the "…" menu.

## Part 3 — the rep's screens

Mockup the owner saw: lead screen with Back, a visible Call button, the next step at the top,
history on the left, the after-call form on the right.

**Lead page**
- Header: "← Back" (Part 6), name, status by name, job title, company (link), local time only
  when it differs from the rep's. Actions: **Call +91 …** (the page's main button; dials the
  main number; "Call from my phone" where browser calling is not available), WhatsApp, Email,
  "…" (Book meeting, Send brochure, Move to…, Add a number, do-not-contact switches).
- A summary row: next step (status + follow-up date/time or meeting), tries ("2 of 5"), last
  note. A booked meeting is shown here with Move / Cancel.
- Body: History (timeline, newest first; status changes by name) beside the outcome form.
  Contact details, company and its people, calls, WhatsApp and email are tabs under it; details
  are edited there, not at the top.
- There is one place to set a status: the outcome form. The separate Status section goes.

**Outcome form (replaces the floating wrap-up card)**
- Part of the page (right column; on a phone a sheet over the page that cannot be dismissed
  until saved, as today's rule). After a call it opens by itself with focus in it; it can also
  be opened by hand ("Log an outcome") without a call.
- "What happened?": the quick statuses by name, "More" for the rest. Not connected: one press
  "No answer" keeps today's behaviour (NR, counts the try, retry date), with Call again,
  WhatsApp instead, Call back on….
- Follow-up chips: Later today (PR #20), Tomorrow, 3 days, Next week, Pick; time is a `Select`.
- Remark, Send brochure (and its WhatsApp follow-up, PR #20), Book meeting, **Save and next**.
- Toasts never cover the form (they sit above the page bottom, clear of it) and are cleared
  when the next lead opens.
- Keys while the form has focus: 1–6 pick a quick status, T tomorrow, L later today, Ctrl+Enter
  save and next, Esc is ignored while unsaved. Show the keys as small hints on desktop.

**Today**
- One queue in call order with section headings only where there is something (no empty
  boxes): Late and due, Call back at a set time, Try again, Fresh.
- Row: name, company, status by name, last note (one line), tries, their local time only when
  it differs; a Call button per row. Pressing the row opens the lead.
- "Start calling" opens the first lead and dials it. Header: "18 of 50 called" with a thin
  progress bar.
- "Done today" (folded): who was called today and what was set, so a rep can go back to one.
- The phone status pill (Ready / On call) lives in the top bar beside the bell, never over the
  page content.

## Part 4 — Sales settings

- One section per page with a menu on the left (a row of tabs on a phone): Statuses, The day,
  Team, Calling, WhatsApp, Email and meetings, Team board, Reasons. Addresses
  `/sales/settings/<section>`; `/sales/settings` opens the first the person may see.
- Each section: one Save at the foot (sticky), or saves in place where it is a list. Fields
  follow `Field` widths; number fields are short; help text under the field.
- Leave cover moves out of settings to Team (Part 5).
- Calling shows, by name only, which server settings are missing when calling is not set up
  ("Missing on the server: EXOTEL_VOIP_API_KEY, …"), and the page stops requesting
  `/api/sales/calling/config` when calling is off (today every sales page logs a 404).

## Part 5 — the sales lead's screens

- **Team:** boxed list. A row's "…" menu: Cover for leave, Move their leads to…, Open their
  day. "Behind on follow-ups" links to that rep's late list. Alerts use the shared notice
  style, not a bare "!".
- **Parked:** toolbar on one line (labels above the controls); list in `List`.
- **Imports:** the drop zone; after reading the file, the summary ("26 new, 1 already here, 2
  without a number, 1 to review"), list name and **Start import** come first; the column
  mapping is folded ("All 23 columns recognised · Check") and opens by itself only when a
  column was not recognised. Fix the sideways scroll at phone width.
- **Numbers:** fix the Days / Cut by overlap; filters in one row; the table in the shared
  table style.
- **People:** rows open by the name (no "Open" button); filters stay one row; Country is a
  `Select` of the countries in use.

## Part 6 — the same patterns everywhere (sales and studio)

- **Back:** `PageHeader` gains a real back link, "← Back to <place>", in place of the small
  grey parent word. It goes back to where the person came from inside the app (the previous
  page, when it is one of ours) and to the parent on a direct link. Used on every detail page:
  lead, company, import, project (Home), role, a person's data, Help sub-pages, New project,
  Settings. The review room keeps its arrow in the top bar. Inbox's "Back to the list" uses
  the same component.
- Shared controls as listed under Global constraints; replace the one-offs in sales and any
  found in the studio.
- Request limit: find why `/sales/today` got a 429 during J3 (quick tab changes) and fix the
  cause (duplicate loads or a limit that is too low for normal use).

## Part 7 — verification

- Unit tests with each change; update the sales browser specs to the new screens.
- `SALES_QA=1 npx playwright test sales-qa` (J1–J5, desktop and phone) passes; its screenshots
  go to the controller, who compares them with the audit.
- Affected server, database and browser tests pass locally (targeted, not the hour-long full
  suite unless the owner asks); CI on the PR is green apart from the known 3D flake.
- One PR from `claude/sales-redesign`. No merge and no deploy without the owner's word.

## Review focus (what tests may miss)

1. A person who held both a studio role and a sales role before the migration: they keep
   access to their leads and nothing they owned is orphaned.
2. Renaming a status code while a rep has an unsaved outcome form open: the save is refused
   with a plain sentence or lands on the renamed status, never on a dangling code.
3. Deleting a status that a retry rule, quick button or import mapping refers to.
4. An outcome left unsaved when the rep reloads or signs in on another device: it is still
   asked for (today's rule), in the new form.
5. Back from a lead opened in a new tab or from a notification link: it goes to the parent,
   never to a blank page or out of the app.
