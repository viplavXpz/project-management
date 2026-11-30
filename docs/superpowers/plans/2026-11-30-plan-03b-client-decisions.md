# Plan 3B: client decisions recorded by the studio, and the Plan 3 product calls

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Tasks are grouped into **waves**. The tasks inside one wave touch disjoint files and can run in parallel worktrees. A wave starts only after the previous wave is merged into `plan-03b-client-decisions`. Subagents (builders, testers, reviewers) run on **Sonnet 5.5**, following the user's standing rule.

**Goal:** Clients often agree things on a call, in a meeting, by email or on WhatsApp. A Lead or an Admin can now **record any client decision on the client's behalf**, with a short note saying how and when it was agreed, so the client never has to do it twice. A recorded decision has exactly the effect of the client's own (dates lock, a date moves, a milestone goes), and it is **honest everywhere**: the audit log, the studio's history, the client's history ("Confirmed by the studio on your behalf: agreed on a call, 30 Nov") and, from Plan 7, the client's notifications. A project can run with **no client login at all**. The mechanism is one shared primitive that Plan 4's review approvals and rounds reuse. The plan also carries the product calls made on 30 Nov for Plan 3: released finals can be withdrawn, the internal-review watermark stays the clients', artists and freelancers keep their download rights, EXR defaults to the ACES view, and the local stack moves to the owner's Backblaze B2 bucket with 30-day hidden-file retention. A review version shared before the plan was ever sent now names its milestone to the client.

