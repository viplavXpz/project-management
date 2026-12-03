# Team Runs Itself: Implementation Plan (approved to build, 3 Dec 2026)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Clients feel their deadline, client feedback reaches the right artist by itself, artists check each other's work and share it with the client, and the Lead only hears about it.

**Architecture:** Four slices on the existing review, assignment, reminder and share code. The client gets nothing new to learn: one computed field and one bar. Studio writes stay under the project lock with an audit entry. A share is first a *pending* row that only the studio can read; the unchanged share writer runs 5 minutes later, so an undo leaves no trace at the client.

**Tech Stack:** Rust (Axum, sqlx), PostgreSQL 18 with forced RLS, SvelteKit/Svelte 5, Playwright, vitest.

**Spec:** `docs/superpowers/specs/2026-12-03-team-runs-itself.md` and the approved mockups `docs/superpowers/specs/mockups/mock-urgency-passon.html` and `mock-qc-sharing.html` (approved 3 Dec 2026). On conflict: owner answers, then mockups, then this plan. The owner approved the build on 3 Dec 2026 ("Yes to all, build").

## Global Constraints

- Branch `team-runs-itself` from `ux-redesign` (9405494), never main. No push without the owner's word.
- Migrations: 0048 (hand-over), 0049 (QC), 0050 (sharing). Redefine a function from its latest definition and say so in the header: `app.notify_audit_actions` and `app.live_query` are in 0043; `app.discard_client_drafts` (0033) stays unchanged.
- A client response, email, WhatsApp, live event or export never holds: artist names, hand-overs, QC state or comments, pending shares, draft numbers.
- Every write: project lock, idempotent where repeated, audit entry with before and after in the same transaction. Unknown, invisible and not allowed answer the identical `404`.
- Words, exactly: `Day 3 of 6, 3 working days left`; `Last day, until 18:00 IST`; `2 working days late`; `Your delivery of Tue 22 Dec may move by 2 working days.`; `After today your delivery of Tue 22 Dec may move.`; buttons `Pass on…`, `Pass all on…`, `Send for QC`, `Passed`, `Needs work`, `Share with client`, `Share anyway`, `Undo sharing`.
- Colour is never alone: the words say the same. Grey while there is time, amber on the last day, red when late.
- 44 px targets, axe clean, no sideways scroll at 390 and 1440. `npm run gen:api` after API changes.
- Test first. Targeted tests per task; the full suites once, in Task 10.
- Machine: `scripts/test-db.ps1 -Port N` (stop it at the end), own `E2E_PORT_OFFSET`, `CARGO_INCREMENTAL=0`. Never restart Docker Desktop, prune, `git stash`, read `deploy/.env`, call live providers, or touch `xperienz-*` and `twenty-*` containers.

## Review Focus

1. A client sends a late comment at the moment the artist presses "In progress": it lands in exactly one round (Task 3).
2. The 5 minutes end while a file is replaced, the client starts a comment, or the sharer loses access: nothing half-shared, and the sharer (else the Lead) is told why (Task 8).
3. The same comment is passed on twice at once, or passed on and finished at once: one holder, no lost status (Task 4).
4. A file is replaced while the checker presses "Passed": the new file is not marked as checked (Task 6).
5. The API is down when the 5 minutes end: the share happens once, right after restart (Task 8).

## Decisions

