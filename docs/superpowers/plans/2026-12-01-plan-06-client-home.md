# Plan 6: client home and progress

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan slice by slice. Steps use checkbox (`- [ ]`) syntax for tracking. The plan is built as **vertical slices**: one agent builds one slice end to end (domain, db, API, web, tests) on a **long-lived lane** worktree. Slices merge into `plan-06-client-home` in the order of the merge table. The model for each slice is named in its heading: **Sonnet by default, Opus only for genuinely complex backend work**. **Plan 6 runs in parallel with Plans 7 and 8.** The shared files and the merge rule are under "Living next to Plans 7 and 8".

**Goal:** A client answers "where is it, what's next, is it waiting on me?" from one screen.
- **The client home** (phone first, mockup A) lists **"Needs you"** at the top: every action waiting on the client across all their projects, one big button each. Below it, **Your projects**: one card per project with its progress line. Below that, the **recent decisions** across their projects.
- **The client's project page** gains:
  - the project's studio **contact** ("Your contact: Lena", with Email and WhatsApp buttons);
  - **Next from us**;
  - **Latest seen**;
  - the finals the studio **took back**, with date and reason;
  - the **last 5 history entries**, then "See all history".
- **"Your action"** on the project page and **"Needs you"** on the home come from **one server rule**. An item disappears the moment it is done in the portal **or recorded by the studio**.
- The studio note gets **"Also send to the client"**. Plan 6 records that intent; Plan 7 sends it.

**Architecture:**
- **Pure rules** live in two new domain modules:
  - `domain::needs_you`: what waits on the client, who can act on it, and the order.
  - `domain::progress`: Next from us and Latest seen.
- **db:**
  - `db::client_progress` loads the facts by **calling the existing loaders**: `plans::current_for_client`, `date_changes::list_client`, `review_state::for_project`, `milestones::list_client`, `finals::list_client_withdrawn` and `history::page`. Their rules, such as the draft-plan privacy (P-14) and the client review states, therefore stay where they are.
  - `db::contact` holds the project contact.
- **One migration, 0026** (S2): the contact column, its default trigger and backfill, the WhatsApp number shown to clients, the note's `send_to_client` flag, and the client-safe `app.project_contact()` function. **0027** is for the fix round.
- **API:**
  - `GET /api/projects/{id}/progress` (client only) and `GET /api/me/home` (client only) are read-only, one read-only transaction each.
  - `GET|PUT /api/projects/{id}/contact` (studio).
  - `PUT /api/projects/{id}/note` gains `send_to_client`.
  - `PATCH /api/admin/users/{id}` gains `client_whatsapp`.
- **SvelteKit:**
  - The client branch of `/` becomes `ClientHome`.
  - `ClientProject.svelte` renders the server's items and the new sections.
  - New page: `/projects/{id}/history`.
- **Live updates** are Plan 7's job. Until then the pages load on navigation and reload on window focus (D18).

**Tech stack additions:** none.

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`:
- §2: the goal "Clients answer 'where is it, what's next, is it waiting on me?' from one screen"; the anti-goals on artist names and confidentiality.
- §3: client lead and client reviewer.
- **§6: the client progress view and the client home (mockup A).**
- **§8: the look, 375 px for every client flow, WCAG 2.2 AA.**
- §15: IST.

The gate's record task (G4) amends §6 with a dated "Changed (Plan 6)" note. Until then **this plan is the authority where they disagree**.

**Binding inputs:**
- `docs/superpowers/plans/2026-12-01-plans-6-8-owner-answers.md` (Plan 6 section).
- `docs/superpowers/plans/2026-11-30-future-plans-notes.md` §"Plan 6". Its points are requirements.

**Background reading:**
- Format and quality bar: Plan 5 (`2026-11-30-plan-05-schedule.md`).
- Lane and test conventions: `.superpowers/sdd/plan-05-schedule/agent-brief.md`. Task 0 copies it into Plan 6's brief with Plan 6's lanes, ports and migration numbers.
- The Plan 2 review lessons: `.superpowers/sdd/review-2026-11-30/REPORT-v2.md`. The bugs found most often were a rule enforced on one path only, actions shown that the API refuses, and saves that silently drop.
- The mockup: `../.superpowers/brainstorm/271-1795865332/content/client-home.html` (option A).

**Plan sequence:** 1 Foundation · 2 Projects and plans · 3 Media · 3B Client decisions recorded by the studio · 4 Review · 5 Schedule and My work · **6 Client home and progress** · 7 Notifications, live updates, reminders, digest (parallel) · 8 Hardening, audit viewer, decision export, VPS deploy, CI, alerts (parallel).

---

## Owner decisions, binding

From the owner's answers of 1 Dec 2026:
- **Studio contact.** The client's project page names the project Lead ("Your contact: Lena") with Email and WhatsApp buttons. Artist names stay hidden.
- **Studio note.** The Lead's one-line note shows on the client's project page. It is sent to the client **only** when the Lead ticks **"Also send to the client"**.
- **Recent decisions.** The client's project page shows the **last 5** history entries, then **"See all history"**. Recorded entries are marked **"On your behalf"**, with how, when and the note.

From the future-plans notes (requirements):
- **"Needs you":** an item disappears as soon as the studio records the decision. Nothing asks the client to do it again.
- **Recent decisions** appear on **the client home and the project page** (from `GET …/history`). Entries recorded on the client's behalf carry the "On your behalf" badge with how, when and the note, and never a studio person's name.
- **Wording for people who cannot act:** "A client lead confirms this here, or tells the studio, who records it for you." This covers reviewers, and every action the client side cannot take in the portal.
- **Projects without a client login:** the studio's Projects home shows them normally (it does already). A client invited later sees the **full history**, including everything recorded before they joined.
- **Withdrawn finals** show on the client's project page as "taken back by the studio on {date}: {reason}", not only on the Delivery page.

How we work (owner, binding for Plans 6–8):
- **Vertical slices.** One agent builds each slice from db to API to web. The model is chosen per slice: Sonnet by default, Opus only for genuinely complex backend work.
- **Agents write tests first.** They run their own crate modules plus vitest. They **write** Playwright specs but **do not run** the browser suite.
- **One verification pass per plan** runs every test (G1).
- **The gate:** 3 reviewers (security, correctness, product) plus 1 QA, then **one** fix round.
- **Migrations:** Plan 6 uses **0026**, and **0027** for its fix round. Plan 7 uses 0028/0029; Plan 8 uses 0030/0031.

## What earlier plans bind (do not re-decide)

- **Capabilities and responses:**
  - Code checks capabilities only through `domain::can`. Anything inaccessible is the identical 404.
  - Preview-as writes are `403 preview_read_only`.
  - Per-audience structs leave restricted keys **out**, not null.
  - New refusals are `422 {"error": code}`, each with a sentence in `web/src/lib/admin/errors.ts`.
- **What a client sees** (Plan 2 and Plan 3B):
  - `ProjectSummaryClient` and `MilestoneClientView` are the client's project and milestones.
  - `db::milestones::list_client` keeps the draft-plan privacy rule: a never-sent draft shows nothing, and a re-planned draft shows the last sent plan (P-14).
  - `db::projects::list_client` leaves archived projects out.
  - Health is judged on client-facing dates only.
- **Review states and client powers** (Plan 4):
  - `ReviewState` is `not_shared | with_client | with_studio | extra_pending | approved`.
  - `domain::review::client_powers` gives `comment`, `send`, `approve` and `request_extra`. A pending extra round is the studio's move, not the client's.
  - The client is **never told it is late**. The wording is "feedback was due Tue 2 Dec" (D21), never "overdue".
- **History** (Plan 3B D10, Plan 4 D41):
  - `GET /api/projects/{id}/history` is newest first, with pages of 200 through `?before=`.
  - Clients get `HistoryEntryClient`, which never contains the recorder.
  - The web wording is in `web/src/lib/project/history.ts`. The badge text is "On your behalf" (client) and "Recorded for the client" (studio).
  - History is **not** filtered by when a person joined.
- **Recorded decisions** (Plan 3B): the studio records with `client_decision.record`. The record, history row and audit entry are written in one transaction. Wording: "for the client" in the studio and "on your behalf" to clients, never "override" or "proxy".
- **Saves and dialogs:** every save goes through `mutate()`. Dialogs come from `confirmAction`, `recordDecision`, `toast` and `FormMessage`. Focus returns to the trigger.
- **Layout and accessibility:** client flows work at 375 px with no horizontal scroll. Touch targets are ≥ 44 px. WCAG 2.2 AA applies, and colour is never the only signal. The orange accent is `#E26F26` (`--accent`).
- **Tests:**
  - One integration test binary per crate (`crates/{db,api}/tests/it/*.rs`, each registered with `mod x;`).
  - db tests run through `with_user` as `xp_app`; API tests use `tests/it/common`.
  - Playwright runs on the `chrome` channel. Specs use `import { API, WEB } from './stack'` and `test.use({ baseURL: WEB })`.
  - vitest covers pure TypeScript.

## Decisions made while planning (ledger them as rulings; each says what changes if it is wrong)

Decisions tagged **(Qn)** depend on an open question for the owner (end of this plan). They follow the recommendation until the owner answers.

- **D1 Who reads what.**
  - `GET /api/projects/{id}/progress` needs `project.view`, and `GET /api/me/home` needs a signed-in client. Both are **client-only**: a studio caller gets the identical 404, because the studio has its own project page and Projects home.
  - A **preview as a client person** is a client principal. It sees exactly what that person sees, including `can_act` (D3). Every write stays `403 preview_read_only`.
  - *If wrong:* one guard per route.