**Architecture:**
- **Pure rules** in a new `domain::on_behalf` (agreement channel, date and note rules, subject kinds, client wording) and in `domain::media` (withdrawing a release).
- **One capability**, `client_decision.record` (studio-only), on Lead and Admin by default and offered to custom studio roles.
- **Migration 0021** adds `app.on_behalf_records` (who recorded, when, how and when it was agreed, the note), links from the decision rows (`plan_snapshots`, `date_change_requests`), a client-safe, append-only **`app.project_history`**, the withdrawal columns on `versions`, and a **database backstop**: a studio context can never write a client decision without an on-behalf record, and a client context can never attach one.
- **Request-side db functions** come in pairs: the client's own (unchanged contract) and a `record_*` twin that takes the recorder and the validated `Agreement` (`domain::on_behalf::Decider` names the two cases for shared helpers). Every path keeps Plan 2's order: project lock first, then the rule, then the write, its history row and its audit entry in one transaction.
- **API:** new "record" routes beside the client's own routes (which stay unchanged), a per-audience `GET …/history`, a withdraw route for finals, and the removal of the gates that assumed a client login (`no_client_lead`, `last_confirmer`).
- **SvelteKit:** one shared `RecordDecisionDialog` (reused by Plan 4's review page), one shared `History` list, record buttons on the studio project page, honest wording on the client page, withdrawal on Final delivery, and ACES as the EXR default.
- **Ops:** the local production stack switches from the dev Garage to the owner's B2 bucket; bucket lifecycle and CORS are set through B2's native API by a script that never prints a secret; the storage conformance suite runs against B2.

**Tech stack additions:** none in Rust or the web. Ops: `rclone/rclone` (pinned tag and digest, at least two weeks old) only if the local stack's existing media must be copied to B2 (T13).

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`: §2 (goals and anti-goals about agreed dates), §3 (roles), §4 (the plan and agreed dates), §5 (final delivery, watermarks), §6 (client progress), §10 (storage), §11 (one approval primitive). Task 17 amends §2, §3, §4, §5 and §11 with a dated "Changed 30 Nov (Plan 3B)" note; until then **this plan is the authority where they disagree**.

**Background reading:**
- Format and quality bar: Plan 3 (`2026-11-30-plan-03-media.md`) and its ledger `.superpowers/sdd/plan-03-media/progress.md` and gate findings `gate-findings.md` (P-14, W-16 and O-5 are the questions the 30 Nov product calls answer).
- Plan 2 (`2026-11-29-plan-02-projects-and-plans.md`) and its record (the agreed-date trigger, the change window of migration 0009).
- Review fixes (`2026-11-30-review-fixes.md`): removal requests (fix 4), who can confirm and `last_confirmer` (fix 17), `mutate()` (fix 20).
- Plan 4 (`docs/superpowers/plans/2026-11-30-plan-04-review.md` on branch `plan-04-review`): its "Changed by Plan 3B" section lists what Plan 4 reuses from here.

**Plan sequence:** 1 Foundation · 2 Projects and plans · 3 Uploads, storage, versions, media, final delivery, briefs · **3B Client decisions recorded by the studio; Plan 3 product calls; B2 on the local stack** · 4 Review: comments, rounds, approvals · 5 Schedule and My work · 6 Client home/progress · 7 Notifications, live updates · 8 Production hardening. Plan 4 has not been built; it builds on Plan 3B and its migrations start at 0022.

---

## Binding user decisions (30 Nov 2026)

**Record on the client's behalf (new requirement):**
- Clients agree things outside the portal: calls, meetings, email, WhatsApp. The studio must be able to **record any client decision on the client's behalf**, so the client does not do it twice.
- **Who:** Leads and Admins, through a new capability (on Lead and Admin by default, assignable to custom roles).
- **Required:** a short note saying how and when it was agreed. It is stored in the history and in the audit log.
- **Client view:** the client sees it in their history, for example "Confirmed by the studio on your behalf: agreed on call, 30 Nov".
- **Scope:** everything that can be agreed outside the tool: plan confirmation (first and updates), date-change and removal approvals and declines, review approvals and rounds (Plan 4), and final delivery acceptance.
- **No client login:** a project may run with no client login at all; the `no_client_lead` and `last_confirmer` gates must not block a studio-recorded flow.
- **Early sharing:** sharing a review version before the plan was ever sent stays allowed, but the client must see the milestone name.

**Product calls for Plan 3 (answers to the Plan 3 gate's P-14, W-16 and O-5):**
- **(a)** Released finals can be withdrawn.
- **(b)** The watermark on internal studio review is the same as the clients' ("same screen for artists and clients").
- **(c)** Freelancers may download originals and finals before release, because they upload them. Check the current defaults.
- **(d)** EXR is kept; the default view becomes ACES (`aces_sdr`); Standard stays as an option.
- **(e)** The local stack's storage moves to the owner's Backblaze B2 bucket. Its keys are in `deploy/.env` under `S3_*`; **never print the values**. Set a 30-day hidden-file retention on the bucket, set CORS, and run conformance against B2 (Plan 3 Task 21 has the steps).

## What earlier plans bind (do not re-decide)

- Code checks capabilities only through `domain::can`; anything inaccessible is an identical 404; per-audience structs with restricted keys absent; preview-as writes are `403 preview_read_only` (Plans 1–3).
- Agreed dates change only inside the transaction-local window `app.allow_agreed_change` (migration 0006 trigger, 0009 policies). Plan 3B keeps the trigger; recording opens the same window the client's paths open.
- `lock_project` (`FOR NO KEY UPDATE`) first on every write (review fix 5); before/after values in audit entries and history that survives deletion (B2-3).
- A plan never sent is the studio's private draft: the client sees no milestones of it (Plan 2 final review, I4). Plan 3B keeps that for the progress line; only a shared version's own milestone name becomes visible (D9).
- Clients see slot names and client numbers, never file names, studio numbers or studio people's names (Plan 3 D20).
- `mutate()` for every save; `confirmAction`, `toast`, `FormMessage`; every new error code gets a sentence in `web/src/lib/admin/errors.ts`.

## Decisions made while planning (ledger them as rulings; each says what changes if it is wrong)

- **D1 One primitive: the on-behalf record.**
  - `app.on_behalf_records(id, studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at)`. `subject_kind` is `plan_confirmation` or `date_change_decision` in Plan 3B; Plan 4 adds `round`, `approval` and `extra_round_request` by widening one check constraint.
  - A decision row points to its record through a nullable `on_behalf_id`. "Recorded by the studio" **is** `on_behalf_id is not null`; there is no second flag that could disagree.
  - The decision's actor column (`confirmed_by`, `decided_by`) holds the studio user who recorded it; the record says it was on the client's behalf.
  - Records are immutable (no update or delete for `xp_app`; a trigger refuses both).
  - *If wrong (for example, per-table columns preferred):* the record's four fields move onto each decision table; the API shapes stay.
- **D2 The capability `client_decision.record`.**
  - Catalogue row: group "Client decisions", label "Record client decisions made outside the portal", `StudioOnly`, mutating, not studio-global. The catalogue grows from 42 to 43 rows.
  - Built-in defaults: Admin (fixed set, so re-seeding tops it up) and Lead (`AllStudioExcept`, so new studios get it). Existing studios: **migration 0021 grants it to the built-in Lead and Admin roles** (re-seeding never tops up Lead). Custom roles get it only through the roles editor.
  - Never offered to client roles (`StudioOnly` keeps it off `client_offerable_caps`).
  - *If wrong (for example, Artists should record too):* one line in `roles.rs` and one grant in a migration.
- **D3 What a record holds, and who sees it.**
  - `via`: `call | meeting | email | whatsapp | other`. `agreed_on`: a calendar date in IST, not after today (IST), not before the project's creation day (IST). `note`: 1–300 characters after trimming, no control characters except newline. All three are required.
  - **The client sees `via`, `agreed_on` and the note**, never who recorded it ("the studio"). The record dialog says "The client sees this note in their history".
  - The studio sees all of it plus the recorder (named with `people.view_artist_names`, otherwise "Studio", the Plan 2 rule for studio names).
  - Refusals: `agreement_note_required`, `agreement_note_too_long`, `agreement_bad_characters`, `agreed_in_future`, `agreed_before_project`, `bad_channel`.
  - *If wrong (the note should be studio-only):* the client structs drop `note`; nothing else changes.
- **D4 Separate record routes; the client's routes do not change.**
  - `POST /api/projects/{id}/plan/record-confirmation`, `POST /api/date-changes/{id}/record-decision`, `POST /api/projects/{id}/date-changes/record` (D7). Each needs `client_decision.record`; the client's `confirm` and `decide` keep needing `plan.confirm` and `date_change.decide`, which stay `ClientOnly`.
  - Reason: one capability check per route, a clear contract, and no route that behaves differently by side.
  - *If wrong:* one route per decision with an optional `agreed` body; the db layer already takes a `Decider`.
- **D5 A database backstop for honesty** (the same idea as Plan 2's agreed-date trigger).
  - Trigger `app.guard_client_decision()` on `plan_snapshots` (insert and update) and `date_change_requests` (update). When a row becomes a client decision (`status` becomes `confirmed`; or `approved` / `declined`):
    - a **studio** context must set `on_behalf_id` to a record of the same project whose `subject_kind` and `subject_id` match the row;
    - a **client** context must leave `on_behalf_id` null and be the actor (`confirmed_by` / `decided_by` = `app.current_user_id()`);
    - a context without a user (the migrator, maintenance) is not checked.
  - Withdrawing a request (`pending → withdrawn`) is a studio action and carries no record.
  - *If wrong:* the trigger is one function; dropping it leaves the application rule in place.
- **D6 Recording a plan confirmation.**
  - From **Sent**: the same rules as the client's confirm (version check, snapshot against live rows: `plan_changed`; `already_confirmed`).
  - From **Draft** (never sent, or changed since it was sent, or a reopened plan update): the send rules run (`empty_plan`, `delivery_required`, `dates_out_of_order`, `dates_not_set`), then a snapshot is inserted directly as `confirmed`, with `sent_by = confirmed_by = recorder`, `sent_at = confirmed_at = now`, and the record linked. Earlier sent or confirmed snapshots are superseded as in `send`.
  - **Exactness:** the request carries the client-facing dates the lead saw (`dates: [{milestone_id, due_date}]`, and `version` when the plan is Sent). Under the project lock the server compares them with the live client-facing view; any difference is `409 plan_changed` and nothing is locked. This is Plan 4 D9's rule applied to plans.
  - *If wrong (recording from Draft is too easy):* allow recording only from Sent (one branch); the lead then presses Send first.
- **D7 Recording date changes.**
  - On a **pending request**: approve or decline on the client's behalf, through the client's own `decide` rules (`plan_sent`, `request_stale`, `planned_end_after_new_date`, `dates_out_of_order`, `already_decided`).
  - **One step, "Record an agreed change"**: request and approval in one transaction (needs `date_change.request` and `client_decision.record`), for a change agreed before it was ever raised in the portal. Both audit entries (`date_change.requested`, `date_change.approved`) carry the record. Only approvals: a change the client refused outside the portal changes nothing and needs no record.
  - *If wrong (one-step should not exist):* remove one route; the two-step path stays.
- **D8 No gate assumes a client login.**
  - `plan/send` no longer refuses `no_client_lead`. It answers `200` with `notices: ["no_client_confirmer"]` when nobody at the client can confirm in the portal ("Nobody at the client can confirm in the portal. Record their confirmation here when they agree.").
  - `last_confirmer` disappears as a refusal everywhere: removing or changing the role of a client person, withdrawing an invitation, deleting an invitee, deactivating a client user. `has_confirmer` and per-person `can_confirm` stay as information; the People screen warns in its confirm dialog before the last one goes while something waits.
  - *If wrong:* the refusals come back by restoring one condition in each of five call sites (listed in Task 6).
- **D9 An early-shared version names its milestone.**
  - `VersionClient` and the client review page get `milestone_name` and `milestone_kind`, the version's milestone as it is now. The client versions page groups under that name even when the plan was never sent; the "Other" group goes.
  - The progress line, dates and other milestones of a never-sent plan stay hidden (I4 holds).
  - *If wrong (a rename the studio has not sent should stay hidden, P-14):* store `milestone_name` on the version at first share and show that instead (one column, one query).
- **D10 One client-safe history: `app.project_history`.**
  - Append-only rows written in the **same transaction** as the event: `plan_confirmed`, `date_change_approved`, `date_change_declined`, `finals_released`, `finals_withdrawn` (Plan 4 adds review kinds).
  - Columns: `kind`, `at`, `happened_on` (the IST day it happened: `agreed_on` for a recorded decision), `actor_side` (`client` | `studio`), `actor_id`, `on_behalf_id`, `subject_id`, `facts jsonb`. `facts` holds only client-safe values (milestone name as the client was told it, change kind, from and to dates, plan version, a final's client number and label, the withdrawal reason) plus, for client actors only, `actor_name` as it was at the time.
  - Clients read their projects' rows; studio users read them and join the recorder's name. Nobody updates or deletes them.
  - Migration 0021 **backfills** it from existing confirmations, decided requests and releases, so history starts complete.
  - Reason: the audit log is studio-only by design and holds studio data; the client needs a history that is safe to read in SQL. One table also gives Plan 6 (client home) and Plan 7 (notifications) a single source.
  - *If wrong:* a view that unions the source tables can replace the table behind the same API.
- **D11 Withdrawing released finals (product call a).**
  - `POST …/versions/{vid}/withdraw {reason}` (`version.share`). Reason 1–300 characters, required, **shown to the client**.
  - Effect: `released_at` and `released_by` become null; `withdrawn_at`, `withdrawn_by`, `withdraw_reason` are set; `ever_released` stays true. The client no longer sees the version, its masters or their links (row-level security already hides unreleased finals); a link issued in the last 5 minutes still works until it expires (residual, stated in the dialog and the README).
  - The version stays **frozen and undeletable** (`ever_released`), its download log stays, its client number stays.
  - **Re-release** of the same version is allowed (for a mistaken withdrawal) and clears the withdrawal columns; correcting masters means a new final version.
  - Allowed on archived projects, like unsharing: taking something back from a client is always possible.
  - Every rule that meant "this version was ever released" switches from `released_at is not null` to `ever_released` (Task 2 lists them).
  - *If wrong (withdrawal should be final):* refuse re-release with `final_withdrawn`.
- **D12 The internal-review watermark is the clients' (product call b).** No behaviour change: Plan 3 D10 already draws the same overlay, built from the viewer's own name, contact and project, for every audience and every review file, internal ones included. Plan 3B pins it with tests and states it in the watermark settings ("Artists and clients see the same watermark, with their own name").
- **D13 Artists and freelancers (product call c).**
  - Verified: the built-in Artist and Freelancer roles hold `files.view_internal` and `final.download`, so `download_right` already lets them download review originals and finals before release, and they see the download log. Plan 3B pins this with tests and changes nothing in downloads.
  - "Because they upload them": the defaults lack `final.upload`, so today they cannot upload masters. Plan 3B **adds `final.upload` to the Artist and Freelancer defaults** (new studios through `roles.rs`; existing built-in roles through migration 0021). Release stays with `version.share` (Lead, Admin).
  - *If wrong:* remove the cap from the two roles (one line and one migration statement). This is also listed as question 4 for the owner.
- **D14 EXR defaults to ACES (product call d).**
  - New EXR uploads get `exr_view = 'aces_sdr'` when the upload begins; the worker treats a missing view as ACES. Existing EXR files with no view get `'standard'` from migration 0021, because that is what they were rendered with: nothing changes silently.
  - The ACES view reads the EXR's `chromaticities` header: Rec.709 primaries → input "Linear Rec.709 (sRGB)"; AP1 → ACEScg; AP0 → ACES2065-1; missing → ACEScg, flagged `assumed_acescg` (studio-only sentence: "No colour space in the file; read as ACEScg"). The output is the ACES 1.0 SDR view for an sRGB display.
  - Labels: "ACES (default)" and "Standard (no tone curve)". Re-processing offers both.
  - *If wrong (the renders' colour space is always one value):* fix the input colour space and drop the header read (one function).
- **D15 The local stack on B2 (product call e).**
  - The local production stack (`deploy/docker-compose.yml` on this machine) uses the owner's B2 bucket. `scripts/use-b2-storage.ps1` maps `S3_ENDPOINT`, `S3_BUCKET`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY` onto the `STORAGE_*` names the stack reads, derives `STORAGE_REGION` from the endpoint host (`s3.<region>.backblazeb2.com`), sets `STORAGE_PUBLIC_ENDPOINT = STORAGE_ENDPOINT`, and keeps the Garage lines in `deploy/.env.garage-backup` (git-ignored by `.env.*`). It prints the bucket name and region only.
  - Bucket settings use **B2's native API** (`b2_update_bucket`), because B2's S3 API does not manage B2 lifecycle rules: one rule for every file, `daysFromHidingToDeleting: 30`, `daysFromUploadingToHiding: null`, `daysFromStartingToCancelingUnfinishedLargeFiles: 8`; CORS from the existing `b2-cors` example for `https://<APP_HOST>` only. If the application key cannot change bucket settings, the script prints the JSON to paste into the B2 web UI and stops (a [USER] step).
  - `S3Store::ensure_bucket_dev` **refuses non-local endpoints**, so the dev helper and the conformance suite can never overwrite the B2 rules.
  - Automated tests and dev servers stay on Garage (Plan 3 D23); only the local production stack and one conformance run use B2.
  - *If wrong (the owner wants dev on B2 too):* add the dev origins to the CORS rule; nothing else.
- **D16 Recorded decisions change turn, stage and health exactly like the client's.** No change to `domain::planning`: it reads plan status and pending requests, which the recorded paths write the same way.
- **D17 Corrections.** A record cannot be edited or undone. A mistaken recording is corrected through the normal flow (for example, a new date-change request, recorded again with a note that says it corrects the earlier one). Both stay in the history. Listed as question 2.
- **D18 Final delivery acceptance.** Plan 3 has no client step for final delivery: release is the studio's. The client's acceptance is the approval of the delivery review that gates release, which Plan 4 builds with the on-behalf path (Plan 4 D23, as changed). Plan 3B only makes release honest (D11) and records releases and withdrawals in the history.
- **D19 Locking and races.** Every record path takes `lock_project` first, like the client's paths. A client confirming in the portal while a Lead records the same plan gives one confirmation and one `already_confirmed`; the same for a date-change decision (`already_decided`).
- **D20 Preview-as** never records: the capability is mutating, so `can()` refuses it, and the routes answer `403 preview_read_only` like every write.
- **D21 Migration 0021 only.** Fixes found by QA or review amend 0021 **only while no persistent database has applied it** (the per-run test databases do not count; Task 0 and Task 14 record whether the dev database or the local stack applied it). After that, fixes take 0022 and Plan 4 shifts by one (its Task 0 checks the highest number). Never edit 0001–0020.
- **D22 Test strategy:** as Plan 3 (db tests through `with_user` and as `xp_app`; API tests on `MemoryStore`; worker tests in the worker image; Playwright on the `chrome` channel; vitest for pure TypeScript), on the test tooling as it is on `main` when Task 0 runs (`scripts/test-db.ps1 -Port <n>`, one port per agent from 5551; Playwright specs use the shared stack helpers and their own database, if merged by then). The B2 run (Task 13) is the only test that uses the owner's bucket.

## Global Constraints (in addition to Plans 2 and 3, which all still hold)

- **Tables:** every new table carries `studio_id` with composite foreign keys, `ENABLE` and `FORCE ROW LEVEL SECURITY`, `owner_all` for `xp_migrator`, and separate read and write policies for `xp_app`. `on_behalf_records` and `project_history` have **no update or delete grant** for `xp_app`, and a trigger refuses both for everyone except the owner.
- **Capabilities:** recording needs `client_decision.record` via `scope::require_in`; nothing checks role names; a caller without it gets the identical 404 (or `403 preview_read_only` in a preview).
- **Per-audience structs:** `OnBehalfClient` / `OnBehalfStudio`, `HistoryEntryClient` / `HistoryEntryStudio`. Client JSON never contains `recorded_by`, a studio user id or name, `actor_id`, or `on_behalf_id`; tests scan keys.
- **Audit:** recorded decisions use the **same actions** as the client's (`plan.confirmed`, `date_change.requested`, `date_change.approved`, `date_change.declined`) with `data.on_behalf = {id, via, agreed_on, note}`; the actor is the recorder. New actions: `version.withdrawn`, `version.released` (with `rerelease: true` after a withdrawal). Before and after values as always.
- **Wording:** people read "on your behalf" (client) and "for the client" (studio); never "override", never "proxy". The client never reads a studio person's name.
- **Locking:** `lock_project` first on every new write; record paths and client paths share it.
- **Secrets:** no value of `S3_*`, `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY` or any other credential is printed, logged, written to the ledger or committed. Scripts read them into memory and print names only. `docker compose config` output (which expands values) is only ever redirected to a file in the scratch directory that is deleted at once.
- **Web:** Svelte 5 runes; `mutate()`; client flows at 375 px with no horizontal scroll; WCAG 2.2 AA; colour never the only signal; focus returns to the trigger after every dialog.
- **Test registration:** one binary per crate (`crates/{api,db}/tests/it/*.rs`, `mod x;` in `main.rs`). `openapi.json` and `schema.d.ts` are regenerated **only** in Task 9 and later waves.
- **Migrations:** 0021 only (D21).

## Review Focus (what the final reviewers must try to break)

1. **A client decision with no trace.** A studio context writes a confirmation or an approval without an on-behalf record (API bug or direct SQL as `xp_app`); a client context attaches a record; a record is edited or deleted afterwards. Expected: refused at the database. Tests: Task 2 `studio_cannot_decide_without_a_record_in_sql`, `client_cannot_attach_a_record`, `records_and_history_are_immutable`.
2. **Recording without the right.** An artist, a client lead, a custom studio role without the capability, a preview of a Lead, a Lead from another studio, a forged request id. Expected: identical 404, or `403 preview_read_only`; nothing written. Tests: Task 7 `record_needs_the_capability`, `preview_cannot_record`, `forged_request_ids_are_identical_404s`.
3. **Honesty in every audience.** The client's history and plan and date views say "on your behalf" with how, when and the note, and never a studio name; the studio sees the recorder; the audit entry carries the record. Tests: Task 7 `client_history_says_recorded_by_the_studio`, `client_history_keys_have_no_studio_identity`, `recorded_decisions_are_audited_with_the_record`.
4. **Races.** A client confirms while a Lead records; a client decides while a Lead records; two Leads record at once; a lead edits the plan while another records it. Expected: exactly one decision; the other gets `already_confirmed`, `already_decided` or `plan_changed`. Tests: Task 5 `client_confirm_and_studio_record_race_one_wins`, `client_decide_and_studio_record_race_one_wins`, `record_from_draft_refuses_changed_dates`.
5. **No client login.** A project with no client members: send (notice), record the confirmation, request and record a date change, record an agreed change in one step, remove the only client person while a request waits. Expected: all succeed. Test: Task 7 `project_without_client_login_runs_end_to_end`.
6. **Agreed dates.** A recorded confirmation locks exactly the dates the lead saw; a recorded approval moves only `agreed_date`; the agreed-date trigger still refuses every other path. Tests: Task 5 `record_from_draft_locks_what_was_shown`, Task 2 `agreed_date_trigger_still_guards`.
7. **Withdrawn finals.** After a withdrawal the client gets 404 for the version, its manifest and a new download; items stay frozen; delete is refused; the download log stays; re-release keeps the client number; history shows both. Tests: Task 6 `withdrawn_final_is_frozen_and_hidden`, Task 8 `client_download_after_withdraw_is_404`, `rerelease_keeps_client_number`.
8. **Early share.** A client of a never-sent plan sees the shared version with its milestone's name and nothing else of the plan (no milestones list, no dates, no other names). Tests: Task 7 `early_shared_version_names_only_its_milestone`; Task 11 `client_sees_the_milestone_of_an_early_shared_version`.
9. **Secrets.** No credential value in any log, ledger, commit, test output or terminal transcript of Task 13. Test: Task 13 Step 7 `secret_scan` (the script loads the values into memory and reports only "found / not found" per file).
10. **The migration on existing data.** History backfill equals the existing decisions; existing EXR files keep `standard`; built-in Lead, Admin, Artist and Freelancer roles gain their new defaults and custom roles are untouched; "ever released" rules keep protecting released finals. Tests: Task 2 `backfill_matches_existing_decisions`, `existing_exr_files_keep_standard`, `builtin_roles_gain_new_defaults_custom_roles_do_not`, `released_finals_stay_frozen_after_migration`.

---

## File structure

```
crates/domain/src/on_behalf.rs                 # the primitive's rules (Task 1)
crates/domain/src/{capability.rs, can.rs, ids.rs, lib.rs, media.rs}   # cap, ids, withdraw rules (Task 1)
crates/db/migrations/0021_client_decisions.sql # records, history, links, withdraw columns, guards, grants, backfills (Task 2)
crates/db/src/{on_behalf.rs, history.rs}       # db primitive (Task 2)
crates/db/src/roles.rs                         # defaults (Task 2)
crates/db/src/testing.rs                       # + on_behalf(), history fixtures (Task 2)
crates/db/tests/it/client_decisions_schema.rs  # Task 2
crates/worker/src/pipelines/image.rs, crates/db/src/uploads.rs, crates/worker/tests/image.rs   # Task 3
crates/storage/src/s3.rs, crates/storage/tests/conformance.rs, scripts/{use-b2-storage.ps1, b2-bucket.ps1, with-storage-env.ps1, secret-scan.ps1}   # Task 4
crates/db/src/{plans.rs, date_changes.rs}, crates/db/tests/it/recorded_decisions.rs   # Task 5
crates/db/src/{versions.rs, finals.rs, worker_side.rs, project_people.rs, users.rs}, crates/db/tests/it/finals_withdraw.rs   # Task 6
crates/api/src/routes/{plans.rs, date_changes.rs, history.rs, versions.rs}, crates/api/tests/it/{record_decisions.rs, history.rs}   # Task 7
crates/api/src/routes/{sharing.rs, finals.rs, project_people.rs, admin_users.rs, invitations.rs}, crates/api/tests/it/withdraw.rs   # Task 8
web/src/lib/api/{openapi.json, schema.d.ts}, web/src/lib/admin/errors.ts, web/src/lib/ui/{record.svelte.ts, RecordDecisionDialog.svelte, mutate.svelte.ts},
web/src/routes/+layout.svelte, web/src/routes/(app)/projects/[id]/+page.server.ts, web/src/lib/project/{History.svelte, history.ts, history.test.ts, types.ts}, crates/api/src/test_support.rs   # Task 9
web/src/lib/project/{StudioProject.svelte, MilestoneCard.svelte, ProjectPeople.svelte}, web/tests/e2e/record-decisions.spec.ts   # Task 10
web/src/lib/project/ClientProject.svelte, web/src/routes/(app)/projects/[id]/{+page.svelte, versions/+page.svelte, versions/[vid]/+page.svelte}, web/tests/e2e/client-history.spec.ts   # Task 11
web/src/lib/project/{DeliveryList.svelte, files.ts, VersionList.svelte, versions.ts, versions.test.ts}, web/src/routes/(app)/projects/[id]/delivery/**,
web/src/lib/project/ProjectSettings.svelte, web/tests/e2e/delivery-withdraw.spec.ts   # Task 12
deploy/backup/README.md, deploy/docker-compose.local.yml (comment only), README.md, docs/…   # Tasks 13, 17
```

## Waves

| Wave | Tasks (parallel inside a wave) | Gate to the next wave |
|---|---|---|
| 0 | T0 preconditions and branch | `main` has Plan 3 and the test tooling; highest migration is 0020 |
| 1 | T1 domain rules · T3 EXR ACES default · T4 storage guard and B2 scripts | merged; `cargo test --workspace` green |
| 2 | **T2 alone**: schema, guards, history, db primitive (0021); it imports T1's types | merged; `cargo test --workspace` green |
| 3 | T5 db: recorded plan and date decisions · T6 db: withdrawal, history of releases, no login gates | merged; db and api suites green |
| 4 | T7 API: record routes, history, early-share name · T8 API: withdraw, delivery shapes, gates, pins for (b) and (c) | merged; then **T9 alone** (contract, error sentences, shared web primitives, seed) |
| 5 | T10 web studio project · T11 web client pages · T12 web delivery and EXR labels | merged; `npm run check` 0 errors; vitest green |
| 6 | T13 **B2 on the local stack [uses the owner's keys]** · T14 verification · T15 browser QA (parallel testers) · T16 independent review gate · T17 spec amendments, record, README | review verdict "ready", no open Critical or Important item |

Tasks are numbered by topic, not by wave: Task 2 runs in wave 2, after Task 1. T13 runs first in wave 6 (it changes the stack the QA lanes use for the B2 lane); T14 to T17 follow in order.

## Concurrency and locking rules

1. **Lock order** (unchanged from Plans 2 and 3): project (`lock_project`, `FOR NO KEY UPDATE`) → snapshot or request (`FOR UPDATE`) → milestones → version (`FOR UPDATE`). The on-behalf record and the history row are inserts after the locks; they lock nothing.
2. **Record before decision:** inside the locked transaction, the record is inserted first (with the subject's id, generated in Rust when the subject is new), then the decision row with `on_behalf_id`, then the history row, then the audit entry. The trigger (D5) sees the record.
3. **Client and studio paths share the project lock**, so `already_confirmed` / `already_decided` decide races (D19).
4. **One-step agreed change** (D7) runs request then decision in one transaction under one project lock; a pending request on the milestone refuses it with `request_pending`, as the request alone would.
5. **Withdraw and release** take the project lock, then the version lock, like release does today.

## Timeouts and limits

| Where | Value | On exceeding |
|---|---|---|
| Agreement note | 1–300 characters after trimming; no control characters except newline | `422 agreement_note_required \| agreement_note_too_long \| agreement_bad_characters` |
| `agreed_on` | project creation day (IST) … today (IST) | `422 agreed_before_project \| agreed_in_future` |
| Withdrawal reason | 1–300 characters | `422 withdraw_reason_required \| withdraw_reason_too_long` |
| A download link issued before a withdrawal | lives its 5 minutes | stated residual |
| B2 native API calls (Task 13 scripts) | 30 s per call, no retries that could double-apply | the script stops and prints the step that failed |

---

### Task 0: Preconditions and branch

**Files:** none (ledger only: `.superpowers/sdd/plan-03b-client-decisions/progress.md`)

- [ ] **Step 1:** Confirm on `main`: Plan 3 merged (`git log --oneline main | grep "merge: Plan 3"`), the highest migration is `0020_worker_gate.sql`, and the test tooling the peer session prepared is merged or not (record which: `scripts/test-db.ps1` options, Playwright stack helpers). If another migration landed, shift 0021 here and in Plan 4's "Changed by Plan 3B" section, and say so in the ledger.
- [ ] **Step 2:** Create `plan-03b-client-decisions` from `main`. Record whether the dev database (5544) or the local stack will apply 0021 before the gate (D21): the default is **no** (tests use per-run databases; the local stack migrates in Task 14 Step 3 only after the gate).
- [ ] **Step 3:** Confirm Plan 4 is not being built (`.superpowers/sdd/plan-04-review/progress.md` says "STOPPED"). Write the ledger header (plan path, base commit, rulings so far). Commit nothing.

---

## Wave 1

### Task 1: Domain rules: the on-behalf primitive, the capability, withdrawal

**Files:**
- Create: `crates/domain/src/on_behalf.rs`
- Modify: `crates/domain/src/{lib.rs, ids.rs, capability.rs, can.rs, media.rs}`
- Modify, mechanically only: **every existing `VersionFacts { … }` constructor** outside the domain (`grep -rn "VersionFacts {" crates`; at least `crates/db/src/versions.rs`), giving each `ever_released: <its current released value>, withdrawn: false`, so the workspace builds. Task 6 fills the real values.

**Interfaces (exact names; later tasks and Plan 4 import these):**
```rust
// on_behalf.rs (text enums use the planning.rs `text_enum!` pattern: as_str/parse, serde snake_case, ToSchema)
pub enum Channel { Call, Meeting, Email, Whatsapp, Other }      // 'call'|'meeting'|'email'|'whatsapp'|'other'
pub enum SubjectKind { PlanConfirmation, DateChangeDecision }   // 'plan_confirmation'|'date_change_decision'; Plan 4 adds Round, Approval, ExtraRoundRequest
pub struct AgreementInput { pub via: String, pub agreed_on: NaiveDate, pub note: String }   // as received
pub struct Agreement { pub via: Channel, pub agreed_on: NaiveDate, pub note: String }       // validated; note trimmed
pub const MAX_AGREEMENT_NOTE: usize = 300;
pub fn validate_agreement(a: &AgreementInput, today_ist: NaiveDate, project_created_ist: NaiveDate) -> Result<Agreement, &'static str>
    // "bad_channel" | "agreement_note_required" | "agreement_note_too_long" | "agreement_bad_characters"
    // | "agreed_in_future" | "agreed_before_project"
pub fn via_phrase(c: Channel) -> &'static str     // "on a call" | "in a meeting" | "by email" | "on WhatsApp" | "outside the portal"
pub enum Decider { Client { user: UserId }, Studio { recorder: UserId, agreement: Agreement } }
impl Decider { pub fn actor(&self) -> UserId; pub fn on_behalf(&self) -> Option<&Agreement>; pub fn side(&self) -> Side }
pub fn may_record(p: &Principal, project: ProjectId) -> bool  // p.side == Studio && can(p, Cap::ClientDecisionRecord, Some(project)) (preview → false via can)
// capability.rs: one new catalogue row
ClientDecisionRecord, "client_decision.record", "Client decisions", "Record client decisions made outside the portal", StudioOnly, true, false;
// ids.rs
OnBehalfId, HistoryEntryId
// media.rs
pub struct VersionFacts { /* existing */ pub ever_released: bool, pub withdrawn: bool }   // `released` keeps meaning "released now"
pub fn can_withdraw(v: &VersionFacts) -> Result<(), &'static str>          // "not_final" | "not_released"
pub fn validate_withdraw_reason(raw: &str) -> Result<String, &'static str> // "withdraw_reason_required" | "withdraw_reason_too_long" (300)
// changed rules:
//   can_edit_items: version_frozen when ever_shared || ever_released (not `released`)
//   can_delete:     version_shared when ever_shared || ever_released
//   can_release:    allowed on a withdrawn version (ever_released && !released); already_released only when released now
```

- [ ] **Step 1: Write the failing tests:**
  - `on_behalf.rs` `mod tests`:
    - `agreement_validation_table`: every channel key parses and an unknown one is `bad_channel`; note `""`, `"   "` → `agreement_note_required`; 300 characters (after trimming) pass and 301 → `agreement_note_too_long`; a NUL or a tab → `agreement_bad_characters`, a newline passes; `agreed_on` = today passes, tomorrow → `agreed_in_future`, the project's creation day passes, the day before → `agreed_before_project`; the trimmed note is what comes back.
    - `via_phrases`: the five phrases above, exactly.
    - `decider_reports_actor_and_side`.
    - `may_record_table`: built-in Lead and Admin → true; Artist → false; a client principal holding the key in stored data → false (the `can` rule for `StudioOnly`); a preview of a Lead → false; a custom studio role with the capability and scope `assigned`, on a project it is assigned to → true, elsewhere → false.
  - `can.rs`: `catalogue_has_exactly_the_brief_rows` now expects 43; `client_offerable_excludes_locked` also asserts `client_decision.record` is not offered.
  - `media.rs`: `version_rules_table` gains rows: a withdrawn final (`ever_released`, not `released`) → `can_edit_items` = `version_frozen`, `can_delete` = `version_shared`, `can_release` = Ok, `can_withdraw` = `not_released`; a released final → `can_withdraw` Ok, `can_release` = `already_released`; a review version → `can_withdraw` = `not_final`. `withdraw_reason_rules`.
- [ ] **Step 2: Run** `cargo test -p domain on_behalf media can`.
  Expected: FAIL (module and functions missing; the catalogue test counts 42).
- [ ] **Step 3: Implement.** Re-export the module and the two ids.
- [ ] **Step 4: Run** `cargo test -p domain`, `cargo clippy -p domain --all-targets -- -D warnings` and `cargo build --workspace`.
  Expected: `test result: ok` for every domain test (Plans 2–3 included); clippy reports nothing; the workspace builds.
- [ ] **Step 5: Commit** `feat(domain): on-behalf agreements, the client_decision.record capability, withdrawing a release`.

### Task 3: EXR defaults to ACES (product call d)

**Files:** `crates/worker/src/pipelines/image.rs`, `crates/worker/tests/image.rs`, `crates/db/src/uploads.rs` (only `begin`: set `exr_view = 'aces_sdr'` when the classified format is EXR), `crates/db/tests/it/uploads.rs` (one test)

**Interfaces:**
- `ExrView::from_key(None)` → `AcesSdr`; `from_key(Some("standard"))` → `Standard`; anything else → `AcesSdr`.
- `pub enum ExrPrimaries { Rec709, Ap1, Ap0, Unknown }` and `pub fn exr_primaries(info: &str) -> ExrPrimaries` (parses the `chromaticities` line of `oiiotool --info -v`, matching within 0.005).
- `oiio_args(…, view, primaries)`: for `AcesSdr`, `--iscolorspace` is `"Linear Rec.709 (sRGB)"`, `"ACEScg"`, `"ACES2065-1"` or `"ACEScg"` (Unknown, with the probe flag `assumed_acescg`), then `--ociodisplay:unpremult=0 "sRGB - Display" "ACES 1.0 - SDR Video"`. `Standard` is unchanged.

- [ ] **Step 1: Write the failing tests:**
  - Host unit tests: `exr_view_defaults_to_aces`, `exr_primaries_from_info_lines` (Rec.709, AP1, AP0, absent, garbled), `aces_args_follow_the_primaries` (string assertions), `standard_args_unchanged`.
  - In the worker image: `exr_default_is_aces_and_deterministic` (the fixture EXR without a view renders as ACES; two runs are byte-identical; it differs from `standard`), `exr_without_chromaticities_is_flagged_assumed_acescg`.
  - db: `begin_upload_sets_aces_for_exr` (an EXR upload's file row has `exr_view = 'aces_sdr'`; a PNG's is null).
- [ ] **Step 2: Run** `cargo test -p worker image`, `docker compose -f deploy/docker-compose.dev.yml run --rm worker-test image` and `cargo test -p db --test it uploads::begin_upload_sets_aces_for_exr`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** Add the studio sentence for `assumed_acescg` to the list Task 9 adds to `errors.ts` (ledger it for Task 9; do not edit web files here).
- [ ] **Step 4: Run** the same commands.
  Expected: PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(worker): EXR renders with the ACES view by default, input colour space from the file's chromaticities`.

### Task 4: Storage guard and the B2 scripts (no use of the owner's bucket yet)

**Files:**
- Modify: `crates/storage/src/s3.rs` (`ensure_bucket_dev` guard), `crates/storage/tests/conformance.rs` (the CORS test's origin and its set-up step)
- Create: `scripts/use-b2-storage.ps1`, `scripts/b2-bucket.ps1`, `scripts/with-storage-env.ps1`, `scripts/secret-scan.ps1`

**Interfaces:**
- `S3Store::ensure_bucket_dev` returns `StorageError::Rejected("dev bucket set-up refused: <host> is not a local endpoint")` unless the endpoint host is `localhost`, `127.0.0.1`, `[::1]`, `garage` or `host.docker.internal`. A pure helper `pub fn is_local_endpoint(url: &str) -> bool` carries the rule.
- Conformance `cors_preflight_allows_app_origin_put_and_get`: the origin comes from `STORAGE_TEST_ORIGIN` (default `http://localhost:5173`); the `ensure_bucket_dev` set-up runs only when `is_local_endpoint`, otherwise the test checks the bucket's existing rules.
- `use-b2-storage.ps1 [-EnvFile deploy/.env] [-Restore]`: reads `S3_ENDPOINT`, `S3_BUCKET`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY` without echoing; refuses unless the endpoint matches `^https://s3\.([a-z0-9-]+)\.backblazeb2\.com/?$`; writes the current `STORAGE_*` and `STORAGE_ORIGINS` lines to `deploy/.env.garage-backup`; rewrites `STORAGE_ENDPOINT`, `STORAGE_PUBLIC_ENDPOINT`, `STORAGE_REGION`, `STORAGE_BUCKET`, `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY` in place (other lines untouched, line order kept) and removes a stale `STORAGE_ORIGINS`; prints only `STORAGE_* now point at B2 bucket <name> in <region> (values not shown)`. `-Restore` puts the backup lines back.
- `b2-bucket.ps1 -Show | -Apply -Origin https://<APP_HOST> [-WhatIf]`: native API over HTTPS with `Invoke-RestMethod` (`b2_authorize_account` with the key in a Basic header built in memory; `b2_list_buckets` by name; `b2_update_bucket` with `lifecycleRules` and `corsRules`); `-Show` prints bucket type, lifecycle rules and CORS rules (no secrets); `-Apply` prints the before and after rules; a 401 or a missing capability stops with "The application key cannot change bucket settings. Paste this into the B2 web UI:" and the JSON; `-WhatIf` prints the JSON it would send.
- `with-storage-env.ps1 -- <command…>`: loads `STORAGE_*` from `deploy/.env` into the child process environment only, runs the command, and never prints them.
- `secret-scan.ps1 -Paths <files or folders>`: loads the credential values from `deploy/.env` into memory and reports per file `clean` or `CONTAINS A SECRET (<variable name>)`, never the value; exit code 1 when anything is found.

- [ ] **Step 1: Write the failing tests:** unit `ensure_bucket_dev_refuses_remote_endpoints` and `is_local_endpoint_table` in `s3.rs`; a Pester-free script self-test `scripts/use-b2-storage.ps1 -SelfTest` that runs against a generated temporary env file in the scratch directory (fake values) and asserts the rewrite, the backup, the restore and that the output contains none of the fake values.
- [ ] **Step 2: Run** `cargo test -p storage --lib` and `powershell -File scripts/use-b2-storage.ps1 -SelfTest`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same, plus `cargo test -p storage --test conformance` against Garage.
  Expected: PASS; the conformance suite still passes on Garage (count unchanged).
- [ ] **Step 5: Commit** `feat(storage): dev bucket set-up refuses remote endpoints; scripts to move the local stack to B2 without printing secrets`.

---

## Wave 2

### Task 2: Schema, guards, history and the db primitive (migration 0021)

**Files:**
- Create: `crates/db/migrations/0021_client_decisions.sql`, `crates/db/src/{on_behalf.rs, history.rs}`, `crates/db/tests/it/client_decisions_schema.rs`
- Modify: `crates/db/src/lib.rs` (two lines), `crates/db/src/roles.rs` (`ARTIST_CAPS` gains `Cap::FinalUpload`; nothing else), `crates/db/src/testing.rs` (fixtures only: `StudioFixture::{on_behalf, history_row, released_final}`), `crates/db/tests/it/main.rs` (one line), `crates/db/tests/it/auth_data.rs` (`builtin_role_capabilities_match_brief`: the new defaults)

**Interfaces:**
- **New tables:**
  - `app.on_behalf_records(id uuid pk default uuidv7(), studio_id, project_id, subject_kind text check in ('plan_confirmation','date_change_decision'), subject_id uuid not null, via text check in ('call','meeting','email','whatsapp','other'), agreed_on date not null, note text not null check (char_length(btrim(note)) between 1 and 300), recorded_by uuid not null, recorded_at timestamptz not null)`; FKs `(project_id, studio_id)` → projects on delete cascade, `(recorded_by, studio_id)` → users; unique `(subject_kind, subject_id)` (one record per decision); index `(project_id, recorded_at)`.
  - `app.project_history(id uuid pk default uuidv7(), studio_id, project_id, kind text check in ('plan_confirmed','date_change_approved','date_change_declined','finals_released','finals_withdrawn'), at timestamptz not null, happened_on date not null, actor_side text check in ('client','studio'), actor_id uuid null, on_behalf_id uuid null → on_behalf_records, subject_id uuid not null, facts jsonb not null default '{}')`; FK `(project_id, studio_id)` → projects on delete cascade; index `(project_id, happened_on desc, at desc)`; `check (on_behalf_id is null or actor_side = 'studio')`.
- **Altered tables:**
  - `app.plan_snapshots` + `on_behalf_id uuid null` → `on_behalf_records`; `check (on_behalf_id is null or status in ('confirmed','superseded'))`.
  - `app.date_change_requests` + `on_behalf_id uuid null` → `on_behalf_records`; `check (on_behalf_id is null or status in ('approved','declined'))`.
  - `app.versions` + `ever_released boolean not null default false`, `withdrawn_at timestamptz null`, `withdrawn_by uuid null`, `withdraw_reason text null check (char_length(btrim(withdraw_reason)) between 1 and 300)`; checks `(kind = 'final' or not ever_released)`, `(released_at is null or ever_released)`, `((withdrawn_at is null) = (withdrawn_by is null) and (withdrawn_at is null) = (withdraw_reason is null))`, `(withdrawn_at is null or released_at is null)`. Backfill `ever_released = (released_at is not null)`. `xp_app` update grant on the four columns.
- **Functions and triggers:**
  - `app.guard_client_decision()` (D5) on `plan_snapshots` before insert or update and `date_change_requests` before update. SECURITY INVOKER; it reads the record through a narrow SECURITY DEFINER helper `app.on_behalf_matches(p_record uuid, p_project uuid, p_kind text, p_subject uuid) returns boolean` so the check sees the real row.
  - `app.guard_append_only()` before update or delete on `on_behalf_records` and `project_history`: raises `append_only` unless `current_user = 'xp_migrator'`.
  - `app.guard_version_update()` replaced: `released_at` may go from a value to null only together with a new `withdrawn_at` (a withdrawal); from null to a value only for a never-released version or a withdrawn one (then `withdrawn_*` must become null in the same update); `ever_released` only false → true; the other rules of 0017 unchanged (`version_ever_shared`, `client_number_fixed`, `version_identity_fixed`, `internal_milestone`, `not_delivery_milestone`). The old `version_released` error remains for anything else.
  - **"Ever released" instead of "released now"** in: `app.guard_version_item()` (0019 version), `app.soft_delete_version()` (0017), `app.soft_delete_slot()` (0019). The client select policy on `app.versions` keeps `released_at is not null` (released now).
- **RLS `xp_app`:**
  - `on_behalf_records`: select when `project_id in visible_project_ids()` (both sides: the client history joins `via`, `agreed_on`, `note`); insert only when `current_side() = 'studio'`, `recorded_by = current_user_id()`, project visible. No update or delete.
  - `project_history`: select when the project is visible; insert when (`current_side() = 'studio'` and `actor_side = 'studio'`) or (`app.change_window_open()` and `actor_side = 'client'` and `actor_id = current_user_id()` and `on_behalf_id is null`). No update or delete.
  - `plan_snapshots`: the insert policy also accepts a studio insert of a `confirmed` snapshot (it already accepts studio inserts; the trigger demands the record).
- **Grants and data:**
  - `role_capabilities`: insert `client_decision.record` for every role with `builtin_key in ('admin','lead')`; insert `final.upload` for `builtin_key in ('artist','freelancer')` (`on conflict do nothing`). Custom roles are not touched.
  - `files`: `update app.files set exr_view = 'standard' where source_format = 'exr' and exr_view is null`.
  - `project_history` backfill (as the owner, inside the migration):
    - one `plan_confirmed` row per snapshot with `confirmed_at is not null` (actor `confirmed_by`, `actor_side 'client'`, `at = confirmed_at`, `happened_on` its IST day, `facts {version, actor_name}`);
    - one `date_change_approved|declined` row per request in those statuses (`facts {change_kind, milestone_name, from, to, actor_name}`);
    - one `finals_released` row per version with `released_at is not null` (`actor_side 'studio'`, `facts {client_number, label}`).
- **db primitive (`on_behalf.rs`, `history.rs`):**
  ```rust
  // on_behalf.rs
  pub struct OnBehalfRow { pub id: OnBehalfId, pub subject_kind: SubjectKind, pub subject_id: Uuid, pub via: Channel, pub agreed_on: NaiveDate,
      pub note: String, pub recorded_by: UserId, pub recorded_at: DateTime<Utc> }
  pub async fn insert(conn, project: ProjectId, kind: SubjectKind, subject: Uuid, a: &Agreement, by: UserId, now) -> Result<OnBehalfId>
  pub async fn get(conn, id: OnBehalfId) -> Result<Option<OnBehalfRow>>
  pub async fn project_created_ist(conn, project) -> Result<Option<NaiveDate>>   // for validate_agreement
  pub fn audit_value(id: OnBehalfId, a: &Agreement) -> serde_json::Value       // {"id","via","agreed_on","note"}
  // history.rs
  pub enum HistoryKind { PlanConfirmed, DateChangeApproved, DateChangeDeclined, FinalsReleased, FinalsWithdrawn }   // text enum
  pub struct NewHistory { pub kind: HistoryKind, pub actor_side: Side, pub actor: UserId, pub on_behalf: Option<OnBehalfId>,
      pub subject: Uuid, pub happened_on: NaiveDate, pub facts: serde_json::Value }
  pub async fn append(conn, project, e: &NewHistory, now) -> Result<()>        // client facts get actor_name filled here for client actors
  pub struct HistoryRow { pub id: HistoryEntryId, pub kind: HistoryKind, pub at: DateTime<Utc>, pub happened_on: NaiveDate,
      pub actor_side: Side, pub actor: Option<UserId>, pub facts: Value, pub on_behalf: Option<OnBehalfRow> }
  pub async fn list(conn, project, limit: i64) -> Result<Vec<HistoryRow>>     // RLS decides the audience; API strips per audience
  ```

- [ ] **Step 1: Write the failing tests** (`client_decisions_schema.rs`). Fixtures: a Lead, an Admin, an artist on P1, a client lead on P1, a client on P2; P1 with a sent plan, a pending date-change request on an agreed milestone, and a released final.
  - `studio_cannot_decide_without_a_record_in_sql`: as the Lead in SQL, `update plan_snapshots set status = 'confirmed', confirmed_by = <lead>` → raises `client_decision_unrecorded`; the same for `update date_change_requests set status = 'approved'`. With a matching record inserted first and `on_behalf_id` set → succeeds.
  - `record_must_match_the_subject`: a record of another subject, another kind or another project → raises.
  - `client_cannot_attach_a_record`: as the client lead inside the change window, a confirmation with `on_behalf_id` set → raises; a confirmation naming another user as `confirmed_by` → raises; their own plain confirmation → succeeds.
  - `client_cannot_insert_records`: as the client, `insert into on_behalf_records` → refused by policy.
  - `records_and_history_are_immutable`: update and delete on both tables as the Lead → raise `append_only` (or 0 rows by policy); as `xp_migrator` they work.
  - `history_insert_rules`: a studio insert with `actor_side 'client'` → refused; a client insert outside the change window → refused; inside it with itself as actor → succeeds; a client insert with an `on_behalf_id` → refused.
  - `client_reads_history_and_records_of_own_projects_only`: P1's client sees P1's rows; the P2 client sees none.
  - `withdrawal_columns_rules` (constraint table): withdrawn while released; withdrawn without a reason; `ever_released` true → false; a review version with `ever_released`; released after withdrawal without clearing `withdrawn_*` → each raises.
  - `withdrawn_final_items_stay_frozen`: after a withdrawal (owner-side update), an item insert or delete on that version → `version_frozen`; `app.soft_delete_version` → false; `app.soft_delete_slot` on its slot → false.
  - `released_finals_stay_frozen_after_migration`: a final released before 0021 has `ever_released = true`.
  - `agreed_date_trigger_still_guards`: as the Lead, `update milestones set agreed_date = …` outside the window still raises `agreed_date_locked`.
  - `backfill_matches_existing_decisions`: build a project with two confirmations, one approved and one declined request and one release **as the owner before applying 0021** (use the `sqlx::test` migrator up to 0020, seed, then run 0021), and assert five history rows with the right kinds, actors and IST days.
  - `existing_exr_files_keep_standard`.
  - `builtin_roles_gain_new_defaults_custom_roles_do_not`: after 0021, built-in Lead and Admin hold `client_decision.record`, Artist and Freelancer hold `final.upload`; a custom role copied from Lead before 0021 holds neither new key.
  - `insert_and_list_through_the_primitive`: `on_behalf::insert` then `history::append` then `history::list` returns the row with its record joined; a client actor's `actor_name` is filled.
- [ ] **Step 2: Run** `cargo test -p db --test it client_decisions_schema::`.
  Expected: FAIL (migration and modules missing).
- [ ] **Step 3: Write** the migration, the two modules, the fixtures and the `roles.rs` line.
- [ ] **Step 4: Run** `cargo test -p db --test it client_decisions_schema:: auth_data:: media_rls:: versions:: plans:: rls::`.
  Expected: PASS. Earlier tests that pin "released means frozen" still pass unchanged; `auth_data::builtin_role_capabilities_match_brief` passes with the new defaults. Clippy clean.
- [ ] **Step 5: Commit** `feat(db): on-behalf records, client-safe project history, withdrawable releases, decision backstop (0021)`.

---

## Wave 3

### Task 5: Recorded plan confirmations and date-change decisions (db)

**Files:**
- Modify: `crates/db/src/plans.rs`, `crates/db/src/date_changes.rs`
- Create: `crates/db/tests/it/recorded_decisions.rs`; modify `crates/db/tests/it/main.rs` (one line) and `crates/db/tests/it/plans.rs` (`send_refuses_without_a_client_lead` becomes `send_without_a_client_confirmer_gives_a_notice`)
- Modify the API test that pins the old behaviour: `crates/api/tests/it/people_access.rs`, only the function with the `no_client_lead` assertion (near line 670), which now expects `200` (Task 7 adds the notice and its own test). **Shared file, as with `main.rs`:** Task 6 edits a different function of the same file; the wave merge keeps both.

**Interfaces:**
```rust
// plans.rs
pub enum SendOutcome { Sent { snapshot: PlanSnapshotId, version: i32, no_confirmer: bool }, NotFound, Refused(&'static str) }   // "no_client_lead" removed
pub struct SeenDate { pub milestone: MilestoneId, pub due: NaiveDate }
pub enum RecordConfirmOutcome { Confirmed { version: i32, locked: Vec<MilestoneId> }, AlreadyConfirmed, PlanChanged, Refused(&'static str), NotFound }
pub async fn record_confirmation(conn, project, seen_version: Option<i32>, seen: &[SeenDate], recorder: UserId, a: &Agreement, now) -> Result<RecordConfirmOutcome>
    // D6: lock; Sent → confirm rules + seen dates; Draft → send rules + seen dates + confirmed snapshot; record first; history plan_confirmed
    // (studio actor, on_behalf, happened_on = agreed_on); audit plan.confirmed {version, locked, on_behalf}
pub async fn confirm(conn, project, version, by, now) -> Result<ConfirmOutcome>   // unchanged contract; now also appends history (client actor) in the window
pub struct OnBehalfView { pub via: Channel, pub agreed_on: NaiveDate, pub note: String, pub recorded_by: UserId, pub recorded_at: DateTime<Utc> }
// SnapshotRow and ClientSnapshotRow gain `on_behalf: Option<OnBehalfView>` (the client query never selects recorded_by: ClientSnapshotRow's type has no such field)
// date_changes.rs
pub async fn decide(conn, id, approve, note, by, now) -> Result<DecideOutcome>      // unchanged contract; appends history (client actor)
pub async fn record_decision(conn, id, approve: bool, recorder: UserId, a: &Agreement, now) -> Result<DecideOutcome>
    // same rules as decide; record (date_change_decision) before the status update; history (studio actor); audit with on_behalf
pub async fn record_agreed_change(conn, project, input: &RequestInput, recorder: UserId, a: &Agreement, now) -> Result<RecordChangeOutcome>
pub enum RecordChangeOutcome { Approved(DateChangeId), Refused(&'static str), NotFound }   // request refusals ∪ decide refusals
// DateChangeRow and the client row gain `on_behalf: Option<OnBehalfView>` (client row without recorded_by)
```
- `record_confirmation` validates nothing about the agreement itself (the API calls `validate_agreement`); it inserts the record and runs the rest under the same project lock.
- The client paths (`confirm`, `decide`) append their history row inside the change window they already open, with `actor_side 'client'` and `actor_id = by`.

- [ ] **Step 1: Write the failing tests** (`recorded_decisions.rs`, through `with_user` as the Lead unless stated):
  - `record_from_sent_confirms_and_links_the_record` (snapshot `confirmed`, `confirmed_by` = Lead, `on_behalf_id` set; agreed dates locked; one history row `plan_confirmed` with `actor_side 'studio'` and `happened_on = agreed_on`; one audit `plan.confirmed` with `on_behalf`).
  - `record_from_draft_locks_what_was_shown` (never-sent plan; one confirmed snapshot, version 1; dates locked equal the seen dates).
  - `record_from_draft_refuses_changed_dates` (seen dates differ from live → `PlanChanged`, nothing written, no record row).
  - `record_from_draft_applies_send_rules` (no delivery → `Refused("delivery_required")`; placeholder dates → `Refused("dates_not_set")`).
  - `record_plan_update_keeps_earlier_agreed_dates` (a reopened plan: earlier agreed dates untouched, the new milestone locked).
  - `client_confirm_and_studio_record_race_one_wins` (parallel connections: one `Confirmed`, the other `AlreadyConfirmed`; one history row; one audit entry).
  - `record_decision_approve_and_decline` (move, remove, make internal: same effects as the client's; declined leaves the date; history kinds right; `decision_note` stays null).
  - `record_decision_keeps_the_client_rules` (`plan_sent`, `request_stale`, `planned_end_after_new_date`, `dates_out_of_order`, `already_decided`).
  - `client_decide_and_studio_record_race_one_wins`.
  - `record_agreed_change_in_one_step` (request and approval in one transaction; two audit entries with the same record id; one history row; refusals: `request_pending`, `not_agreed`, `same_date`, `has_versions`, `delivery_required`).
  - `client_paths_write_client_history` (the client's own confirm and decide each append one `actor_side 'client'` row with their name).
  - `send_without_a_client_confirmer_gives_a_notice` (no client people: `Sent { no_confirmer: true }`).
  - `client_rows_never_carry_the_recorder` (the client snapshot and request rows: `on_behalf` has via, date and note; the type has no recorder).
- [ ] **Step 2: Run** `cargo test -p db --test it recorded_decisions:: plans::`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p db --test it recorded_decisions:: plans:: planning_edit:: planning_integrity:: gate_fixes::` and `cargo test -p api --test it people_access:: plan_confirm:: plan_flow::`.
  Expected: PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(db): record plan confirmations and date-change decisions on the client's behalf; client history for every decision`.

### Task 6: Withdrawing finals, release history, and gates that assumed a client login (db)

**Files:**
- Modify: `crates/db/src/versions.rs` (`withdraw`, `release` on a withdrawn version, `facts` reads `ever_released`, history rows), `crates/db/src/finals.rs` (studio rows carry the withdrawal; `list_client_withdrawn`), `crates/db/src/worker_side.rs` (lines 66 and 366: "ever released" protects renditions from GC), `crates/db/src/project_people.rs` (`remove`, `set_role` no longer return `LastConfirmer`; `PersonChange::LastConfirmer` removed), `crates/db/src/users.rs` (`InviteeDeletion::LastConfirmer` removed)
- Create: `crates/db/tests/it/finals_withdraw.rs`; modify `crates/db/tests/it/main.rs` (one line)
- Modify, mechanically only, so the workspace builds: the match arms for the removed variants in `crates/api/src/routes/project_people.rs` (line 243) and `crates/api/src/routes/admin_users.rs` (line 113); the two direct checks that still refuse (`admin_users.rs` near line 419, `invitations.rs` near line 554) stop refusing. Task 8 does the rest of those files.
- Modify the API tests that pin the old refusals: `crates/api/tests/it/people_access.rs` (`the_last_confirmer_cannot_go_while_a_plan_waits` becomes `the_last_confirmer_can_go_and_the_studio_records`; Task 5 edits another function of this file) and `crates/api/tests/it/gate_fixes.rs` (the `last_confirmer` assertion near line 770 expects success).

**Interfaces:**
```rust
// versions.rs
pub async fn withdraw(conn, project, id, reason: &str, by, now) -> Result<Outcome<()>>
    // lock project then version; can_withdraw; validate_withdraw_reason; columns; history finals_withdrawn {client_number, label, reason};
    // audit version.withdrawn {before: {released_at}, after: {withdrawn: true, reason}}
pub async fn release(conn, project, id, by, now) -> Result<Outcome<()>>   // also re-release (keeps client_number, clears withdrawn_*); history finals_released; audit rerelease flag
// finals.rs
pub struct WithdrawnClientRow { pub client_number: i32, pub label: Option<String>, pub withdrawn_at: DateTime<Utc>, pub reason: String }
pub async fn list_client_withdrawn(conn, project) -> Result<Vec<WithdrawnClientRow>>   // from project_history (the version rows are hidden from clients)
// studio FinalVersionRow gains ever_released, withdrawn_at, withdraw_reason
// project_people.rs
pub async fn waiting_work_keeps_a_decider(…)    // kept as is; information only (no caller refuses on it any more)
pub async fn projects_left_without_decider(…)  // kept, information only (the API turns it into a warning)
```

- [ ] **Step 1: Write the failing tests** (`finals_withdraw.rs`):
  - `withdraw_hides_and_keeps_history` (after `withdraw`: the client query sees no version and no files of it; the studio sees `withdrawn_at` and the reason; history `finals_withdrawn`; audit entry with before/after).
  - `withdrawn_final_is_frozen_and_hidden` (`put_item`/`remove_item` → `version_frozen`; `delete` → `version_shared`).
  - `withdraw_rules` (`not_released` on an unreleased or already withdrawn final; `not_final` on a review version; reason rules; allowed on an archived project).
  - `rerelease_keeps_client_number_and_clears_withdrawal`.
  - `withdrawn_renditions_are_not_collected` (the GC protection still holds).
  - `client_sees_withdrawn_lines_from_history`.
  - `concurrent_withdraw_and_release_one_wins`.
  - `last_client_person_can_go_while_a_plan_waits` (formerly refused: now `Applied`, and `waiting_work_keeps_a_decider` reports false).
  - `invitee_with_last_confirm_right_can_be_deleted`.
- [ ] **Step 2: Run** `cargo test -p db --test it finals_withdraw::`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** Grep for every `LastConfirmer` and `released_at is not null` meaning "ever released" in `crates/db/src` and fix each; list them in the commit message.
- [ ] **Step 4: Run** `cargo test -p db --test it finals_withdraw:: versions:: worker_side:: gate_fixes:: gate3::` and `cargo test -p api --test it people_access:: gate_fixes:: invitations:: access_lifecycle::`.
  Expected: PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(db): withdrawable final releases with history; client-login gates become information`.

---

## Wave 4

### Task 7: API: record routes, history, early-share milestone name

**Files:**
- Create: `crates/api/src/routes/history.rs`, `crates/api/tests/it/{record_decisions.rs, history.rs}`
- Modify: `crates/api/src/routes/{plans.rs, date_changes.rs, versions.rs}`, `routes/mod.rs` and `openapi.rs` (register only), `tests/it/main.rs` (two lines)

**Interfaces:**

| Method and path | Capability | Notes |
|---|---|---|
| `POST /api/projects/{id}/plan/record-confirmation {version?, dates:[{milestone_id, due_date}], agreed:{via, agreed_on, note}}` | `client_decision.record` | `200 {version, locked}`; `409 plan_changed \| already_confirmed`; `422` send readiness codes and agreement codes |
| `POST /api/date-changes/{id}/record-decision {approve, agreed}` | `client_decision.record` on the request's project | `204`; `409 already_decided`; `422` as `decide` plus agreement codes |
| `POST /api/projects/{id}/date-changes/record {milestone_id, kind, to_date?, reason, agreed}` | `date_change.request` + `client_decision.record` | `201 {id}`; `422`/`409` with the db codes |
| `GET /api/projects/{id}/history` | `project.view` | `HistoryEntryClient[]` / `HistoryEntryStudio[]`, newest first, at most 200 |
| `GET /api/projects/{id}/plan` | unchanged | snapshots gain `on_behalf` (client: `{via, agreed_on, note}`; studio adds `recorded_by: PersonRef`, `recorded_at`) |
| `GET /api/projects/{id}/date-changes` | unchanged | rows gain `on_behalf` per audience |
| `POST /api/projects/{id}/plan/send` | unchanged | no more `no_client_lead`; `SendResult` gains `notices: ["no_client_confirmer"]` |
| `GET /api/projects/{id}/versions`, `…/versions/{vid}` (client) | unchanged | `VersionClient` gains `milestone_name`, `milestone_kind` (D9) |

```rust
pub struct AgreementBody { pub via: String, pub agreed_on: NaiveDate, pub note: String }
pub struct OnBehalfClient { pub via: Channel, pub agreed_on: NaiveDate, pub note: String }
pub struct OnBehalfStudio { pub via: Channel, pub agreed_on: NaiveDate, pub note: String, pub recorded_by: PersonRef, pub recorded_at: String }
pub struct HistoryEntryClient { pub id: Uuid, pub kind: HistoryKind, pub at: String, pub happened_on: NaiveDate,
    pub by: HistoryActorClient /* {side: "client", name} | {side: "studio"} */, pub on_behalf: Option<OnBehalfClient>, pub facts: HistoryFactsClient }
pub struct HistoryEntryStudio { /* the same, plus */ pub by: PersonRef /* studio names need people.view_artist_names */, pub on_behalf: Option<OnBehalfStudio> }
```
- Each record route: `require_in(Cap::ClientDecisionRecord)` first (`404` otherwise), body parsing after it, then `validate_agreement` with `today_ist(clock)` and `on_behalf::project_created_ist`, then the db function.
- `HistoryFactsClient` is an explicit struct per kind (never a raw `Value` pass-through), so a studio-only key can never reach a client by accident.

- [ ] **Step 1: Write the failing tests:**
  - `record_decisions.rs`:
    - `lead_records_a_confirmation_and_the_client_sees_it` (client `GET /plan` shows `status: confirmed` with `on_behalf {via, agreed_on, note}` and no `recorded_by`).
    - `record_needs_the_capability` (artist, client lead, a custom studio role without it, a Lead of another studio: identical 404 bytes; a custom role with it: 200).
    - `preview_cannot_record` (403 `preview_read_only`, no rows, no audit).
    - `agreement_is_validated` (each agreement code; the API's "today" is the injected clock in IST, checked at 18:29:59Z and 18:30:00Z).
    - `record_from_draft_with_changed_dates_is_409`.
    - `record_date_decision_and_one_step_change`.
    - `forged_request_ids_are_identical_404s` (another project's request, an unknown id).
    - `recorded_decisions_are_audited_with_the_record`.
    - `project_without_client_login_runs_end_to_end` (no client members: send → `notices: ["no_client_confirmer"]`; record confirmation; request a move and record the approval; record a removal in one step; turn and health recomputed).
    - `early_shared_version_names_only_its_milestone` (never-sent plan, shared V1: client `GET /versions` has `milestone_name`; `GET /milestones` is still empty; `GET /plan` has no snapshot).
  - `history.rs`:
    - `client_history_says_recorded_by_the_studio` (entries for a client's own confirmation, a recorded approval and a release, in order, with the right `by` shapes).
    - `client_history_keys_have_no_studio_identity` (JSON key and value scan: no `recorded_by`, `actor_id`, `on_behalf_id`, no studio user's id or name anywhere in the body).
    - `studio_history_names_the_recorder_with_the_capability` ("Studio" without `people.view_artist_names`).
    - `other_project_history_is_404`.
- [ ] **Step 2: Run** `cargo test -p api --test it record_decisions:: history::`.
  Expected: FAIL.
- [ ] **Step 3: Implement** (do **not** regenerate `openapi.json`; Task 9 does).
- [ ] **Step 4: Run** `cargo test -p api --test it record_decisions:: history:: plan_confirm:: plan_flow:: plan_update:: people_access:: versions::`.
  Expected: PASS; clippy clean in both feature settings.
- [ ] **Step 5: Commit** `feat(api): record client decisions on their behalf, per-audience project history, early-shared versions name their milestone`.

### Task 8: API: withdraw, delivery shapes, gates, pins for the watermark and downloads

**Files:**
- Modify: `crates/api/src/routes/{sharing.rs, finals.rs, project_people.rs, admin_users.rs, invitations.rs}`
- Create: `crates/api/tests/it/withdraw.rs`; modify `tests/it/main.rs` (one line), `crates/api/tests/it/media_access.rs` and `crates/api/tests/it/finals.rs` (new tests only)

**Interfaces:**

| Method and path | Capability | Notes |
|---|---|---|
| `POST /api/projects/{id}/versions/{vid}/withdraw {reason}` | `version.share` | `204`; `422 not_final \| not_released \| withdraw_reason_required \| withdraw_reason_too_long` |
| `POST /api/projects/{id}/versions/{vid}/release` | unchanged | also re-releases a withdrawn final |
| `GET /api/projects/{id}/delivery` | unchanged | client adds `withdrawn: [{client_number, label?, withdrawn_at, reason}]`; studio `FinalVersionStudio` adds `ever_released`, `withdrawn_at?`, `withdraw_reason?` |
| `DELETE /api/projects/{id}/people/{uid}`, role change, invitation withdraw, `DELETE /api/admin/users/{id}` (invitee), deactivate | unchanged | never `last_confirmer`; responses unchanged otherwise |
| `GET /api/projects/{id}/people` | unchanged | `has_confirmer` and `can_confirm` stay |

- [ ] **Step 1: Write the failing tests:**
  - `withdraw.rs`: `withdraw_flow_and_audit`; `client_download_after_withdraw_is_404` (identical bytes to an unknown file); `client_manifest_after_withdraw_is_404`; `rerelease_keeps_client_number`; `withdraw_needs_version_share` (artist 404; preview 403); `delivery_shapes_after_withdraw` (client key scan: no `withdrawn_by`, no original names).
  - `media_access.rs`: `studio_internal_review_has_the_client_watermark` (an artist on an internal version and a client on the shared version of the same file: both `watermark.enabled`, lines built the same way from the viewer's own name, contact and project label; version `off` switches it off for both).
  - `finals.rs`: `freelancer_downloads_originals_and_finals_before_release` (built-in Freelancer: review original 200; unreleased final 200; the delivery log lists it); `artist_uploads_masters_with_the_new_default` (built-in Artist begins a `final` upload: 201).
  - `people_access.rs`-style warning check in `withdraw.rs`: `people_list_reports_no_confirmer_as_information` (`has_confirmer: false` after the last one goes; nothing refused).
- [ ] **Step 2: Run** `cargo test -p api --test it withdraw:: media_access:: finals::`.
  Expected: FAIL for the withdraw tests (route missing). The watermark, freelancer-download and artist-upload tests pin behaviour that exists already (Plan 3 D10, the download rules, Task 2's default) and may pass at once: ledger each as a pin, and prove it bites by a mutation check (for example, drop `final.upload` from `ARTIST_CAPS` locally and see `artist_uploads_masters_with_the_new_default` fail).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same and `cargo test -p api --test it invitations:: escalation:: access_lifecycle::`.
  Expected: PASS; clippy clean in both feature settings.
- [ ] **Step 5: Commit** `feat(api): withdraw released finals; no gate assumes a client login; watermark and download defaults pinned`.

### Task 9: Contract, error sentences, shared web primitives, seed (runs alone after Tasks 7 and 8 merge)

**Files:**
- Modify: `web/src/lib/api/{openapi.json, schema.d.ts}` (regenerated), `web/src/lib/admin/errors.ts`, `web/src/lib/ui/mutate.svelte.ts` (`STALE_422` / stale list: drop `last_confirmer`, add `plan_changed` if missing), `web/src/routes/+layout.svelte` (mount `RecordDecisionHost` beside `ConfirmHost`), `web/src/lib/project/types.ts` (re-exports), `web/src/routes/(app)/projects/[id]/+page.server.ts` (load `GET …/history` in both branches and return it as `history`; nothing else), `crates/api/src/test_support.rs`
- Create: `web/src/lib/ui/{record.svelte.ts, RecordDecisionDialog.svelte, RecordDecisionHost.svelte}`, `web/src/lib/project/{History.svelte, history.ts, history.test.ts}`, `crates/api/tests/it/decisions_fixture.rs`

**Interfaces:**
- `record.svelte.ts`: `recordDecision(opts: { title: string; summary: string; items?: string[]; confirmLabel: string }): Promise<AgreementBody | null>` (the same promise pattern as `confirmAction`).
- `RecordDecisionDialog.svelte` (native `<dialog>`, focus trapped, returns focus to the trigger): radio group "How did they agree?" (Call, Meeting, Email, WhatsApp, Other), date "When?" (default today in the viewer's zone, `max` today), textarea "Note for the record" (counter from 250, 300 max), the line "The client sees this note in their history", the summary and items, Cancel and the confirm label. Validation messages are text linked with `aria-describedby`; nothing is sent until the fields pass the same rules as the server.
- `history.ts`: `historyLine(entry, audience: 'client' | 'studio'): { text: string; detail?: string }` and `viaPhrase(via)`. Client examples:
  - "Plan confirmed by Asha Rao · 2 Dec"
  - "Plan confirmed by the studio on your behalf · agreed on a call, 30 Nov" with detail "“Asha agreed the dates on the Monday call.”"
  - "New date for Storyboard agreed: 10 Dec → 14 Dec · by the studio on your behalf · agreed by email, 1 Dec"
  - "Final files released · Final 1 · 3 Dec"; "Final 1 taken back by the studio · 4 Dec" with detail "“Wrong colour grade, corrected files follow.”"
  - Studio examples: "Plan v2 confirmed for the client by Lena Ortiz · agreed on WhatsApp, 30 Nov" (names per the API).
- `History.svelte` (props `entries`, `audience`): a list with the date first, the line, the detail, and a text badge "On your behalf" (client) or "Recorded for the client" (studio) next to recorded entries (never colour alone).
- New error sentences: `agreement_note_required` ("Add a short note saying how and when the client agreed."), `agreement_note_too_long`, `agreement_bad_characters`, `agreed_in_future` ("The date they agreed can't be later than today."), `agreed_before_project`, `bad_channel`, `not_released`, `withdraw_reason_required`, `withdraw_reason_too_long`, and the studio flag sentence for `assumed_acescg` (from Task 3). `no_client_lead` and `last_confirmer` are removed.
- Feature-gated `POST /api/test/decisions-fixture {project_id, state: "draft_no_client" | "sent" | "request_pending" | "released_final"}` builds the state through db functions (never raw SQL) and returns ids and sign-in emails.

- [ ] **Step 1:** Write `history.test.ts` (`history_lines_per_audience`, `via_phrases_match_domain`) and `decisions_fixture.rs` (`fixture_states_are_reachable`).
  Expected: FAIL.
- [ ] **Step 2:** Implement. Run `cargo run -p api --bin openapi > web/src/lib/api/openapi.json && cd web && npm run gen:api && npm run check && npx vitest run`.
  Expected: svelte-check `0 errors`; vitest PASS; `crates/api/tests/it/openapi.rs` (contract in sync) PASS.
- [ ] **Step 3: Commit** `chore: client-decision contract, error sentences, the shared record dialog and history list, decisions fixture`.

---

## Wave 5

### Task 10: Web: the studio project records decisions

**Files:** modify `web/src/lib/project/{StudioProject.svelte, MilestoneCard.svelte, ProjectPeople.svelte}` (`StudioProject` gains a `history` prop; Task 11 wires it in `+page.svelte`); create `web/tests/e2e/record-decisions.spec.ts`

**Interfaces:**
- **Plan section** (`client_decision.record`):
  - Draft or Sent: **Record the client's confirmation** next to Send. It opens `recordDecision` with the summary "These dates become agreed:" and the client-facing dates as items; the request sends the dates shown (and the version when Sent). `409 plan_changed` reloads and says "The plan changed while you were recording. Check the dates and record again."
  - Confirmed by a record: "Confirmed for the client by {name} on {date} · agreed {via phrase}, {agreed_on}" plus the note.
  - The send result's `no_client_confirmer` notice: "Sent. Nobody at the client can confirm in the portal. Record their confirmation here when they agree."
- **Date changes section:**
  - Each pending request: **Record client's approval** and **Record client's decline**, each through `recordDecision` (the summary states the effect, worded as the client's dialog is today).
  - **Record an agreed change** (needs both capabilities): the existing "Ask the client" form gains a choice "Ask the client in the portal" / "They already agreed: record it", the second opening `recordDecision`.
  - The section's text changes from "Agreed dates only move when the client approves" to "Agreed dates only move with the client's approval, given here or recorded by the studio."
  - Decided rows show "approved by the client" or "approved for the client by {name} · agreed {phrase}, {date}".
- **History section** (`History` with `audience="studio"`, loaded from `GET …/history`).
- **People:** the "no confirmer" warning reads "Nobody at the client can confirm in the portal. You can still record their decisions here." Removing the last person with `can_confirm` while a plan or request waits asks first through `confirmAction` with that sentence (no refusal any more).
- `MilestoneCard`: the pending-request line gets the same two record buttons (the card shows them when `client_decision.record` is in `can`).

- [ ] **Step 1: Write the failing browser tests** (`record-decisions.spec.ts`, fixture endpoint):
  - `lead_records_confirmation_on_a_project_without_client_login` (`draft_no_client`: record; the plan reads "Confirmed for the client…"; agreed dates show locked).
  - `record_with_changed_plan_shows_the_reload_sentence` (a second tab edits a date between opening and confirming the dialog).
  - `lead_records_approval_of_a_pending_request`; `lead_records_an_agreed_change_in_one_step`.
  - `artist_sees_no_record_buttons`.
  - `record_dialog_keyboard_only_and_focus_returns`.
  - `record_dialog_validates_like_the_server` (empty note, future date).
  - `removing_the_last_confirmer_warns_but_works`.
  - `record_dialog_axe_clean`.
- [ ] **Step 2: Run** `npx playwright test record-decisions.spec.ts`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** Every save through `mutate()`; nothing shown that the API refuses (check the capability list the page already loads).
- [ ] **Step 4: Run** the spec, `planning.spec.ts`, `saves.spec.ts` and `npm run check`.
  Expected: PASS; 0 errors.
- [ ] **Step 5: Commit** `feat(web): record the client's plan confirmation and date decisions on their behalf, studio history`.

### Task 11: Web: the client sees what was recorded, and early-shared milestones

**Files:** modify `web/src/lib/project/ClientProject.svelte`, `web/src/routes/(app)/projects/[id]/+page.svelte` (pass `history` to `ClientProject` only), `web/src/routes/(app)/projects/[id]/versions/+page.svelte` (client branch only), `web/src/routes/(app)/projects/[id]/versions/[vid]/+page.svelte` (client title only); create `web/tests/e2e/client-history.spec.ts`. Task 9 already loads `history` in `+page.server.ts`.

> **File ownership note for Wave 5:** `web/src/routes/(app)/projects/[id]/+page.svelte` is edited by Task 11 only; it passes `data.history` to **both** `ClientProject` and `StudioProject` (one line each). Task 10 adds the `history` prop to `StudioProject.svelte` and must not edit `+page.svelte`.

**Interfaces:**
- **ClientProject:**
  - A **History** section (`History` with `audience="client"`) replaces the "Date changes" list.
  - The plan line, when confirmed by a record: "Confirmed by the studio on your behalf · agreed {phrase}, {date}" with the note.
  - People who cannot confirm read "A client lead confirms the plan here, or tells the studio, who records it for you." (and the same for date decisions).
  - "Your action" disappears once a decision is recorded (no change in logic: it reads the plan and the requests).
- **Versions page (client):** groups by `milestone_name` from the version; the "Other" group is removed; a never-sent plan still shows no progress line.
- **Review page (client):** the title uses `version.milestone_name` when the milestone list lacks it ("Storyboard · Version 1").

- [ ] **Step 1: Write the failing browser tests** (`client-history.spec.ts`, 375×812):
  - `client_sees_a_recorded_confirmation_in_history_on_a_phone` (the exact line and the note; no studio name on the page: page text scan for the seeded Lead's name).
  - `client_sees_own_and_recorded_decisions_in_order`.
  - `client_sees_the_milestone_of_an_early_shared_version` (never-sent plan; versions page heading is the milestone name; the project page still says "The studio is still planning this project").
  - `reviewer_reads_who_confirms` (the new sentence).
  - `client_history_axe_clean`; `client_history_no_horizontal_scroll_at_375px`.
- [ ] **Step 2: Run** `npx playwright test client-history.spec.ts`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the spec, `media-versions.spec.ts`, `planning.spec.ts` and `npm run check`.
  Expected: PASS; 0 errors.
- [ ] **Step 5: Commit** `feat(web): the client's history shows decisions recorded on their behalf; early-shared versions name their milestone`.

### Task 12: Web: withdrawing finals, release wording, EXR labels, watermark wording

**Files:** modify `web/src/lib/project/{DeliveryList.svelte, files.ts, VersionList.svelte, versions.ts, versions.test.ts, ProjectSettings.svelte}`, `web/src/routes/(app)/projects/[id]/delivery/{+page.server.ts, +page.svelte}`; create `web/tests/e2e/delivery-withdraw.spec.ts`

**Interfaces:**
- **Release dialog:** "A release cannot be taken back" becomes "You can take a release back later; anything the client already downloaded stays with them." The rest stays (slot names, logged downloads, the "not notified" line).
- **Withdraw** (studio, `version.share`, on a released final): a dialog with a required reason ("The client sees this reason"), then `POST …/withdraw`. The row then reads "Taken back on 4 Dec: {reason}" with **Release again**. A withdrawn version is frozen: no upload or remove controls.
- **Starting another final version** is allowed when the only unreleased final is a withdrawn one (the `open` test in `DeliveryList` ignores withdrawn versions).
- **Client delivery:** below the released finals, "Final 1 was taken back by the studio on 4 Dec: {reason}"; before any release, the existing "Your final files will appear here".
- **EXR view:** the select reads "ACES (default)" and "Standard (no tone curve)"; `currentExrView` returns `aces_sdr` for a missing value; the `assumed_acescg` flag shows its sentence.
- **Watermark settings** (`ProjectSettings`): the help text reads "Artists and clients see the same watermark, each with their own name."

- [ ] **Step 1: Write the failing tests:**
  - vitest `versions.test.ts`: `preselects_the_current_exr_view` now expects `aces_sdr` for a missing value; `withdrawn_final_is_not_open`.
  - `delivery-withdraw.spec.ts`: `lead_withdraws_a_release_and_the_client_loses_the_download` (client Download gone; the taken-back line with the reason shows); `lead_releases_again`; `withdraw_needs_a_reason`; `artist_sees_no_withdraw_button`; `freelancer_downloads_a_final_before_release` (built-in Freelancer); `delivery_withdraw_axe_clean`; `delivery_withdraw_usable_at_375px` (client side).
- [ ] **Step 2: Run** `npx vitest run versions` and `npx playwright test delivery-withdraw.spec.ts`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same, `media-brief-delivery.spec.ts` (its release-wording assertion updated) and `npm run check`.
  Expected: PASS; 0 errors.
- [ ] **Step 5: Commit** `feat(web): take back released finals, honest release wording, ACES as the EXR default, one watermark for everyone`.

---

## Wave 6

### Task 13: The local stack on the owner's B2 bucket **[uses the owner's keys; never print them]**

Nothing else in the plan waits for this task. If any step needs the owner (a key without bucket-settings rights), record it as a [USER] step with the exact JSON to paste, and continue with Task 14 on the local stack as it is.

- [ ] **Step 1: Look, do not touch.** `docker ps --format "{{.Names}}"` lists the `xperienz-*` containers; nothing of another project is stopped or changed. Record which storage the stack uses now (Garage) **by reading variable names only**.
- [ ] **Step 2: Bucket settings (read first).** `powershell -File scripts/b2-bucket.ps1 -Show`.
  Expected: the bucket type is `allPrivate`; the current lifecycle and CORS rules are printed; no secret appears. Ledger them.
- [ ] **Step 3: Apply lifecycle and CORS.** `powershell -File scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST>` (APP_HOST read from `deploy/.env`).
  Expected: after-rules show one lifecycle rule (`fileNamePrefix ""`, `daysFromHidingToDeleting 30`, `daysFromUploadingToHiding null`, `daysFromStartingToCancelingUnfinishedLargeFiles 8`) and the `xperienz-app` CORS rule for `https://<APP_HOST>`. If the key lacks the right, the script prints the JSON; **[USER]** pastes it in the B2 web UI; then `-Show` again.
- [ ] **Step 4: Conformance against B2.** `powershell -File scripts/with-storage-env.ps1 -B2 -- cargo test -p storage --test conformance` with `STORAGE_TEST_ORIGIN=https://<APP_HOST>`.
  Expected: every conformance test passes (Plan 3's 12, with T4's changed CORS test). Any B2 difference (for example the expiry status code or `response-content-disposition`) is ledgered as a ruling and fixed in `S3Store` test-first. `ensure_bucket_dev` is refused for the B2 host (the CORS test checks the existing rules instead).
- [ ] **Step 5: Existing media.** Count live files on the local stack's database: `select count(*) from app.files where deleted_at is null`.
  - 0: nothing to copy.
  - More than 0 (question 8; default: copy): `rclone copy` from Garage to B2 with the pinned `rclone/rclone` image, credentials passed as environment variables from a temporary env file in the scratch directory (deleted at the end), `--checksum`, prefix `s/`. Then `rclone size` on both sides (counts and bytes only) must match.
- [ ] **Step 6: Switch the stack.** `powershell -File scripts/use-b2-storage.ps1`, then `docker compose -f deploy/docker-compose.yml --env-file deploy/.env up -d api worker-video worker-general web` (**without** `docker-compose.local.yml`, which is for Garage).
  Expected: `/api/health/ready` returns 200; in the browser at `https://<APP_HOST>`, a small video uploads (parts go to the B2 host), becomes Ready and plays; an image and a GLB open; a released final downloads. Ledger upload throughput and first-frame time from the owner's network. If anything fails: `use-b2-storage.ps1 -Restore`, the same `up -d` with the local override, and a finding.
- [ ] **Step 7: Secret scan.** `powershell -File scripts/secret-scan.ps1 -Paths .superpowers/sdd/plan-03b-client-decisions, <the task's log files>, <git diff of the branch>`.
  Expected: every path `clean`. Then update `deploy/backup/README.md` (the media bucket section: 30-day hidden retention chosen on 30 Nov, how to un-hide a file, the cost note) and the comment at the top of `deploy/docker-compose.local.yml` ("Garage only; the stack now runs on B2 by default"). Commit `ops: local stack on the owner's B2 bucket with 30-day hidden-file retention and app CORS` (scripts and docs only, never `deploy/.env`).

### Task 14: Whole-plan verification

- [ ] **Step 1: Run everything** (on the tooling of Task 0):
  - `cargo test --workspace --no-fail-fast` in the background, output to a file, read the tail;
  - `cargo clippy --workspace --all-targets -- -D warnings`, with and without `--features test-endpoints`;
  - `docker compose -f deploy/docker-compose.dev.yml run --rm worker-test`;
  - `cd web && npm run check && npx vitest run && npx playwright test && npx playwright test -c playwright.prod.config.ts`.
  - Expected: all PASS. Record the counts.
- [ ] **Step 2: The migration on real data.** On a copy of the local stack's database (`pg_dump` into a throwaway container, never the live one), apply 0021 and check: history rows equal confirmations + decided requests + releases; built-in roles gained their keys; EXR files have `standard`; released finals have `ever_released`.
- [ ] **Step 3: After the gate (Task 16), not before:** migrate the local stack and run one recorded confirmation and one withdrawal in the browser against the production build. Ledger it (D21: from here, fixes need 0022).

### Task 15: Browser QA with parallel testers

- [ ] **Step 1:** Seed: a Lead, an Admin, an artist, a freelancer, a client lead and a client reviewer on project A; project B with **no client login**; project C with a never-sent plan and a shared review version; a released final on A; an EXR on A.
- [ ] **Step 2:** Start **five testers in parallel** (Sonnet 5.5; each gets the spec sections, the binding decisions above, D1–D22, the seeded accounts and one lane; read-only on code). Each writes findings with steps, severity and screenshots to `.superpowers/sdd/plan-03b-qa/<lane>.md`:
  1. **Studio desktop:** record confirmations (from Draft, from Sent, a plan update), record approvals and declines, the one-step change, wording of every line, history, People warnings, project B end to end.
  2. **Client on a phone** (375×812, `chrome` channel with mobile emulation, plus WebKit for layout): history lines, "on your behalf" wording, no studio names anywhere, "Your action" after a recording, project C's version naming, a withdrawn final, a reviewer's sentences.
  3. **Adversarial:** record as an artist, as a client, in a preview, with a forged request id, with a future date, a 301-character note, HTML and control characters in the note; client and Lead acting at once in two browsers; SQL as `xp_app` in client and studio contexts against the backstop; history immutability; a download link used after a withdrawal.
  4. **Delivery and media:** withdraw, release again, start a new final after a withdrawal, freelancer and artist downloads and uploads, the watermark on an internal version for an artist against the client's on the shared one, EXR ACES against Standard on the fixture and on a real render if the owner provides one.
  5. **Keyboard and screen reader** (NVDA or the accessibility tree): the record dialog (radio group, date, note, errors, focus return), the history list, the withdraw dialog, at 375 px and on desktop.
- [ ] **Step 3:** Merge into `.superpowers/sdd/plan-03b-qa/REPORT.md`.
- [ ] **Step 4:** Fix every Critical and Important finding test-first (a failing Rust or Playwright test, then the fix; schema fixes under D21), and re-test those lanes.
  Expected: no open Critical or Important finding.

### Task 16: Independent multi-expert review gate

- [ ] **Step 1:** Start **six read-only reviewers in parallel** (Sonnet 5.5), each with the spec, this plan, the Review Focus list and the branch diff. Each writes `.superpowers/sdd/review-plan-03b/<lens>.md` with a verdict and IDs (S/B/P/F/O/M-n):
  - **S security:** the capability, the backstop trigger, RLS on the two new tables, client-visible notes, preview-as, per-audience keys, the scripts' secret handling.
  - **B backend/Postgres:** locking and races, the record-before-decision order, the replaced version guard and "ever released" rules, the backfill, the migration on existing data.
  - **P product:** honesty of every sentence in both audiences, the no-login flow, spec fit, D3/D6/D7/D8/D11/D13/D17 as product calls.
  - **F web/accessibility:** the record dialog, the history list, withdraw, phones, focus, WCAG.
  - **O ops:** the B2 switch, lifecycle and CORS, conformance, rollback, secrets never printed, backup README.
  - **M media:** the ACES default and the chromaticities rule, the unchanged look of existing EXRs, the watermark parity.
- [ ] **Step 2:** Merge into `.superpowers/sdd/review-plan-03b/REPORT.md` (duplicates merged, IDs kept).
- [ ] **Step 3:** Fix every Critical and Important item test-first; defer Minors only with a line in the record; rerun Task 14 Step 1.
- [ ] **Step 4:** The gate passes only when a fresh reviewer re-checks the fixes and gives the verdict "ready to merge". Anything that needs a product decision is listed for the user and **not** decided silently.

### Task 17: Spec amendments, record, README

**Files:** modify `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`, `README.md`; create `docs/superpowers/plans/2026-11-30-plan-03b-record.md`

- [ ] **Step 1: Spec**, each change marked "Changed 30 Nov (Plan 3B)":
  - §2 goal and anti-goal: "without the client's recorded approval: given in the portal, or recorded by the studio with how and when they agreed, visible to the client".
  - §3 Lead and Admin: "record client decisions made outside the portal (`client_decision.record`)"; a project may have no client login.
  - §4 plan steps 2–3: confirmation and date decisions in the app **or recorded by the studio**.
  - §5 final delivery: releases can be taken back with a reason; EXR uses the ACES view by default.
  - §6: the client's history, including decisions recorded on their behalf.
  - §11: the on-behalf record is part of the one approval primitive.
- [ ] **Step 2: Record:** what exists; D1–D22 and the rulings; what went wrong and its fix; QA and review results; deferred items (notifications for recorded decisions → Plan 7; client home "recently recorded" → Plan 6; audit viewer and dispute export → Plan 8); **never verified here** (real phones; B2 latency from India beyond the one measurement; a real ACES render against the artist's monitor).
- [ ] **Step 3: README:** features (recording on the client's behalf, history, withdrawal, ACES default), the scripts (`use-b2-storage.ps1`, `b2-bucket.ps1`, `with-storage-env.ps1`, `secret-scan.ps1`), the honest residuals:
  - a client context can read opaque studio user ids in SQL: `recorded_by` of an on-behalf record and `actor_id` of a studio entry in the project history (also the decider and sender columns of plans and date changes); the API never sends them, and studio users are not readable by clients (gate S-4; already in the README's known limits);
  - a download link issued before a withdrawal works for up to 5 minutes;
  - the client sees recorded decisions only in their history until Plan 7 sends a message.
- [ ] **Step 4: [USER, skippable] Product decisions** taken while planning: D3 (the note is client-visible), D6 (recording from Draft), D7 (one-step change), D8 (no `last_confirmer`), D11 (re-release allowed; reason shown), D13 (artists and freelancers upload masters), D14 (chromaticities rule), D17 (no undo). One line each with the cost if wrong. Nothing waits for the answers.
- [ ] **Step 5:** Commit `docs: Plan 3B record, spec amendments and README`. Do not merge: the user decides.

---

## Plan 4 contract (what Plan 3B guarantees for review approvals and rounds)

- **The primitive:** `domain::on_behalf::{Agreement, AgreementInput, validate_agreement, Decider, may_record, via_phrase}` and `db::on_behalf::{insert, get, audit_value}`. Plan 4 adds `SubjectKind::{Round, Approval, ExtraRoundRequest}` and widens the `subject_kind` check constraint in its migration (0022).
- **The backstop pattern:** Plan 4 adds `on_behalf_id` to `rounds`, `approvals` and `approval_requests` and extends `app.guard_client_decision()` to them: a studio-inserted round or approval needs a matching record; a client-inserted one never has one.
- **History:** Plan 4 widens `project_history.kind` with `feedback_sent`, `items_approved`, `version_approved`, `extra_round_requested`, `extra_round_decided`, `review_reopened`, and writes them through `db::history::append` in the same transaction. `HistoryFactsClient` gains the matching variants.
- **The capability:** `client_decision.record` covers logging client feedback, recording a send, an approval, verdicts and an extra-round request. No new capability.
- **The UI:** `recordDecision()` and `History.svelte` are reused as they are; the review page passes its own summary and items.
- **Final releases:** `versions::withdraw` exists; Plan 4's release gate applies to re-releases too, and a withdrawal sets the Delivery milestone back to `in_progress` once Plan 4 makes release set it `done`.

## Self-review (done while writing)

- **Requirement coverage:** record any client decision (T5, T7, T10; Plan 4 for review); Lead and Admin by default, custom roles assignable (T1, T2); required note in history and audit (T1, T2, T5, T7); client history wording (T9, T11); scope: plan confirmation first and updates (T5 `record_plan_update_keeps_earlier_agreed_dates`), date changes and removals both ways (T5), final delivery (D18, T6, T8, T12), review approvals and rounds (Plan 4 contract); no client login (D8, T5, T6, T7 `project_without_client_login_runs_end_to_end`); early sharing (D9, T7, T11). Product calls: (a) D11, T6, T8, T12; (b) D12, T8, T12; (c) D13, T2, T8, T12; (d) D14, T2, T3, T12; (e) D15, T4, T13.
- **Type consistency:** `Channel`, `Agreement`, `Decider`, `SubjectKind`, `HistoryKind`, `OnBehalfId`, `HistoryEntryId` and the error codes are defined once (T1, T2) and used verbatim in T5–T12. Error codes: `bad_channel`, `agreement_note_required`, `agreement_note_too_long`, `agreement_bad_characters`, `agreed_in_future`, `agreed_before_project`, `not_released`, `withdraw_reason_required`, `withdraw_reason_too_long`, plus the database errors `client_decision_unrecorded` and `append_only` (never shown to people: they are 500s if ever reached, and tests prove the application never reaches them).
- **Biggest risks to watch:** the replaced version guard (T2's constraint table and the "ever released" list); the record-from-Draft path doing send and confirm in one transaction (T5's exactness tests); the B2 account's key rights for bucket settings (T13 falls back to a [USER] step); secrets in logs (T4's script self-test, T13's scan).

---

## Owner answers (30 Nov) — binding, supersede any open question above
1. The client sees the studio's note **verbatim**; the record dialog warns the studio.
2. Records are **permanent**; a mistake is corrected by a new recorded decision.
3. (Plan 4) Studio-logged feedback **counts as a round**; the Lead can mark it "not counted".
4. B2: **start clean** — do not copy Garage test media.
5. Withdrawn finals: the client **sees the reason**.
6. Removing/deactivating the last client confirmer while something waits: **allowed with a warning**.
7. No separate "accept delivery" step: **approval (client's or recorded) is the acceptance**.
8. EXR colour space: **read from the file; if missing assume ACEScg** and flag it to the studio.
9. Artist and Freelancer get `final.upload` by default (D13 confirmed by the owner's earlier answer).
10. B2 CORS: only `https://<APP_HOST>`; dev and tests stay on Garage.

## Extra task (from the build-perf session, 30 Nov): flaky browser tests
- `saves.spec.ts`: "the test seed must succeed" fails intermittently (1 and 3 workers). Suspected: the seed's
  TRUNCATE colliding with a background task (delivery retries, maintenance) from the previous test. Find the cause
  (run the test API at RUST_LOG=info for the run), fix it in the seed (e.g. lock/serialise, cancel tracked tasks) —
  not by retrying.
- `media-brief-delivery` "delivery_upload_asks_for_item_names…" and `media-upload` "an_item_is_never_named_after_its_file"
  fail together in ~2/5 runs. Find and fix the cause.

## Execution notes (build-perf lessons)
- At most ~3 heavy agents at once; reuse a few long-lived worktrees across tasks instead of one per task.
- Each worktree: `scripts/test-db.ps1 -Port <unique>` once, export the 3 URLs, re-run after adding a migration.
- `bacon` may run in each worktree (bacon.toml in the repo). Wait on task notifications, never sleep/grep loops.
- New/changed specs import `{ API, WEB } from './stack'` and `test.use({ baseURL: WEB })`.