| # | Decision | Why |
|---|---|---|
| D1 | Working days come from the studio calendar (default Monday to Saturday, with holidays). Day 1 is the first working day on or after the share. | Same calendar as the reminders |
| D2 | Over 10 working days the blocks become one continuous bar; the words stay. | 30 blocks do not fit a phone |
| D3 | The delivery sentence needs an **agreed** delivery date and at least 1 working day late. Nothing moves by itself. | Owner, 3 Dec |
| D4 | **Nothing to build for "other decision makers":** reminders already go to everybody at the client who can send or approve (`notify/src/waiting.rs`). | Found while planning |
| D5 | Feedback goes to the person who uploaded the file, if they can still be given work and do not hold `comment.assign`; else to the milestone's only assignee; else it stays a row for the Lead. Disputed comments and comments waiting for an extra round are not assigned. | Approved; a Lead who uploads for an artist must not get the fixes |
| D6 | An automatic assignment does not close the round to late comments. "In progress", "Done", a hand-over, a manual assignment or a newer version does. | Approved |
| D7 | Pickers list every active full-time studio person, and freelancers only when they are already on the project. A freelancer who passes on sees only people of the project. | Approved |
| D8 (approved) | Someone from outside gets a **guest membership of the whole project**, which ends when their last open work there is closed. | CHANGE from the mockup's note ("can open only this"): access in this product is per project; per version would be a new security layer |
| D9 | QC comments are today's studio comments, which no client can read. Nothing new to hide. | Smallest safe way |
| D10 | Every share, also a Lead's, waits 5 minutes. All share checks run at the press **and** at the end. | Approved as drawn |
| D11 | An artist may share only a review version they created or uploaded a file to, on a project they are on. Finals, take-back, stop uploads and discarding a client's unsent comments stay with `version.share`. | Existing safeguards stay |
| D12 | Freelancers do not share with clients. Approved 3 Dec. | They send for QC; a full-time artist or the Lead shares |
| D13 | Existing projects get the same defaults as new ones: the artist shares, QC optional. | One behaviour to explain |
| D14 | There is no leave in the product, so "free" means free in the schedule. | "Not available" days were only a suggestion |

## Files

| New | Responsible for |
|---|---|
| `crates/domain/src/urgency.rs` | Pure: day counts, state, days the delivery may move |
| `crates/db/migrations/0048_hand_over.sql`, `0049_qc.sql`, `0050_sharing.sql` | Schema, RLS, functions |
| `crates/db/src/hand_over.rs`, `qc.rs`, `share_queue.rs` | Writers and reads |
| `crates/api/src/routes/hand_over.rs`, `qc.rs` | Endpoints |
| `crates/api/src/share_runner.rs` | Runs due shares and ends guest access |
| `web/src/lib/ui/DayBar.svelte` | The bar, large and small |
| `web/src/lib/work/PersonPicker.svelte`, `PassOnDialog.svelte` | One picker for Pass on and QC |
| `web/src/lib/review/QcDialog.svelte`, `QcBar.svelte` | Ask for QC; answer it |
| `web/src/lib/studio/SharingSettings.svelte` | The two project choices |

---

## Slice 1: urgency

### Task 1: The bar

**Files:** create `domain/src/urgency.rs`, `web/src/lib/ui/DayBar.svelte`; modify `api/src/routes/client_home.rs`, `client_progress.rs`, `studio_home.rs`, `web/src/lib/client/{TurnCard,ClientHome}.svelte`, `web/src/lib/studio/StudioHome.svelte`, the client side of the review room; tests beside each.

**Interfaces:**
- Produces: `pub fn urgency(since: NaiveDate, due: NaiveDate, today: NaiveDate, delivery: Option<NaiveDate>, cal: &Calendar) -> Urgency`
- `Urgency { day: u32, total: u32, left: u32, late: u32, state: UrgencyState, delivery_on: Option<NaiveDate> }`, `UrgencyState { OnTime, LastDay, Late }`. `due` goes through `remind::effective_due` first; `delivery` is the agreed date only. The API field is `urgency`, on every client "your turn" item and the studio's "waiting" items.

- [ ] Failing table test `urgency_table` with Monday to Saturday, shared Tue 1 Dec, due Mon 7 Dec 2026: Tue 1 gives day 1 of 6, left 5; Thu 3 gives 3 of 6, left 3; Sun 6 gives 5 of 6, left 1; Mon 7 is `LastDay`; Wed 9 is `Late`, late 2. Holiday on Fri 4 gives total 5. Shared on a Sunday: day 1 is Monday. Due before shared: never panics, total at least 1.
- [ ] Property test: `day <= total`; when not late `day + left == total`; `late > 0` exactly when `Late`.
- [ ] Implement; `cargo test -p domain urgency` passes.
- [ ] Failing API tests: the field agrees with the due day the reminders use; `delivery_on` is absent without an agreed date; the client JSON holds no studio-only date.
- [ ] vitest for the words (all sentences of Global Constraints, singular `1 working day`), then Playwright at 390 and 1440 on the client project, client home and Lead home, with axe.
- [ ] Commit.