- **D2 What "Needs you" lists (`domain::needs_you`).** Per project, from live state only:
  - **Confirm the plan:** the project's plan is `sent`. Key: `confirm_plan:{project}:{snapshot version}`.
  - **Decide a date change:** each `pending` date-change request. Key: `decide_date_change:{request id}`.
  - **Review:** each review or Delivery milestone whose `ReviewState` is `with_client` with a `current_version`. Key: `review:{version id}`.
  - No other kinds. A pending extra round is the studio's move. Drafts are not a separate item: they are folded into the review item (D6).
  - **An item ends when its source stops listing it.** That happens through confirmation, a decision, approval or sent feedback in the portal, **or a recorded decision**, a withdrawn request, or an unshared version. There is no stored "done" flag that could drift.
  - **Archived projects have no items.**
  - *If wrong (another kind waits on the client):* one more source in `needs_facts`, one more `NeedKind`.
- **D3 Who can act, and the wording for those who cannot.**
  - Each item carries `can_act` and `can_finish` **for the caller**, computed by `domain::needs_you::powers_of(principal, project, send_mode)` from the caller's capabilities. Unlike `client_powers`, it does not blank a preview (D1).

    | Kind | `can_act` | `can_finish` |
    |---|---|---|
    | Confirm plan | `plan.confirm` | = `can_act` |
    | Decide date change | `date_change.decide` | = `can_act` |
    | Review | `comment` or `send` or `approve` | `send` or `approve` |

  - Copy for people who cannot finish (`web/src/lib/home/needs.ts`, the only place):
    - plan: "A client lead confirms this here, or tells the studio, who records it for you."
    - date change: "A client lead decides this here, or tells the studio, who records it for you."
    - review: "A client lead approves or sends the feedback here, or tells the studio, who records it for you."
  - On the home, items with `can_act = false` go into a muted group **"Waiting for your client lead"**, not under the orange "Needs you".
  - *If wrong (hide them):* one filter in `NeedsList.svelte`.
- **D4 Order.**
  - Within a project: the plan first (it blocks approving date changes), then date changes by `requested_at`, then reviews by `due_on` (none last), then plan position.
  - Across projects (home): by `urgency_on` ascending, which is `due_on`, or else `since_on` (the IST day it started waiting). Ties go by project name, then the within-project order.
  - The function is `domain::needs_you::sort_needs`.
- **D5 Where an item leads.** Every item carries an `href` built by the API:
  - plan: `/projects/{p}#plan`;
  - date change: `/projects/{p}#change-{id}`;
  - review: `/projects/{p}/versions/{v}`.
  - The project page gets the matching `id` attributes. The **same hrefs** are Plan 7's message links (contract).
  - Buttons on the home are links with the spec's verbs: "Confirm plan", "Approve date change" (or "Decide on the change" for remove or make-internal), and "Open the review". The decision itself is always taken on the project page or review page, with its existing dialogs.
- **D6 Review items.**
  - The line reads "Review Version 2 of Hero film · feedback due Tue 2 Dec", or "feedback was due …" once the day has passed. It never says "overdue" or "late" (D21).
  - `drafts` is included only when the caller can send. It adds "Your team has 3 draft comments waiting to be sent".
  - *If wrong:* `needs.ts` only.
- **D7 One rule on the project page.**
  - `ClientProject.svelte` stops computing "Your action" from three sources plus `clientActions()`. It renders `progress.needs_you` in server order.
  - The plan-confirmation and date-change **details and buttons** stay as they are, matched to their item by `subject_id`. Those are the plan's dates, the request's reason, the note field and the dialogs.
  - `clientActions` and its tests are deleted from `review-summary.ts`.
  - The heading:
    - "Nothing is waiting for you" when there are no items;
    - "Your action" when any item has `can_act`;
    - otherwise "Waiting for your client lead".
- **D8 The studio contact (owner decision; S2).**
  - A project has **one contact**: `projects.contact_user_id`, a studio user. It is shown to the client as "Your contact: {display name}", with **Email {name}** (`mailto:`) and **WhatsApp {name}** (`https://wa.me/{digits}`). Each button appears only when there is a value.
  - **Eligible:** an active studio user who is **not a freelancer** and holds `studio_note.post` on the project (in practice Lead and Admin). Checked through `domain::can` on that person's loaded principal.
  - **Default:** a 0026 trigger sets the creator on insert when the creator is eligible by role. 0026 also **backfills** existing projects from the `project.created` audit actor under the same rule. So `projects.rs` is not edited.
  - **The studio sets it** on the project page ("Client contact"), with `project.edit`. The picker lists eligible people by name, which needs `people.view_artist_names`; without it the setting is read-only.
  - **What the client reads:** only through `app.project_contact(project)`, a `security definer` function. It returns name, email and WhatsApp for a **visible** project whose contact is active and eligible, and nothing otherwise. Clients still cannot read `app.users` rows of studio people.
  - **No contact, or the contact is deactivated:** the client page shows no contact block. The studio page warns "No client contact: the client sees no name or buttons", or "{name} is deactivated: choose another contact".
  - *If wrong (several contacts):* a join table replaces the column; the client view becomes a list.