### Task 2: Reminder words

**Files:** `domain/src/notify/{wording,templates}.rs`, `notify/src/reminders.rs`, `docs/operations/whatsapp-templates.md`.

- Reminder days and recipients do not change (D4). The day of sending decides the words, so a delayed message is never wrong.
- [ ] Failing wording tests: day before; last day (`Last day: review Hero film by 18:00 IST`); overdue (`2 days late: review Hero film`, with the delivery sentence when `delivery_on` exists, else without). One email per person per day stays, also with several items.
- [ ] Implement. WhatsApp keeps `xp_reminder` and changes only parameter `{{4}}` (`2 working days late, your delivery may move`), so no new template is needed. The test that compares the document with the code passes.
- [ ] Commit.

## Slice 2: feedback assigns itself, Pass on

### Task 3: Automatic assignment

**Files:** `0048_hand_over.sql`, `db/src/rounds.rs`, `db/src/approval_requests.rs`, `db/src/comments.rs`, `notify/src/facts.rs`, `domain/src/notify/catalogue.rs`; tests `db/tests/it/rounds.rs`, `api/tests/it/review_rules.rs`.

**Interfaces:**
- `comment_assignments.auto boolean not null default false`. `assign()` always writes `auto = false`.
- `app.auto_assign_round(p_round uuid, p_at timestamptz) returns int`, security definer, because a client's transaction may not write assignments. It takes a round, never a person, and refuses a round of a project the caller cannot see. It skips comments that already have a holder. Audit action `comment.auto_assigned`, actor null.
- `app.round_touched`: only `auto = false` rows count; `comment.auto_assigned` is not in its action list.
- Called in the same transaction by `send` (also additions), `record_feedback`, and an accepted extra round (`decide_extra`).

- [ ] Failing tests: uploader gets it; deactivated, ended and Lead uploader go to the only milestone assignee; two assignees leave it for the Lead; disputed and pending extra round are skipped; a Lead's manual choice is never overwritten by a late addition.
- [ ] Failing tests for D6: after a send, a second send joins round 1; after "In progress", "Done", manual assign or a new version it makes round 2. Race test with two connections (Review Focus 1), both orders.
- [ ] Leak test: the client's send response, round panel, live hints and history are byte-equal with and without automatic assignment.
- [ ] Notices: the artist gets one message per round, not one per comment. The Lead gets an in-app note only when every comment found a holder; email and WhatsApp as today when one did not.
- [ ] Implement, run the targeted tests, commit.

### Task 4: Pass on (server)

**Files:** `0048_hand_over.sql`, `db/src/hand_over.rs`, `db/src/project_people.rs`, `api/src/routes/{hand_over,mod}.rs`; tests `api/tests/it/hand_over.rs`, `perm_matrix.rs`.

**Interfaces:**
- `GET /api/projects/{id}/colleagues?for=hand_over|qc` returns `[{user_id, name, freelancer, on_project, free_from: date|null, busy_days: 0..5, suggested: bool}]`, suggested first. Built from `db::schedule` over the next 5 working days, with no project names in it.
- `POST /api/projects/{id}/hand-over {comment_ids: [1..50], to, reason?: up to 300 chars}` returns `{moved}`. Allowed to the current holder of **all** the comments, or to a holder of `comment.assign`. Codes: `project_archived | comment_closed | extra_round_pending | not_available | not_yours_anymore`.
- `project_members.guest boolean not null default false`. `hand_over::ensure_guest(conn, project, user, by, now)` is used by QC too. `release_if_unassigned` is unchanged for normal members; a guest is released when they hold no milestone, task, open comment or open QC request.

- [ ] Failing tests: D7 as a table (artist, freelancer on and off the project, deactivated, ended, client, self); all or nothing for 50 comments; reason stays studio-only.
- [ ] Race tests (Review Focus 3): two hand-overs at once, hand-over against Done, hand-over against a Lead's assignment.
- [ ] Guest tests: sees the project after the hand-over; a guest later given a milestone stays after the comment is closed; an ended freelancer cannot be brought back this way.
- [ ] Notices: new holder through today's 30-second hold, so Undo sends nothing; Lead in-app only; the old holder nothing. Undo is the same call back to the first person, and ends the guest access it gave.
- [ ] Implement, commit.

### Task 5: Pass on (screens)

**Files:** `web/src/lib/work/{PersonPicker,PassOnDialog,FixRow,WorkList}.svelte`, `web/src/lib/review/StudioCardActions.svelte`, `web/src/lib/studio/StudioHome.svelte`, `web/tests/e2e/pass-on.spec.ts`.

- [ ] vitest for the picker: groups `Suggested` and `Everyone else`, search from 9 people up, `free this week`, `free from tomorrow`, `busy 3 of 5 days`, `freelancer, on this project`.
- [ ] Playwright, following the mockup: pass one, pass all, reason, Undo, the new holder's My work, the Lead's note, and nothing under "Needs you". Keyboard only, 390 and 1440, axe.
- [ ] Two windows: the old holder's open page says `Meera has this now` and keeps typed text.
- [ ] Commit.

## Slice 3: peer QC

### Task 6: QC (server)

**Files:** `0049_qc.sql`, `db/src/{qc,versions,my_work}.rs`, `api/src/routes/{qc,my_work,versions}.rs`, notify catalogue and facts; tests `api/tests/it/qc.rs`, `db/tests/it/rls.rs`.

**Interfaces:**
- Table `app.qc_requests(id, studio_id, project_id, version_id, asked_by, checker_id, look_at up to 300, state: asked|passed|needs_work|withdrawn|reset, asked_at, answered_at)`, RLS studio only, one open request per version.
- `POST …/versions/{vid}/qc {checker, look_at?}`, `POST …/qc/{qid}/answer {passed: bool}`, `POST …/qc/{qid}/withdraw`. Only the checker answers. Codes: `own_work | version_frozen | empty_version | files_not_ready | qc_open | comment_needed | qc_changed | project_archived`.
- Studio version JSON gains `qc: {state, checker, asked_at, answered_at} | null`. `db::qc::passed(conn, version) -> bool` is used by Task 8.
- Any change of the version's items sets an open or passed request to `reset`, by trigger on `app.version_items`, so no writer can forget it.

- [ ] Failing tests: a checker who made the version or uploaded one of its files is `own_work`; `needs_work` without a studio comment by the checker since `asked_at` is `comment_needed`; the last colleague used on the project is suggested first.
- [ ] Race test (Review Focus 4): replace against Passed, both orders.
- [ ] Leak tests: no client endpoint, export, live hint or message changes with QC in any state.
- [ ] Notices: checker when asked (30-second hold); asker when answered; a reset tells the checker in-app; the Lead nothing. New templates `xp_qc_request` and `xp_qc_answer`.
- [ ] Implement, commit.

### Task 7: QC (screens)

**Files:** `web/src/lib/review/{QcDialog,QcBar,ReviewActions}.svelte`, `web/src/lib/project/{ShareBar,VersionDetails}.svelte`, `web/src/lib/work/WorkList.svelte`, `web/tests/e2e/qc.spec.ts`.

- [ ] Playwright, following the mockup: ask, comment, Needs work without a comment is stopped in words, Needs work, new draft starts as `Not checked yet`, Passed shows `QC passed by Meera, Thu 10 Dec`. The review room in QC says `Only the studio sees this`.
- [ ] One main button at a time in every state (vitest table over state, QC required, who shares, role).
- [ ] Commit.

## Slice 4: who shares

### Task 8: Sharing by artists, and the 5 minutes (server)

**Files:** `0050_sharing.sql`, `db/src/{share_queue,versions,studio_home}.rs`, `api/src/{share_runner,main}.rs`, `api/src/routes/{sharing,projects}.rs`; tests `api/tests/it/share_queue.rs`, `perm_matrix.rs`, `db/tests/it/rls.rs`.