- **D9 The WhatsApp number shown to clients (Q1; S2).**
  - It is a per-person setting, `studio_memberships.client_whatsapp` (E.164, optional), set by an Admin on the People page (`users.manage`) as "WhatsApp number shown to clients".
  - It is **not** the sign-in phone (`users.phone`), which stays a sign-in identifier.
  - Email is the person's `users.email`.
  - *If wrong (use the studio's business number):* `project_contact()` returns the studio setting instead; there is one column less.
- **D10 "Also send to the client" (owner decision; S2).**
  - `PUT /api/projects/{id}/note {body, send_to_client?}`. The checkbox is **unticked by default and after every save**.
  - `send_to_client: true` is refused:
    - with an empty body (`422 nothing_to_send`);
    - when the project has no active client member (`422 no_client_login`; Plan 7's rule "never for projects without a client login");
    - while client notifications are not switched on (`422 note_sending_off`). See the next point.
  - **The intent is the row.** It is stored as `studio_notes.send_to_client = true` in the same transaction as the note and its audit entry (`studio_note.posted`, `data {cleared, send_to_client}`). Plan 7 turns it into a message (contract).
  - **Honesty until Plan 7 ships:**
    - a config flag `CLIENT_NOTIFICATIONS` (default `off`) gates the checkbox. While it is off, the checkbox is not shown and the API refuses the flag. Plan 7 switches it on when its sender is live.
    - The toast after a sent note says "Saved. It is sent to the client too.", and appears only when the flag was accepted.
  - *If wrong (always show the checkbox):* delete the flag check.
- **D11 Next from us (`domain::progress::next_from_us`; S3).**
  - It is the first milestone in plan order, among the client's milestones (`list_client`), that:
    - is client-facing (review or delivery);
    - is not done;
    - is not currently `with_client`.
  - It reads "Next from us: Layout review · Fri 12 Dec". A ◆ marks an agreed date. With no visible date it reads "date to be agreed".
  - A milestone `with_studio` (feedback sent) **is** next from us: the studio is making the new version.
  - With none, the section is not shown.
- **D12 Latest seen (`domain::progress::latest_seen`; S3).**
  - It is the review milestone whose `current_version` was shared most recently (`with_client_since` is the latest; ties go to the later position). It reads, for example:
    - "Version 2 of Hero film, shared 1 Dec · waiting on you";
    - "· with the studio";
    - "· approved 4 Dec";
    - "· approved by the studio on your behalf · agreed on a call, 4 Dec" (recorded).
  - It links to the version. No new query: it comes from `review_state::for_project`.
- **D13 Withdrawn finals (S3).** One line per final the studio took back and did not release again: "Final 1: Hero cut, taken back by the studio on 3 Dec: “{reason}”". It comes from `db::finals::list_client_withdrawn`, the Delivery page's source, and is shown in the progress section with `id="finals-withdrawn"`. It never names who withdrew it.
- **D14 Recent decisions and all history (owner decision; S3).**
  - The project page shows the newest **5** entries through the existing `History.svelte` (badge, how, when, note), then **"See all history"**, which links to `/projects/{id}/history`. The link appears only when there are more than 5.
  - The full page:
    - loads 200 at a time with "Show older" (the existing `?before=`);
    - gives every entry `id="entry-{id}"`;
    - follows a `#entry-{id}` deep link by loading older pages until the entry is found, at most 10 pages, then says "This entry is no longer available" (Plan 7's links land here).
  - The full history is no longer loaded on the client's project page. The studio's project page is unchanged.
  - *If wrong (another count):* one constant, `RECENT_HISTORY = 5`.
- **D15 The client home (mockup A; S4).**
  1. "Hi {first name}".
  2. **"Needs you · {n}"**: the orange box, one card per item with the project name, the item's line and one big button.
  3. "Waiting for your client lead" (muted, D3), when there are such items.
  4. **"Your projects"**: one card per project with name, health chip (text plus colour), progress line (D16), "Delivery Sat 6 Dec · Round 1 of 3" (`roundsUsedLine`), and "Needs you" as a text tag when that project has items.
  5. **"Recent decisions"**: the newest 5 entries across all their projects, each prefixed by the project name, through `History.svelte`.
  - With **one project and nothing waiting**, sections 2, 3 and 5 are omitted and the page is that project's card (spec §6).
  - Empty state: "You don't have any projects yet."
  - Archived projects are not listed, as today (`list_client`).
- **D16 The progress line on a card.**
  - A row of dots joined by a line, one per milestone in plan order, **every milestone including internal ones** (spec §6). Done is filled, the current one is ringed in orange, and the rest are hollow. The current milestone's name is shown as text: "Now: Lighting · 3 of 7 done".
  - The accessible form is an `<ol>` with each milestone's name and status, and `aria-current="step"` on the current one.
  - "Current" means the first milestone not done (the same rule as `ClientProject.svelte`). The server computes it once (`ProgressStep.current`), and the project page uses that value too.
- **D17 Invited later.** There is no filtering of history, needs or progress by join date. Test: `invited_later_sees_full_history` (S3), which covers a plan confirmed for the client and an approval recorded before the person was invited.
- **D18 Freshness until Plan 7.**
  - The home and the project page register `depends('app:client-home')` and `depends('app:client-progress')`, and call `invalidate` on `visibilitychange` to visible.
  - Plan 7's live updates call the same `invalidate` keys (contract).
  - After a decision on the project page, `mutate()` already reloads.
- **D19 Limits and performance.** See "Timeouts, limits and performance budgets". The home reuses the per-project loaders (rules live once) for at most **30** projects. Beyond that, `truncated: true`, and the projects not covered get a card without a progress line and the note "Open the project to see what waits on you". This is rare: a client normally has 1–5 projects.
- **D20 Audit.**
  - `project.contact_set` with `{before, after}` user ids.
  - `user.client_whatsapp_set` with `{changed: true}` (the number itself stays out of the audit data).
  - `studio_note.posted` gains `send_to_client`.
  - Reads are not audited.
- **D21 Migration 0026 only (S2), 0027 for fixes.**
  - 0026 references nothing created by 0028+ (Plans 7 and 8).
  - The note column is added with `add column if not exists`, so Plan 7's 0028 may add the same column the same way and either plan can merge first (sqlx applies lower unapplied versions: Plan 5 Task 0 ledger).

## Global Constraints (in addition to Plans 2–5, which all still hold)

- **Rules live once:**
  - "What waits on the client" is `domain::needs_you`, and nothing in the web recomputes it.
  - Next from us and Latest seen are `domain::progress`.
  - The draft-plan privacy rule stays in `db::milestones::list_client`, and Plan 6 calls it rather than copying it.
- **Per-audience:**
  - `ClientProgress`, `ClientHome` and `ContactView` are client shapes.
  - The only studio person a client can ever learn about is the project contact (name, email, client WhatsApp).
  - No artist name, studio id or recorder ever reaches a client. Tests scan every new client response for studio user ids.
- **The web never offers what the API refuses:**
  - `can_act` and `can_finish` come from the server.
  - The note checkbox shows only when `note_sending` and `client_logins > 0`.
  - The contact picker shows only with `can_set`.
- **No edits** to Plan 7's or Plan 8's files:
  - notifications and outbox modules;
  - the worker crate;
  - `deploy/`, CI and alert files;
  - the audit viewer routes;
  - migrations 0028–0031.
  - The shared files are listed under "Living next to Plans 7 and 8".
- **Client wording:**
  - "Needs you", "Your action", "Waiting for your client lead", "Your contact", "Next from us", "Latest seen", "taken back by the studio", "On your behalf", "See all history".
  - Never "overdue" or "late" for the client's own lateness.
  - Never "override" or "proxy".
- **Web:**
  - Svelte 5 runes, UI-kit wrappers only (`web/src/lib/ui`).
  - 375×812 with no horizontal scroll on every Plan 6 client page.
  - Buttons and links ≥ 44 px.
  - Visible focus; colour is never the only signal.
- **Test registration:** `mod` lines in `crates/{db,api}/tests/it/main.rs`. `openapi.json` and `schema.d.ts` are only **regenerated** (`npm run gen:api`), never hand-merged.
- **Migrations:** 0026 (S2 owns it); 0027 after the gate.

## Review Focus (what the gate's reviewers must try to break)

1. **A studio person leaks to a client.**
   - Try: call `app.project_contact()` for another studio's or another client's project; set a freelancer, an artist, a client user or a deactivated person as contact (directly through the API); read `progress` and `home` as a client and scan for any studio user id or other studio name; preview as a client.
   - Expected: only the eligible, active contact of a visible project; otherwise nothing.
   - Tests: S2 `contact_function_is_scoped`, `contact_must_be_eligible`, `deactivated_contact_disappears`; S1 `progress_has_no_studio_ids`.
2. **"Needs you" asks for something already decided.**
   - Try: record the plan confirmation, a date-change decision, an approval, and logged feedback through the record flows; withdraw a request; unshare a version; archive the project. Then read progress and home.
   - Expected: the item is gone in the same read.
   - Tests: S1 `recorded_decisions_remove_items`, `withdrawn_and_unshared_remove_items`, `archived_has_no_items`.
3. **Wrong powers.**
   - Try: a client reviewer in `client_lead_only` mode; a reviewer in `any_member` mode; a preview of a client lead; a client lead on project A who is a reviewer on project B.
   - Expected: `can_act` and `can_finish` per D3, per project; preview shows the person's view and cannot write.
   - Tests: S1 `powers_per_project_and_role`, `preview_sees_the_persons_items`.
4. **Cross-client leakage on the home.**
   - Try: a client with an accepted invitation on one project and a pending one on another; a removed member; two client companies.
   - Expected: only active memberships, and nothing from another company.
   - Tests: S4 `home_lists_only_my_active_projects`.
5. **The note's send flag.**
   - Try: an artist; a preview; an empty body; no client login; flag off; clearing the note with the flag; a 201-character body.
   - Expected: the codes of D10; no row with `send_to_client` and an empty body (database check).
   - Tests: S2 `send_to_client_refusals`, `send_flag_needs_a_body_in_sql`.
6. **History continuity.**
   - Try: exactly 5 entries (no "See all"), 6 entries, 450 entries with a deep link to entry #400, a recorded entry in the recent five, and a person invited after decisions were recorded.
   - Tests: S3 `recent_five_then_more`, `invited_later_sees_full_history`; Playwright `deep_link_to_an_old_entry`.
7. **Phone and accessibility.**
   - Check: 375 px on the home and the project page; keyboard order of the Needs-you buttons; the orange box is not colour-only (it has a heading and a count); screen-reader names of progress dots; contrast of the health chips.
   - Tests: S4 `home_phone_no_horizontal_scroll`, `home_axe_clean`; S3 `progress_phone_axe_clean`.
8. **Performance.** A client on 20 projects loads the home within budget. The progress endpoint stays within budget on a project with 300 history entries and 40 milestones.
   - Tests: S4 `home_within_budget`; S1 `progress_within_budget`.

---

## File structure

```
crates/domain/src/needs_you.rs                    # S1 kinds, facts, powers, needs(), sort_needs(), required_caps()
crates/domain/src/progress.rs                     # S3 next_from_us(), latest_seen(); S4 progress_steps()
crates/domain/src/lib.rs                          # module lines (S1, S3)
crates/db/migrations/0026_client_home.sql         # S2 contact, client WhatsApp, note flag, project_contact(), trigger, backfill
crates/db/src/client_progress.rs                  # S1 needs_facts(), needs_facts_all() · S3 standing() · S4 home loaders
crates/db/src/contact.rs                          # S2
crates/db/src/notes.rs                            # S2 post() gains send_to_client
crates/db/src/lib.rs                              # module lines
crates/db/tests/it/{client_progress.rs, contact.rs}
crates/api/src/routes/client_progress.rs          # S1 GET …/progress (S2 adds contact, S3 adds the standing fields)
crates/api/src/routes/client_home.rs              # S4 GET /api/me/home
crates/api/src/routes/contact.rs                  # S2 GET|PUT …/contact
crates/api/src/routes/notes.rs                    # S2 send_to_client
crates/api/src/routes/admin_users.rs              # S2 client_whatsapp in UpdateBody and AdminUserView (one field each)
crates/api/src/routes/history.rs                  # S3: `client_entry` becomes pub(crate) (no behaviour change)
crates/api/src/config.rs                          # S2 one field: client_notifications (env CLIENT_NOTIFICATIONS, default off)
crates/api/src/test_support_client_home.rs        # S1 fixture (small, big) behind `test-endpoints`; S2–S4 extend it
crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}   # register only
crates/api/tests/it/{client_progress.rs, contact_note.rs, client_standing.rs, client_home.rs, openapi.rs (route list only)}
web/src/lib/home/{types.ts, needs.ts, needs.test.ts}                                           # S1
web/src/lib/home/{ClientHome.svelte, NeedsList.svelte, NeedCard.svelte, ProjectCard.svelte,
                  ProgressLine.svelte, home.ts, home.test.ts}                                   # S4
web/src/lib/project/ClientProject.svelte          # S1 Your action from server · S2 ContactCard · S3 standing and recent history
web/src/lib/project/review-summary.ts             # S1 delete clientActions (and its tests in ReviewSummary.test.ts)
web/src/lib/project/{ContactCard.svelte, StudioNote.svelte, ClientContactSetting.svelte}      # S2
web/src/lib/project/StudioProject.svelte          # S2 only: the note <section> replaced by <StudioNote> (one block)
web/src/lib/project/{WhereThingsStand.svelte, standing.ts, standing.test.ts}                  # S3
web/src/lib/project/History.svelte                # S3 id="entry-{id}" anchors, optional project prefix (S4)
web/src/routes/(app)/projects/[id]/+page.server.ts   # S1 client branch: progress joins the Promise.all · S3 drops the client's full history
web/src/routes/(app)/projects/[id]/history/{+page.server.ts, +page.svelte}                    # S3
web/src/routes/(app)/+page.server.ts, +page.svelte   # S4 client branch only (studio branch untouched)
web/src/routes/(app)/admin/people/+page.svelte    # S2 the WhatsApp field
web/src/lib/api/{openapi.json, schema.d.ts}       # regenerated by each slice, never hand-merged
web/src/lib/admin/errors.ts                       # one block "// Plan 6: client home and progress"
web/tests/e2e/{client-needs, client-contact-note, client-progress, client-home}.spec.ts
```

## Slices, models and merge order

| Slice | What (end to end) | Model | Lane | Depends on |
|---|---|---|---|---|
| **S1** | "Needs you" engine: `domain::needs_you`, `db::client_progress::needs_facts(_all)`, `GET /api/projects/{id}/progress` (needs only), the fixture, the project page's "Your action" from server items, the cannot-act wording, the anchors, `clientActions` removed | **Opus** (one rule over four sources, per-person powers, the Plan 7 contract) | A | Task 0 |
| **S2** | Studio contact and "Also send to the client": 0026, `db::contact`, `GET/PUT …/contact`, the note flag and config gate, the Admin WhatsApp field, `StudioNote` and `ClientContactSetting` on the studio page, then `ContactCard` on the client page | **Sonnet** | B | Task 0 for steps 1–6; **S1 merged** for step 7 |
| **S3** | Where things stand: `domain::progress` (Next from us, Latest seen), withdrawn finals, the recent 5 with "See all history", the full history page with anchors and deep links, invited later | **Sonnet** | A | S1 merged |
| **S4** | Client home: `GET /api/me/home`, `ClientHome` (Needs you across projects, waiting for the lead, project cards with progress line, recent decisions across projects, the single-project case) | **Sonnet** | A (or B once S2 is merged) | S1 merged; S3 merged for the shared `History.svelte` prefix |

Merge order into `plan-06-client-home`: **S1 → S2 → S3 → S4 → gate (G1–G4)**. S2 may be built alongside S1 (lane B) and merges second. S3 and S4 run in sequence on lane A, or S4 runs on lane B after S2 merges, if a heavy-agent slot is free.

**Lanes** (Task 0 confirms them against Plans 7 and 8; never a new worktree per slice):

| Lane | Worktree | Test DB (`scripts/test-db.ps1 -Port`) | `E2E_PORT_OFFSET` | `E2E_DB_PORT` |
|---|---|---|---|---|
| A | `../xp-lane-a` | 5561 | 0 | 5561 |
| B | `../xp-lane-b` | 5562 | 200 | 5562 |

Lanes C, D and E are left for Plans 7 and 8. **Heavy agents across Plans 6, 7 and 8 stay at most 3 at once.** Plan 6 takes at most 2 of them, and 1 when both other plans are running two slices. Re-run `test-db.ps1` after pulling 0026. **Never `git stash`**; save work as a WIP commit or a patch file.

## Concurrency and locking rules

1. **Reads** (`progress`, `home`, `contact` GET, history):
   - `with_user_read_only`, no locks, `set local statement_timeout = '5s'`.
   - All of one response comes from **one** transaction, so the items, the progress line and the history agree with each other.
2. **Set the contact** (`db::contact::set`), in one transaction:
   1. `select … from app.projects where id = $1 for no key update` (the project lock order used everywhere);
   2. load the candidate's principal (`db::principal_loader::load_principal`) and check D8 eligibility with `domain::can`;
   3. update;
   4. audit.
   - A deactivation racing this is harmless: `project_contact()` filters on `status = 'active'` at read time.
3. **Post a note with the flag:**
   - the existing single insert, preceded in the same transaction by the `client_logins` count;
   - the row and its audit entry are written together.
   - Plan 7 derives its event from the row in that same transaction (its trigger), so a ticked note can never go unannounced once Plan 7 is live.
4. **Set the client WhatsApp number:** a single-row update of `studio_memberships` plus its audit entry, in one transaction.

## Timeouts, limits and performance budgets

| Where | Value | On exceeding |
|---|---|---|
| Read statement timeout | 5 s (`set local`) | 500, logged (should never happen within the limits) |
| Home projects with full detail | 30 (by most recent activity: newest history entry, then newest share) | `truncated: true`; the rest as plain cards (D19) |
| Recent history | 5 on the project page and 5 on the home (fetch 6 to know `history_more`) | — |
| Full history page | 200 per page; deep-link search at most 10 pages | "This entry is no longer available" |
| Note | 1–200 characters (existing); `send_to_client` needs a body | `422 invalid_note \| nothing_to_send \| no_client_login \| note_sending_off` |
| Client WhatsApp | E.164 (`^\+[1-9][0-9]{6,14}$`, normalised by `domain::identifier`) or empty to clear | `422 invalid_phone` |
| **Big fixture** (`client-home-fixture {size: "big"}`) | one client lead on 20 projects; each project has 8 milestones (3 reviews), 2 shared versions, one pending date change on every 4th, 60 history entries; one project with 300 history entries and 40 milestones | — |
| API budget, `GET /api/me/home`, big fixture | p50 ≤ 150 ms, p95 ≤ 300 ms on the lane's test DB; JSON ≤ 150 KB | Test asserts **< 2 s**; p50/p95 recorded in the ledger; over budget is a gate finding |
| API budget, `GET …/progress`, the 300-entry project | p50 ≤ 60 ms, p95 ≤ 120 ms | Test asserts **< 1 s**; recorded |
| Web | home first paint at 375 px on a cold load is server-rendered (no client fetch before content); no layout shift from late sections | QA checks |

---

### Task 0: Preconditions, branch, lanes (orchestrator; no agent)

**Files:** ledger only: `.superpowers/sdd/plan-06-client-home/{progress.md, agent-brief.md}`.

- [ ] **Step 1:** Confirm that Plans 1–5 are on `main` and that `main`'s highest migration is `0025_schedule_fixes.sql`. Confirm with the Plan 7 and Plan 8 orchestrators that they use 0028/0029 and 0030/0031, lanes C/D/E, and the shared-file rule below. Ledger it.
- [ ] **Step 2:** Create `plan-06-client-home` from `main`.
  - Reset lanes A and B to it (`git -C ../xp-lane-a checkout -B p6-lane-a plan-06-client-home`, and the same for B), after checking that `git status` is clean and that no other plan holds them. Copy `.env` into each.
  - Write `agent-brief.md`: Plan 5's brief with Plan 6's lanes, ports, offsets, migration numbers (0026 S2 only, 0027 fixes), the "Living next to Plans 7 and 8" rules, the **no-browser-suite rule** (agents write specs, G1 runs them), and the owner's answers to the open questions.
- [ ] **Step 3:** Ask the owner the open questions (end of this plan) **before S2 starts** (S1 does not depend on them). Ledger the answers as binding.

---

### S1: The "Needs you" engine and the project page's "Your action" (Opus, lane A)

**Files:**
- Create:
  - `crates/domain/src/needs_you.rs`;
  - `crates/db/src/client_progress.rs`;
  - `crates/api/src/routes/client_progress.rs`;
  - `crates/api/src/test_support_client_home.rs`;
  - `crates/db/tests/it/client_progress.rs`;
  - `crates/api/tests/it/client_progress.rs`;
  - `web/src/lib/home/{types.ts, needs.ts, needs.test.ts}`;
  - `web/tests/e2e/client-needs.spec.ts`.
- Modify:
  - `web/src/lib/project/ClientProject.svelte` ("Your action" block, the anchors `id="plan"`, `id="change-{id}"`, `id="needs-you"`);
  - `web/src/lib/project/review-summary.ts` and `ReviewSummary.test.ts` (remove `clientActions`);
  - `web/src/routes/(app)/projects/[id]/+page.server.ts` (client branch: add `get<ClientProgress>('/progress')` to the `Promise.all`; `depends('app:client-progress')`).
- Register: `crates/{domain,db}/src/lib.rs`, `crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}`, `crates/{db,api}/tests/it/main.rs`, `crates/api/tests/it/openapi.rs` (route list), `errors.ts` (open the Plan 6 block). Regenerate the contract.

**Interfaces:**
```rust
// domain/src/needs_you.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)] #[serde(rename_all = "snake_case")]
pub enum NeedKind { ConfirmPlan, DecideDateChange, Review }
pub struct PlanWaiting { pub version: i32, pub sent_on: NaiveDate, pub update: bool /* ever confirmed before */ }
pub struct ChangeWaiting { pub request: DateChangeId, pub milestone_name: String, pub kind: ChangeKind,
    pub from: NaiveDate, pub to: Option<NaiveDate>, pub requested_at: DateTime<Utc>, pub requested_on: NaiveDate }
pub struct ReviewWaiting { pub milestone: MilestoneId, pub milestone_name: String, pub position: i32,
    pub version: VersionId, pub client_number: Option<i32>, pub since_on: NaiveDate,
    pub due_on: Option<NaiveDate>, pub drafts: u32 }
pub struct NeedsFacts { pub project: ProjectId, pub project_name: String, pub archived: bool, pub send_mode: SendMode,
    pub plan: Option<PlanWaiting>, pub changes: Vec<ChangeWaiting>, pub reviews: Vec<ReviewWaiting> }
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NeedPowers { pub confirm_plan: bool, pub decide_change: bool, pub comment: bool, pub send: bool, pub approve: bool }
pub fn powers_of(p: &Principal, project: ProjectId, mode: SendMode) -> NeedPowers;   // caps as the person; preview NOT blanked (D1)
pub struct Need { pub key: String, pub kind: NeedKind, pub project: ProjectId, pub project_name: String,
    pub subject: Uuid /* snapshot-less plan: the project id */, pub since_on: NaiveDate, pub due_on: Option<NaiveDate>,
    pub can_act: bool, pub can_finish: bool, pub blocked_by_plan: bool /* a date change while the plan is sent */,
    pub drafts: Option<u32> /* only when powers.send */, pub detail: NeedDetail }
pub enum NeedDetail { Plan { version: i32, update: bool },
    Change { milestone_name: String, kind: ChangeKind, from: NaiveDate, to: Option<NaiveDate> },
    Review { milestone_name: String, version: VersionId, client_number: Option<i32> } }
pub fn needs(f: &NeedsFacts, powers: NeedPowers) -> Vec<Need>;          // D2, D3, D6; empty when archived; within-project order (D4)
pub fn sort_needs(items: &mut [Need]);                                   // cross-project order (D4)
pub fn required_caps(kind: NeedKind, mode: SendMode) -> &'static [Cap];  // who can FINISH it: Plan 7's reminder recipients
    // ConfirmPlan → [PlanConfirm]; DecideDateChange → [DateChangeDecide];
    // Review → [VersionApprove, FeedbackSend] (+ CommentCreate when mode == AnyMember)

// db/src/client_progress.rs
pub async fn needs_facts(conn: &mut PgConnection, project: ProjectId) -> Result<Option<NeedsFacts>, sqlx::Error>;
    // None when the project is not visible. Calls plans::current_for_client, date_changes::list_client (pending),
    // review_state::for_project(conn, project, Side::Client) (with_client + current_version), projects::get_client.
pub async fn needs_facts_all(conn: &mut PgConnection) -> Result<Vec<NeedsFacts>, sqlx::Error>;
    // every project visible in the context, non-archived; for Plan 7's reminder job (contract) and S4
```
```
GET /api/projects/{id}/progress          client only; project.view; read-only
200 ClientProgress { today, needs_you: [NeedItem] }            // S2 and S3 add their fields (below)
NeedItem { key, kind: "confirm_plan"|"decide_date_change"|"review", project_id, project_name, subject_id,
           since_on, due_on?, can_act, can_finish, blocked_by_plan, drafts?, href,
           plan_version?, plan_update?, change_kind?, milestone_name?, from?, to?, version_id?, client_number? }
404 (studio caller, unknown or invisible project)
```
- `href` follows D5.
- `test_support_client_home.rs` (feature `test-endpoints`): `POST /api/test/client-home-fixture {size: "small" | "big", state?: string}`.
  - **small:** a Lead "Lena", a client company with client lead "Riya" and client reviewer "Dev", and projects:
    - **Alpha** (plan sent, one pending move request, one review `with_client` due in 2 days with 2 drafts);
    - **Beta** (confirmed, one review with the studio, one approved review recorded on a call, one final released then withdrawn with a reason);
    - **Gamma** (no client login; plan sent);
    - **Delta** (archived; plan sent).
  - Riya is client lead on Alpha and Beta and **reviewer** on Gamma's sibling project **Epsilon** (`client_lead_only`, one review `with_client`).
  - `state` steps used by tests: `record_plan`, `record_change`, `record_approval`, `log_and_record_feedback`, `withdraw_change`, `unshare`.
  - **big:** see the budgets table.
  - It answers the ids and sign-in emails.

- [ ] **Step 1: Failing tests.**
  - domain `needs_you`:
    - `plan_sent_is_an_item_confirmed_is_not`;
    - `pending_changes_only`;
    - `review_items_only_with_client_and_shared`;
    - `archived_has_no_items`;
    - `powers_table` (each kind × lead, reviewer in both send modes, none);
    - `drafts_only_for_senders`;
    - `date_change_blocked_while_plan_sent`;
    - `order_within_project` (D4);
    - `sort_needs_across_projects`;
    - `required_caps_by_kind_and_mode`;
    - `keys_are_stable` (the same facts give the same keys).
  - db `client_progress.rs`:
    - `needs_facts_reads_all_four_sources`;
    - `recorded_decisions_remove_items` (each `state` step, through the real record functions);
    - `withdrawn_and_unshared_remove_items`;
    - `client_context_sees_only_own_projects` (RLS);
    - `needs_facts_all_skips_archived`.
  - api `client_progress.rs`:
    - `progress_is_client_only` (studio 404, other client 404);
    - `powers_per_project_and_role` (Riya is lead on Alpha and reviewer on Epsilon: `can_finish` true and false);
    - `preview_sees_the_persons_items` (an Admin previewing Riya gets her items with `can_act`; a `POST …/plan/confirm` in that preview is 403);
    - `progress_has_no_studio_ids` (scan the JSON for every studio user id of the fixture);
    - `hrefs_follow_d5`;
    - `no_overdue_wording_in_api` (no field carries lateness; only `due_on`);
    - `progress_within_budget` (big fixture's 300-entry project, 5 calls, assert < 1 s, print p50/p95).
  - vitest `needs.test.ts`:
    - item lines per kind ("Review Version 2 of Hero film · feedback due Tue 2 Dec", "… feedback was due …");
    - the three cannot-finish sentences of D3, verbatim;
    - button labels per kind (D5);
    - no "overdue" or "late" in any output.
- [ ] **Step 2: Run** `cargo test -p domain needs_you`, `cargo test -p db --test it client_progress::`, `cargo test -p api --test it client_progress::`, `npx vitest run src/lib/home src/lib/project`.
  - Expected: FAIL (missing modules or assertions).
- [ ] **Step 3: Implement the backend.**
  - `needs_facts` calls the existing loaders listed in Interfaces. It must not re-implement them.
  - `since_on` and `requested_on` are IST days (`today_ist` of the instant).
  - The route takes `with_user_read_only`, checks `project.view` with the identical 404, computes `powers_of` for the caller, and maps to `NeedItem`.
- [ ] **Step 4: Implement the web.**
  - `ClientProject.svelte` takes a new prop `progress: ClientProgress` and renders "Your action" from `progress.needs_you` (D7).
  - Plan and date-change items keep their existing detail markup and buttons, matched by `subject_id`.
  - Review items render the `needs.ts` line and the button.
  - Cannot-finish items show the D3 sentence.
  - Add `id="needs-you"` on the section, `id="plan"` on the plan item, and `id="change-{id}"` on each change.
  - Remove the `onMount` review fetch that only served `clientActions`. `ReviewSummary` keeps loading its own state.
- [ ] **Step 5: Write** (do not run) `client-needs.spec.ts` at 375×812:
  - `lead_sees_plan_change_and_review_in_order`;
  - `reviewer_reads_the_lead_sentence`;
  - `recorded_plan_disappears_from_your_action` (Lena records through the API, Riya reloads);
  - `review_button_opens_the_version`;
  - `hash_link_scrolls_to_the_change`.
- [ ] **Step 6: Run** the subsets above, `cargo clippy --workspace --all-targets -- -D warnings` (with and without `--features test-endpoints`), and `npm run check`.
  - Expected: PASS; clean.
- [ ] **Step 7: Commit** `feat(client): one "Needs you" rule for the client, served with the project's progress`.

### S2: The studio contact and "Also send to the client" (Sonnet, lane B)

**Files:**
- Create:
  - `crates/db/migrations/0026_client_home.sql`;
  - `crates/db/src/contact.rs`;
  - `crates/api/src/routes/contact.rs`;
  - `crates/db/tests/it/contact.rs`;
  - `crates/api/tests/it/contact_note.rs`;
  - `web/src/lib/project/{ContactCard.svelte, StudioNote.svelte, ClientContactSetting.svelte}`;
  - `web/tests/e2e/client-contact-note.spec.ts`.
- Modify:
  - `crates/db/src/notes.rs` (`post` gains `send_to_client: bool`; the call site in `routes/notes.rs` is the only caller);
  - `crates/api/src/routes/notes.rs`;
  - `crates/api/src/routes/admin_users.rs` (one field in `UpdateBody` and in `AdminUserView`);
  - `crates/api/src/config.rs` (`client_notifications: bool`, env `CLIENT_NOTIFICATIONS`, `on|off`, default `off`; add it to `.env.example`);
  - `web/src/lib/project/StudioProject.svelte` (replace the `<section class="card note">` block with `<StudioNote …/>` and add `<ClientContactSetting …/>` beside it);
  - `web/src/routes/(app)/admin/people/+page.svelte` (the WhatsApp field);
  - `test_support_client_home.rs` (contact states);
  - registration lines, contract, `errors.ts`.
- **Step 7 only, after S1 is merged:** `crates/api/src/routes/client_progress.rs` (the `contact` field), `ClientProject.svelte` (`<ContactCard>` under the heading).

**Interfaces:**
```sql
-- 0026_client_home.sql (S2 owns the file; header lists the sections)
alter table app.projects
    add column contact_user_id uuid null,
    add column contact_side text not null default 'studio' check (contact_side = 'studio'),
    add foreign key (contact_user_id, studio_id, contact_side) references app.users (id, studio_id, side);
grant update (contact_user_id) on app.projects to xp_app;
alter table app.studio_memberships
    add column client_whatsapp text null check (client_whatsapp ~ '^\+[1-9][0-9]{6,14}$');
grant update (client_whatsapp) on app.studio_memberships to xp_app;
alter table app.studio_notes add column if not exists send_to_client boolean not null default false;
alter table app.studio_notes add constraint studio_notes_send_needs_body check (not send_to_client or body <> '');
-- app.project_contact(p_project uuid) returns table (display_name text, email text, whatsapp text):
--   language sql stable security definer, set search_path = pg_catalog, app;
--   rows only when p_project in (select app.visible_project_ids()) and the contact is active, a studio user,
--   not a freelancer (studio_memberships.is_freelancer = false); revoke from public; grant execute to xp_app.
-- before-insert trigger app.projects_default_contact(): when new.contact_user_id is null and app.current_user_id()
--   is an active, non-freelancer studio user whose studio role holds studio_note.post, set it.
-- backfill: the earliest 'project.created' audit actor per project under the same rule.
```
```rust
// db/src/contact.rs
pub struct ContactRow { pub name: String, pub email: Option<String>, pub whatsapp: Option<String> }
pub async fn for_client(conn: &mut PgConnection, project: ProjectId) -> Result<Option<ContactRow>, sqlx::Error>;   // app.project_contact
pub struct StudioContact { pub user_id: UserId, pub name: String, pub active: bool, pub whatsapp_set: bool }
pub async fn current(conn: &mut PgConnection, project: ProjectId) -> Result<Option<StudioContact>, sqlx::Error>;
pub async fn candidates(conn: &mut PgConnection) -> Result<Vec<(UserId, String)>, sqlx::Error>;   // active, non-freelancer studio users
pub enum SetOutcome { Set { before: Option<UserId> }, NotFound, NotEligible }
pub async fn set(conn: &mut PgConnection, project: ProjectId, to: Option<UserId>,
                 eligible: impl Fn(&Principal) -> bool) -> Result<SetOutcome, sqlx::Error>;     // locks the project row first
pub async fn client_logins(conn: &mut PgConnection, project: ProjectId) -> Result<i64, sqlx::Error>;  // active client members, active users
pub async fn set_client_whatsapp(conn: &mut PgConnection, user: UserId, number: Option<&str>) -> Result<bool, sqlx::Error>;
// db/src/notes.rs
pub async fn post(conn, project, body: &str, by: UserId, now, send_to_client: bool) -> Result<(), sqlx::Error>;
```
```
GET /api/projects/{id}/contact        studio; project.view
200 { contact?: {user_id?, name, active, whatsapp_set}, can_set, candidates?: [{user_id, name}],   // candidates with can_set and names
      client_logins, note_sending }   // note_sending = config.client_notifications
PUT /api/projects/{id}/contact {user_id: uuid | null}      project.edit (+ people.view_artist_names to pick by name)
204 | 404 | 403 preview_read_only | 422 contact_not_eligible
PUT /api/projects/{id}/note {body, send_to_client?: bool}  studio_note.post (existing)
204 | 422 invalid_note | nothing_to_send | no_client_login | note_sending_off
PATCH /api/admin/users/{id} … client_whatsapp?: string ("" clears)   users.manage; studio users only
422 invalid_phone | not_a_studio_user
ClientProgress gains: contact?: {name, email?, whatsapp?}        (Step 7)
```
- Name visibility on the studio side: `contact.name` follows `StudioNames` (`people.view_artist_names`, otherwise "Studio" and no id).
- Copy:
  - `ContactCard`: "Your contact: Lena", with buttons "Email Lena" and "WhatsApp Lena". The mail subject is "About {project name}"; the WhatsApp text is "Hi Lena, about {project name}: ". The visible text never shows the raw number.
  - `ClientContactSetting`: "Client contact", "The client sees this person's name, email and WhatsApp on their project page", plus the warnings of D8, and "No WhatsApp number set: an Admin adds it on the People page".
  - `StudioNote`: the existing note form plus the checkbox "Also send to the client" (shown only when `note_sending && client_logins > 0`), and the hint "They get it by WhatsApp or email." The toast follows D10.
  - People page: "WhatsApp number shown to clients", with the hint "Only the people chosen as a project's client contact show it to clients."

- [ ] **Step 1: Failing tests.**
  - db `contact.rs`:
    - `contact_function_is_scoped` (a client of another company reads nothing; a client of the project reads exactly name, email, WhatsApp);
    - `deactivated_contact_disappears`;
    - `freelancer_never_returned`;
    - `default_contact_is_the_creator` (trigger; a creator without `studio_note.post` gives null);
    - `backfill_from_audit` (insert projects and audit rows before running the 0026 section through the migrator test helper; Plan 5 G1's pattern);
    - `send_flag_needs_a_body_in_sql`;
    - `client_logins_counts_active_members_only`.
  - api `contact_note.rs`:
    - `contact_must_be_eligible` (artist, freelancer, client user, deactivated → `422 contact_not_eligible`; unknown id → the same 422, never 404, so nothing is learned);
    - `set_contact_needs_project_edit_and_is_audited`;
    - `preview_cannot_set_contact_or_note`;
    - `send_to_client_refusals` (D10's four codes);
    - `send_to_client_is_stored_and_audited` (flag on by config in the test state);
    - `client_whatsapp_validated_and_audited_without_the_number`;
    - `studio_contact_view_hides_names_without_capability`.
- [ ] **Step 2: Run** `cargo test -p db --test it contact::`, `cargo test -p api --test it contact_note:: roles_admin::`.
  - Expected: FAIL.
- [ ] **Step 3: Implement** 0026 and the backend.
  - The trigger uses the role tables directly (`app.studio_memberships` → `app.role_capabilities`). It must not call `can()`.
  - Eligibility at `PUT` time is checked through `domain::can` on the loaded principal (D8).
- [ ] **Step 4: Implement the studio web**: `StudioNote`, `ClientContactSetting` and the People field.
- [ ] **Step 5: Write** (do not run) `client-contact-note.spec.ts`:
  - `lead_sets_contact_and_client_sees_buttons` (375 px on the client side);
  - `no_whatsapp_number_shows_email_only`;
  - `note_checkbox_hidden_without_client_login`;
  - `note_sent_flag_toast` (flag on);
  - `keyboard_sets_contact`.
- [ ] **Step 6: Run** the subsets, clippy (both feature sets) and `npm run check`. Commit `feat(contact): the project's client contact with email and WhatsApp, and "Also send to the client" on the studio note`.
- [ ] **Step 7 (after S1 is merged into `plan-06-client-home`; merge it into lane B first):**
  - Add `contact` to `ClientProgress` from `db::contact::for_client` in the same read transaction, and render `ContactCard` under the project heading.
  - Give the client page's studio note `id="studio-note"` (Plan 7's link target).
  - Test: api `progress_carries_the_contact_only` (exactly `name`, `email`, `whatsapp`; no `user_id`).
  - Run `client_progress::` and `contact_note::`.
  - Commit `feat(client): the contact on the client's project page`.

### S3: Where things stand, recent decisions and all history (Sonnet, lane A)

**Files:**
- Create:
  - `crates/domain/src/progress.rs`;
  - `crates/api/tests/it/client_standing.rs`;
  - `web/src/lib/project/{WhereThingsStand.svelte, standing.ts, standing.test.ts}`;
  - `web/src/routes/(app)/projects/[id]/history/{+page.server.ts, +page.svelte}`;
  - `web/tests/e2e/client-progress.spec.ts`.
- Modify:
  - `crates/db/src/client_progress.rs` (`standing`);
  - `crates/api/src/routes/client_progress.rs` (the S3 fields);
  - `crates/api/src/routes/history.rs` (`client_entry` → `pub(crate)`);
  - `ClientProject.svelte` (`<WhereThingsStand>` above "Where things stand"; the History section shows `progress.recent_history` and "See all history");
  - `History.svelte` (`id="entry-{id}"`; `scroll-margin-top`);
  - `projects/[id]/+page.server.ts` (client branch: drop the full `/history` fetch);
  - the fixture (300-entry project; a client invited after records);
  - `crates/db/tests/it/client_progress.rs`.

**Interfaces:**
```rust
// domain/src/progress.rs
pub struct MilestoneLine { pub name: String, pub kind: MilestoneKind, pub status: WorkStatus, pub position: i32,
    pub due_on: Option<NaiveDate> /* as list_client shows it */, pub agreed: bool, pub with_client: bool }
pub struct NextFromUs { pub milestone_name: String, pub kind: MilestoneKind, pub due_on: Option<NaiveDate>, pub agreed: bool }
pub fn next_from_us(lines: &[MilestoneLine]) -> Option<NextFromUs>;                                   // D11
pub struct SeenCandidate { pub milestone_name: String, pub position: i32, pub version: VersionId, pub client_number: Option<i32>,
    pub shared_on: NaiveDate, pub state: ReviewState, pub approved_on: Option<NaiveDate>, pub recorded: Option<(Channel, NaiveDate)> }
pub fn latest_seen(c: &[SeenCandidate]) -> Option<&SeenCandidate>;                                    // D12
// db/src/client_progress.rs
pub struct Standing { pub lines: Vec<MilestoneLine>, pub seen: Vec<SeenCandidate>,
    pub withdrawn: Vec<finals::WithdrawnClientRow>, pub recent: Vec<history::HistoryRow> /* up to 6 */ }
pub async fn standing(conn: &mut PgConnection, project: ProjectId) -> Result<Option<Standing>, sqlx::Error>;
    // milestones::list_client, review_state::for_project(Side::Client), finals::list_client_withdrawn, history::page(…, 6, None)
```
```
ClientProgress gains:
  next_from_us?: {milestone_name, kind, due_on?, agreed}
  latest_seen?: {version_id, client_number?, milestone_name, shared_on, state, approved_on?, on_behalf?: {via, agreed_on}}
  withdrawn_finals: [{client_number, label?, withdrawn_on, reason}]
  recent_history: [HistoryEntryClient]   (≤ 5)
  history_more: bool
```
- Copy (`standing.ts`, the only place):
  - "Next from us: {name} · {Fri 12 Dec}", with a ◆ prefix on the date when agreed, or "date to be agreed";
  - "Latest seen: Version 2 of Hero film, shared 1 Dec · {waiting on you | with the studio | waiting for the studio to accept your extra round | approved 4 Dec | approved by the studio on your behalf · agreed on a call, 4 Dec}";
  - "Final 1: Hero cut, taken back by the studio on 3 Dec: “{reason}”".

- [ ] **Step 1: Failing tests.**
  - domain `progress`:
    - `next_skips_with_client_and_done`;
    - `next_includes_with_studio`;
    - `next_none_when_all_done`;
    - `next_hidden_dates_stay_hidden` (a draft plan's dates absent stay absent);
    - `latest_seen_by_share_day_then_position`.
  - db: `standing_reads_the_existing_loaders`, `standing_respects_draft_privacy` (a re-planned draft shows the last sent names).
  - api `client_standing.rs`:
    - `recent_five_then_more` (5 → `history_more` false; 6 → true);
    - `recorded_entry_in_recent_carries_on_behalf_without_recorder`;
    - `withdrawn_finals_listed_with_reason_no_name`;
    - `invited_later_sees_full_history` (D17);
    - `latest_seen_recorded_approval`.
  - vitest `standing.test.ts`: every copy line above, including the year rule of `dayText`, and no "overdue".
- [ ] **Step 2: Run** `cargo test -p domain progress`, `cargo test -p db --test it client_progress::`, `cargo test -p api --test it client_standing:: history::`, `npx vitest run src/lib/project`.
  - Expected: FAIL.
- [ ] **Step 3: Implement.**
  - The `/projects/{id}/history` page works for both audiences. The studio gets the same page with its own wording through `History.svelte`.
  - It has "Show older" (`?before=`) and the deep-link search of D14.
  - It is linked from "See all history" (client) and from the studio's History heading ("Open as a page").
- [ ] **Step 4: Write** (do not run) `client-progress.spec.ts` (375×812 unless stated):
  - `shows_next_from_us_and_latest_seen`;
  - `withdrawn_final_line_on_project_page`;
  - `recent_five_and_see_all_history`;
  - `deep_link_to_an_old_entry`;
  - `recorded_entry_badge_reads_on_your_behalf`;
  - `progress_phone_axe_clean`.
- [ ] **Step 5: Run** the subsets, clippy and `npm run check`. Commit `feat(client): next from us, latest seen, withdrawn finals, recent decisions and all history`.

### S4: The client home (Sonnet, lane A)

**Files:**
- Create:
  - `crates/api/src/routes/client_home.rs`;
  - `crates/api/tests/it/client_home.rs`;
  - `web/src/lib/home/{ClientHome.svelte, NeedsList.svelte, NeedCard.svelte, ProjectCard.svelte, ProgressLine.svelte, home.ts, home.test.ts}`;
  - `web/tests/e2e/client-home.spec.ts`.
- Modify:
  - `crates/db/src/client_progress.rs` (`home_projects`);
  - `crates/domain/src/progress.rs` (`progress_steps`);
  - `web/src/routes/(app)/+page.server.ts` and `+page.svelte` (**client branch only**: `{#if data.side === 'client'}<ClientHome …/>`; the loader adds `/api/me/home` beside `/api/projects` and `depends('app:client-home')`);
  - `History.svelte` (optional `projectName` prefix per entry, for the home);
  - `ClientProject.svelte` (the progress line's current milestone from `progress.steps`, D16);
  - the fixture (`big`);
  - registration, contract, `errors.ts`.

**Interfaces:**
```rust
// domain/src/progress.rs
pub struct ProgressStep { pub name: String, pub status: WorkStatus, pub current: bool }
pub fn progress_steps(lines: &[MilestoneLine]) -> Vec<ProgressStep>;       // D16: current = first not done
// db/src/client_progress.rs
pub struct HomeProject { pub id: ProjectId, pub name: String, pub needs: NeedsFacts, pub lines: Vec<MilestoneLine>,
    pub recent: Vec<history::HistoryRow> /* up to 5 */, pub last_activity: DateTime<Utc> }
pub async fn home_projects(conn: &mut PgConnection, limit: usize) -> Result<(Vec<HomeProject>, bool /* truncated */), sqlx::Error>;
    // projects::list_client order by last activity, then per project: needs_facts, list_client, history::page(…, 5, None)
```
```
GET /api/me/home        client only; read-only
200 ClientHome { today, first_name, needs_you: [NeedItem] (sorted, D4), truncated,
                 projects: [{project_id, steps: [{name, status, current}], needs: u32, detailed: bool}],
                 recent: [{project_id, project_name, entry: HistoryEntryClient}] (≤ 5, newest first across projects) }
404 for studio callers
```
- `ClientProgress` gains `steps: [ProgressStep]`.
- Name, health, delivery, rounds and stage come from the existing `GET /api/projects` (`ProjectSummaryClient`), joined in the page loader. `projects.rs` is not edited.
- `home.ts`:
  - `homeLayout(projects, needs) -> 'single' | 'full'` (D15: one project and no needs → `single`);
  - `firstName(display)`;
  - `cardLine(p)` ("Delivery Sat 6 Dec · Round 1 of 3");
  - `nowLine(steps)` ("Now: Lighting · 3 of 7 done").

- [ ] **Step 1: Failing tests.**
  - domain `progress`: `steps_mark_first_not_done`, `steps_all_done_none_current`.
  - api `client_home.rs`:
    - `home_is_client_only`;
    - `home_lists_only_my_active_projects` (pending invitation, removed member, other company, archived);
    - `home_needs_match_each_projects_progress` (the union of every project's `needs_you`, in D4 order);
    - `home_recent_is_newest_five_across_projects`;
    - `home_truncates_after_30`;
    - `home_within_budget` (big fixture, 5 calls, assert < 2 s, print p50/p95, JSON size).
  - vitest `home.test.ts`: `homeLayout`, `firstName`, `cardLine`, `nowLine`.
- [ ] **Step 2: Run** `cargo test -p domain progress`, `cargo test -p api --test it client_home::`, `npx vitest run src/lib/home`.
  - Expected: FAIL.
- [ ] **Step 3: Implement.** The layout follows D15, at phone width first. `ProgressLine` follows D16. `NeedCard` uses `needs.ts` from S1.
- [ ] **Step 4: Write** (do not run) `client-home.spec.ts` (375×812):
  - `needs_you_lists_items_across_projects_with_one_button_each`;
  - `waiting_for_lead_group_for_reviewer`;
  - `single_project_nothing_pending_is_just_the_card`;
  - `recorded_item_leaves_the_home`;
  - `recent_decisions_name_their_project`;
  - `home_phone_no_horizontal_scroll`;
  - `home_axe_clean`;
  - `keyboard_reaches_every_button_in_order`.
- [ ] **Step 5: Run** the subsets, clippy and `npm run check`. Commit `feat(client): the client home with Needs you across projects, progress lines and recent decisions`.

---

## The gate (one verification pass, one fix round)

### G1: One verification run (Sonnet)

- [ ] On `plan-06-client-home` with S1–S4 merged:
  - `cargo test --workspace --no-fail-fast`, in the background with output to a file; read the tail;
  - `cargo clippy --workspace --all-targets -- -D warnings`, with and without `--features test-endpoints`;
  - `cd web && npm run check && npx vitest run && npx playwright test` (lane A offsets). **This is the first run of the Plan 6 Playwright specs.** A failing spec is a finding for G3, not something G1 fixes.
  - Record the counts.
- [ ] Load the **big** fixture and record `GET /api/me/home` and `GET …/progress` p50/p95 and JSON sizes. Compare with the budgets.
- [ ] Apply 0026 to a **copy** of the dev database (`pg_dump` into a throwaway container) and check:
  - contacts were backfilled for projects whose creator is a Lead or Admin;
  - no freelancer or client user is a contact;
  - `app.project_contact` is `security definer` with a fixed `search_path`;
  - xp_app cannot `select` studio users from a client context.

### G2: Three reviewers and one browser QA pass (in parallel; at most 3 heavy agents across Plans 6–8)

- [ ] **Reviewers (Opus, read-only)**, each with the spec, the owner answers, the future-plans notes, this plan, the Review Focus and the branch diff. Each writes `.superpowers/sdd/review-plan-06/<lens>.md` with a verdict and IDs:
  - **S security:** client-only routes and identical 404s; `project_contact()` and its scope; contact eligibility; no studio ids or names in client JSON; the note flag's refusals; preview; RLS for the home across companies; the WhatsApp number in logs and audit (Review Focus 1, 3, 4, 5).
  - **C correctness:** needs-you truth against every record and withdraw path; powers per project; ordering; one transaction per read; the deep-link paging; the backfill and trigger; budgets on the big fixture (Review Focus 2, 3, 6, 8).
  - **P product:** every owner decision and future-notes point met; every sentence; no lateness wording to clients; mockup A at 375 px; the single-project case; Next from us and Latest seen read right in real states; "Waiting for your client lead" honest (Review Focus 7).
- [ ] **Browser QA (Sonnet)**, one tester on the small fixture. It writes `.superpowers/sdd/plan-06-qa/REPORT.md` with steps, severity and screenshots, and covers:
  - a client lead and a reviewer on phone 375×812 (`chrome` with mobile emulation, plus WebKit for layout) and desktop 1280;
  - the home, the project page and the history page;
  - the studio side: set the contact, the Admin WhatsApp number, the note with and without "Also send to the client";
  - record each decision as Lena in a second tab, and watch it leave Riya's home and project page on focus;
  - keyboard only, and the accessibility tree of the home.

### G3: One fix round (model by finding: Opus for backend security or rule bugs, Sonnet for web)

- [ ] Merge the reviewer and QA reports, keeping duplicates merged and IDs kept.
- [ ] Fix every Critical and Important item **test-first** (a failing Rust test, vitest or Playwright spec, then the fix). Schema fixes go in **0027**.
- [ ] The fix round's own test run is the only re-verification: the touched modules, clippy, `npm run check`, vitest, and the touched Playwright specs.
- [ ] Minors are deferred with a line in the record. Anything that needs a product decision goes to the owner and is **not** decided silently.

### G4: Record, spec amendment, README (Sonnet)

- [ ] `docs/superpowers/plans/2026-12-01-plan-06-record.md` covers:
  - what exists;
  - D1–D21, the rulings and the owner's answers;
  - the measured numbers;
  - QA and review results;
  - deferred items: sending the note and reminders → Plan 7; live updates → Plan 7; a rate limit on sent notes and the production re-measure → Plan 8;
  - **never verified here:** real phones, WhatsApp's in-app browser, real `wa.me` links on iOS and Android.
- [ ] Spec §6, marked "Changed (Plan 6)":
  - the contact line and its buttons;
  - "Also send to the client";
  - recent decisions (5) and the full history page;
  - "Waiting for your client lead" for people who cannot act;
  - withdrawn finals on the project page;
  - recent decisions on the home.
- [ ] README: the client home, the contact setting, `CLIENT_NOTIFICATIONS`, and the fixture endpoint.
- [ ] Commit `docs: Plan 6 record, spec amendment and README`. Do not merge into `main`: the orchestrator merges in the order agreed in Task 0.

---

## Living next to Plans 7 and 8 (shared files and merge rule)

- **Shared, append-only files.** Each plan adds lines; the second merge keeps both; nobody reorders or reformats another plan's lines.
  - `crates/domain/src/lib.rs`, `crates/db/src/lib.rs`, `crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}`;
  - `crates/{db,api}/tests/it/main.rs`, `crates/api/tests/it/openapi.rs` (route list);
  - `crates/api/src/config.rs` and `.env.example`: Plan 6 adds one field, `client_notifications`. Plans 7 and 8 add theirs below it.
  - `web/src/lib/admin/errors.ts`: Plan 6 keeps its codes in one block headed `// Plan 6: client home and progress`.
  - `web/src/routes/(app)/+layout.svelte`: Plan 6 adds nothing. Plan 7 may mount its live-update client here (contract), and Plan 8 its audit nav link.
- **Generated:** `web/src/lib/api/{openapi.json, schema.d.ts}` are never hand-merged. After any merge, run `npm run gen:api` and commit the result. `openapi_lists_all_routes` must pass.
- **Owned by Plan 6** (Plans 7 and 8 do not edit them; they ask for a hook instead):
  - `ClientProject.svelte`, `History.svelte`, `web/src/lib/home/**`;
  - the client branch of `(app)/+page.svelte` and `+page.server.ts`;
  - the client branch of `projects/[id]/+page.server.ts`;
  - `projects/[id]/history/**`;
  - `routes/{client_progress, client_home, contact, notes}.rs`;
  - `db/{client_progress, contact, notes}.rs`;
  - `domain/{needs_you, progress}.rs`.
- **Touched by Plan 6, possibly also by Plan 8:**
  - `routes/admin_users.rs` and `admin/people/+page.svelte` (Plan 6 adds one field; Plan 8's personal-data export may add others). The rule: keep both; tests of both run after the merge.
  - `StudioProject.svelte`: Plan 6 replaces exactly one block (the note section). Any other plan's edits elsewhere in the file merge normally.
- **Migrations:**
  - 0026 must not reference objects from 0028–0031. Plan 7's 0028 may reference `app.studio_notes.send_to_client`, and adds it with `add column if not exists` too (D21), so either plan can merge into `main` first.
  - Plan 7 must not alter the `studio_notes_send_needs_body` constraint.
- **Rust interfaces Plan 7 consumes** (frozen by this plan; a change needs both orchestrators):
  - `domain::needs_you::{NeedKind, NeedsFacts, NeedPowers, Need, needs, sort_needs, required_caps, powers_of}`;
  - `db::client_progress::{needs_facts, needs_facts_all}`.
  - Plan 7's reminder slice merges after Plan 6 S1 is on `main`, or rebases onto `plan-06-client-home` after S1 has merged there and only reads it.

## Contracts for later plans

- **Plan 7 (notifications, live updates, reminders, digest):**
  - **Studio note "Also send to the client" → a notification event.**
    - The intent is an `app.studio_notes` row with `send_to_client = true` and a non-empty body, written in the same transaction as its audit entry `studio_note.posted {cleared: false, send_to_client: true}`.
    - Plan 7 turns it into its outbox event **in the same transaction**, with an `after insert … for each row when (new.send_to_client)` trigger in 0028. That way Plan 6's files stay untouched and no ticked note can go unannounced.
    - The event carries `{project_id, note_id, body, posted_at}` and **never** the poster's name.
    - Recipients: **every active client member** of the project, subject to their mutes, WhatsApp opt-out and quiet hours (Plan 7). Nothing is sent when there is no client login (the API already refuses the flag then).
    - Suggested wording: "Update from the studio on {project}: “{note}”". The link is `/projects/{id}#studio-note` (Plan 6 adds that id to the note on the client page).
    - **Plan 7 switches `CLIENT_NOTIFICATIONS` on** when its sender is live. Until then the checkbox is hidden and the flag refused (D10).
  - **"Needs you" → reminders.**
    - What waits, per project: `domain::needs_you::needs(&facts, powers)` over `db::client_progress::needs_facts_all(conn)`. It reads every project visible to the context; Plan 7's job chooses a studio-side context or its own grants in 0028.
    - Each item's `key` is stable while the thing waits and **disappears exactly when it is done or recorded** (D2). Reminders stop by recomputing; there is no flag to clear.
    - `due_on` exists only for reviews (`feedback_due_on`). Plan and date-change items have `since_on` only. Plan 7 sets their reminder timing; Plan 6 invents no due dates.
    - **Recipients for a reminder:** active client members holding any of `required_caps(kind, send_mode)` on the project, the people who can **finish** it. When there are none, the studio has to record it, and no client reminder is sent.
    - The **links** are each item's `href` (D5).
    - **Archived projects have no items.** Projects without a client login still have items (the turn is the client's), and Plan 7 sends nothing for them.
  - **Live updates.**
    - Client pages reload with `invalidate('app:client-home')` and `invalidate('app:client-progress')` (D18). Plan 7's client-channel handler calls them, from its own component mounted in `+layout.svelte`.
    - Client channels may carry the history entries that the recent list shows (client-safe facts only).
  - **History links** land on `/projects/{id}/history#entry-{id}`, which works for entries older than the first page (D14).
  - **Withdrawn finals** have the anchor `/projects/{id}#finals-withdrawn`.
- **Plan 8 (hardening, audit viewer, decision export, deploy, CI, alerts):**
  - The audit viewer shows:
    - `project.contact_set` (before → after names);
    - `user.client_whatsapp_set` (never the number);
    - `studio_note.posted` with `send_to_client`.
  - A filter "Sent to the client".
  - Security review:
    - `app.project_contact()` (security definer, `search_path`, scope);
    - the contact as the one studio person a client can name;
    - that no other studio name reaches a client.
  - **Rate limits:**
    - `PUT …/note` with `send_to_client`: suggested 10 per project per day;
    - `PUT …/contact`: normal write limits;
    - `GET /api/me/home` and `…/progress`: normal read limits.
  - **Personal data:** `studio_memberships.client_whatsapp` joins the data export and deletion. The number stays out of logs and audit data.
  - **Re-measure** the home and progress budgets on production hardware. If the per-project loaders show in traces, batch them in `db::client_progress` (one place) without changing `domain::needs_you`.
  - **Decision export:** unaffected. Plan 6 adds no history kinds.
  - **Release checklist:** `CLIENT_NOTIFICATIONS=on` only after Plan 7's sender passes its live check. Every live project has a client contact with a WhatsApp number (a one-line SQL check).

## Open questions for the owner (ask before S2; recommendations in bold)

1. **Which WhatsApp number does the client's "WhatsApp Lena" button open?** The studio's WhatsApp Business number runs on the Cloud API (used for sign-in codes and notifications), so it is not an inbox the team chats from in the WhatsApp app.
   - **Recommendation:** the contact person's own work WhatsApp number. An Admin enters it once per person on the People page ("WhatsApp number shown to clients"). Only people chosen as a project's client contact show it. Without a number, only the Email button shows. (D9)

Everything else this plan needs was answered on 1 Dec or is a builder's call recorded above. Notably:
- the contact is chosen per project, defaulting to the person who created it (D8);
- people who cannot act see a muted "Waiting for your client lead" group (D3);
- sent notes go to every active client member (Plan 7 contract).

## Self-review (done while writing)

- **Owner decisions covered:**
  - studio contact with Email and WhatsApp, and artist names hidden (D8, D9, S2);
  - the studio note sent only when ticked (D10, S2, the Plan 7 contract);
  - the last 5 history entries with "On your behalf", then "See all history" (D14, S3).
- **Future-notes points covered:**
  - Needs-you items disappear when recorded (D2, S1 `recorded_decisions_remove_items`, S4 `recorded_item_leaves_the_home`);
  - recent decisions on the home and the project page (D14, D15, S3, S4);
  - wording for people who cannot act (D3, S1 `needs.test.ts`);
  - invited later sees the full history (D17, S3);
  - withdrawn finals on the project page (D13, S3);
  - projects without a client login: the studio home is unchanged; Plan 5's `turn_counts_right_without_client_login` still holds.
- **Spec §6 covered:**
  - status and delivery date (existing);
  - the progress line with every milestone and the current one marked (existing on the page; D16 on cards);
  - "Your action" in orange (existing, now from one rule);
  - Next from us (D11);
  - Latest seen (D12);
  - rounds used (existing);
  - the studio note (existing, plus D10);
  - the client home, mockup A, with the single-project case (D15);
  - WhatsApp links land on the thing (D5 hrefs, the Plan 7 contract).
- **What already existed and is not rebuilt:**
  - the history API and `History.svelte`;
  - the client project shape;
  - review states and client powers;
  - the plan and date-change decision UI;
  - the withdrawn-finals source;
  - the note storage;
  - the studio Projects home.
- **Type consistency:** these names are defined once and used verbatim after:
  - `NeedKind`, `NeedsFacts`, `NeedPowers`, `Need`, `NeedDetail`, `needs`, `sort_needs`, `required_caps`, `powers_of` (S1);
  - `ContactRow`, `StudioContact`, `SetOutcome` (S2);
  - `MilestoneLine`, `NextFromUs`, `SeenCandidate`, `Standing` (S3);
  - `ProgressStep`, `HomeProject` (S4).
  - New error codes: `contact_not_eligible`, `nothing_to_send`, `no_client_login`, `note_sending_off`, `not_a_studio_user`, `invalid_phone`. `invalid_note` is reused.
- **Biggest risks to watch:**
  - a needs-you source that lags a record path (the S1 state steps cover every record and withdraw function);
  - the `security definer` contact function (S2 tests, G1 check, security reviewer);
  - home cost for clients with many projects (the 30 cap, the budget test, the Plan 8 re-measure);
  - Plan 7 merging before Plan 6 (the idempotent column, frozen interfaces).