**Interfaces:**
- `projects.share_by text not null default 'artist' check (share_by in ('artist','lead'))`, `projects.qc_required boolean not null default false`. `PUT /api/projects/{id}/sharing {share_by, qc_required}` needs `version.share`. Neither is in a client shape.
- `app.may_share_review(p_version uuid) returns boolean`: `version.share` on the project, **or** D11 and D12 with `share_by = 'artist'`. The API and the pending table's insert policy both use it; the role capabilities do not change.
- `app.pending_shares(version_id pk, studio_id, project_id, milestone_id unique, asked_by, asked_at, due_at, discard_drafts, reason)`, RLS studio only. A trigger refuses changes to the version and its items while it waits (`version_share_pending`).
- `POST …/share` returns `{due_at}` instead of `{client_number}`; `DELETE …/share` is the undo (the sharer or `version.share`; `already_shared` when too late). New codes: `qc_required` (a holder of `version.share` sends `reason`, 1 to 300 characters, kept in the audit), `share_pending`.
- `share_runner`: every 10 seconds, claims due rows with `for update skip locked`, runs `versions::share_with` as `asked_by` after checking `may_share_review` and QC again, deletes the row in the same transaction. A refusal deletes the row, writes `version.share_failed` and tells the sharer; if the sharer is no longer active, the Leads. It also ends guest access that has run out.

- [ ] Failing permission table: admin, lead, artist (own, other's, not on the project), freelancer, client, preview session; for each `share_by` and `qc_required`.
- [ ] Nothing at the client before `due_at`: versions, home, live, messages, media links. The deadline counts from the moment it really reaches them.
- [ ] Failing tests for Review Focus 2 and 5: each refusal at the end; two runners at once share once; a database restart during the run; a project archived while it waits.
- [ ] An artist with `client_drafting` gets `The client is still writing on the version they have. Try again later, or ask the Lead.` and may not discard.
- [ ] `version_ready_to_share` on the Lead's home only when `share_by = 'lead'`, and with required QC only after Passed. The Lead's in-app note: `Arjun Mehta shared Film, Version 1 with Orrin, QC passed by Meera`, or `, without QC`.
- [ ] Old tests that expect an instant share move to a helper that advances the test clock and runs the runner. No assertion is loosened.
- [ ] Implement, commit.

### Task 9: Sharing (screens)

**Files:** `web/src/lib/review/{ShareDialog,ReviewActions}.svelte`, `web/src/lib/project/ShareBar.svelte`, `web/src/lib/studio/{SharingSettings,ProjectPage}.svelte`, `web/tests/e2e/sharing.spec.ts`.

- [ ] Playwright, following the mockup: share after QC, without QC, `Share anyway`, Undo within the time (the client saw nothing), after the time, the Lead with a reason, both settings. The countdown survives a reload.
- [ ] The role page and the help pages say what the project setting allows.
- [ ] Commit.

## Task 10: Together

- [ ] Rolling upgrade test: 0048 to 0050 over a filled database of `ux-redesign`; `check-invariants.sh` holds; no function is defined in two of the new migrations by accident.
- [ ] Full Rust, vitest, Playwright and production suites; contract, clippy, fmt, secret scan.
- [ ] Independent review on the most capable model with three lenses: security and leaks, races, and "would a new artist or client understand this without help". Fix what it finds, test first.
- [ ] Update the help pages, the WhatsApp list (`xp_qc_request`, `xp_qc_answer`, hand-over uses the existing assignment template) **before** the Meta submission, the launch checklist, and the demo world and guide.
- [ ] Give the owner a running demo and a short list of decisions. No merge into main without the owner.

## Order

1 and 3 can start together. 2 follows 1. 4 follows 3, 5 follows 4. 6 follows 4 (picker data, guests), 7 follows 5 and 6. 8 follows 6, 9 follows 7 and 8. 10 is last. Each slice works on its own.

## Not in this plan

Download tracking, "Not available" days, "ask for 2 more days", load balancing, automatic approval, a "send now" button that skips the 5 minutes.
