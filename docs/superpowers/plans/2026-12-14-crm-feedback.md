# CRM feedback of 14 December: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the four live faults Satyendra found (WhatsApp instead, cancelled phone calls, brochure, Book meeting) and add the next action, edit and delete of your own entries, and one call card.

**Architecture:** The next action rides on the existing follow-up (two new columns beside `follow_up_on`); every status write goes through one SQL helper that can keep, set or clear it. Outcome entries carry a snapshot of the lead from just before them, which edit and delete put back. The web changes live in the lead page, the outcome form, Today and the People table.

**Tech Stack:** Rust (Axum, sqlx, Postgres 18 with forced RLS), SvelteKit with Svelte 5, Vitest, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-14-crm-feedback-design.md`

## Global Constraints

- Branch `claude/crm-feedback` off `main` at `f4b40e8`. No push, merge or deploy without the owner's word.
- New migrations start at `0093`. Every new column and setting follows the sales tables' existing RLS policies.
- No live Google, Exotel, Meta, Apollo or Gemini calls in tests: use `FakeCalendar` and the other existing fakes.
- Every greyed control says why in visible text beside it, never in a title only.
- Screen words follow the spec verbatim where it gives them (quoted below in the tasks).
- Today's sections, order and counts do not change apart from the row's action and words.
- Rust tests: `cargo test -p api --test it <filter>` and `cargo test -p db <filter>` / `-p domain`, with `DATABASE_URL` pointing at the local Postgres 18 test cluster. Web: from `web/`, `npx vitest run <file>`; browser tests `npx playwright test <file>`.
- Fast checks while building (the owner's rule): run the task's own tests, never the hour-long full suite unasked. The full pass is Task 14.
- Never print anything from `deploy/.env`. Run `scripts/ci-secret-scan.ps1` before any push.

## Review Focus

1. Undo of an outcome after someone else changed the lead (a sales lead moved it, a meeting was booked): refused, and the page offers Edit of the note only. Test in Task 11.
2. Outcomes saved before this release (no snapshot): the note can be edited, Delete and status change are not offered. Test in Task 11.
3. A reload between "Call from my phone" and Save keeps the per-press key, so a retry after the reload is not a second call. Test in Task 4.
4. A lead with a next action due today gets a status that needs no follow-up, with the default: it stays on Today with the same action. Test in Task 5.
5. "Other" waiting-for text over 200 characters: `422 waiting_for_too_long`, and the form keeps what was typed. Tests in Tasks 5 and 7.

---

### Task 1: Book meeting says why Google refused (spec part 6)

**Files:**
- Modify: `crates/providers/src/gcal.rs` (`HttpCalendar::call`, `CalError`, `FakeCalendar`)
- Modify: `crates/api/src/routes/sales/google.rs` (the `POST /api/sales/meetings` handler)
- Modify: `web/src/lib/sales/google/BookMeeting.svelte`, `web/src/lib/admin/errors.ts`
- Test: `crates/providers/src/gcal.rs` (unit), `crates/api/tests/it/sales/meetings.rs`, `web/src/lib/sales/google/BookMeeting.test.ts`

**Interfaces:**
- Produces: `CalError::Rejected { status: u16, reason: String }` (was `Rejected(String)`); `pub fn google_reason(body: &[u8]) -> String`; `FakeCalendar::refuse_next(&self, status: u16, reason: &str)`; `FakeCalendar::fail_save_after_create` is not needed (see step 5); API error code `calendar_refused` (`409`, via `refused`).
- Produces (web): `errorText` uses `overrides[code]` for a 5xx answer whose JSON `error` code has an override.

- [ ] **Step 1: Write the failing tests**
  - `gcal.rs` unit `google_reason_keeps_reason_and_message_and_drops_addresses`: body `{"error":{"code":403,"message":"Calendar API has not been used in project 123 by ravi@xperie.nz","errors":[{"reason":"accessNotConfigured"}]}}` → `"accessNotConfigured: Calendar API has not been used in project 123 by [address]"`; a 1,000-character message → result at most 300 characters; not JSON → `""`.
  - `meetings.rs` `a_calendar_403_is_calendar_refused_and_nothing_changes`: `fake.refuse_next(403, "accessNotConfigured")`, book → `409`, body `error == "calendar_refused"`; the person's status and meetings unchanged; no fake event.
  - `meetings.rs` `a_calendar_outage_is_503_google_unavailable`: `refuse_next(500, "backendError")` → `503`, `error == "google_unavailable"`.
  - `BookMeeting.test.ts`: answer `409 {error:"calendar_refused"}` shows "Google Calendar refused to create the meeting. Ask an Admin to check that Google Calendar is switched on for the portal."; answer `503 {error:"google_unavailable"}` shows "Google Calendar did not answer. The meeting was not booked. Try again in a moment."
- [ ] **Step 2: Run them, expect FAIL** — `cargo test -p providers google_reason`, `cargo test -p api --test it sales::meetings::a_calendar`, `npx vitest run src/lib/sales/google/BookMeeting.test.ts`.
- [ ] **Step 3: Implement.** `call` keeps the body on non-2xx and puts `google_reason(&body)` into `Rejected`/`Unavailable` (`Unavailable(format!("status {status}: {reason}"))`). Addresses become `[address]` (anything matching `\S+@\S+`); cut at 300 characters. In the meetings handler, `Err(CalError::Rejected { status: 403, .. })` logs `warn!(reason = %e, "meeting booking failed")` and returns `refused("calendar_refused")`; other errors as now. In `errorText`, for `>= 500` read the JSON `error` and return `overrides[error]` when present, before `GENERIC_5XX`. BookMeeting adds both sentences to its `messages`.
- [ ] **Step 4: Write the failing test** (unit, in `google.rs`'s test module) `a_failed_save_cancels_the_event_google_made`: create an event on a `FakeCalendar`, then `cancel_if_failed(Err(ApiError::NotFound), &fake, "tok", &id).await` → `fake.events()` no longer holds it and the `Err` comes back; with `Ok(x)` the event stays and `Ok(x)` comes back.
- [ ] **Step 5: Implement** `async fn cancel_if_failed<T>(r: Result<T, ApiError>, cal: &dyn Calendar, token: &str, event_id: &str) -> Result<T, ApiError>` (on `Err`, `cal.cancel` and `warn!` its failure) and wrap the handler's `with_user` save in it.
- [ ] **Step 6: Run all Task 1 tests, expect PASS.**
- [ ] **Step 7: Commit** `fix(sales): Book meeting says when Google Calendar refuses, and logs Google's reason`.

### Task 2: Send brochure says up front when there is nothing to send (part 5)

**Files:**
- Modify: `crates/api/src/routes/sales/people.rs` (the person detail response), `crates/db/src/sales/google/templates.rs`
- Modify: `web/src/lib/sales/google/SendBrochure.svelte`, `web/src/routes/(app)/sales/people/[id]/+page.svelte`, `web/src/lib/sales/people/types.ts`
- Test: `crates/api/tests/it/sales/email.rs`, `web/src/lib/sales/google/brochure.test.ts` (create)

**Interfaces:**
- Produces: `templates::brochure_ready(conn) -> Result<bool, sqlx::Error>` (any active brochure template with an attachment or a link); `PersonDetail.brochure_ready: bool`; web `brochureBlock(ready: boolean, canEdit: boolean): { why: string; href: string | null } | null` in `web/src/lib/sales/google/brochure.ts`.

- [ ] **Step 1: Failing tests.** `email.rs` `brochure_ready_is_false_without_a_file_or_link_and_true_with_a_link`: seed one active brochure template with neither → `GET /api/sales/people/{id}` has `brochure_ready == false`; set its link → `true`. `brochure.test.ts`: `brochureBlock(false, false)` → `{ why: 'The brochure has no file yet', href: null }`; `brochureBlock(false, true).href` is the Sales settings email section's address; `brochureBlock(true, false)` → `null`.
- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement.** `canEdit` is the `sales.settings` cap. The href is the address of the section that holds `EmailSettings` (take it from `web/src/lib/sales/settings/sections.ts`). SendBrochure takes a `ready` prop; when blocked it renders the greyed button (`aria-disabled`) and the reason beside it, as a link when `href` is set. In its start, offer only brochures with `has_attachment || link`. The lead page passes `ready={person.brochure_ready}` to both SendBrochure uses (header menu: the menu entry is `disabled` with the reason) and OutcomeForm passes it on.
- [ ] **Step 4: Run, expect PASS.** Commit `fix(sales): Send brochure is greyed with the reason when no brochure has a file`.

### Task 3: "WhatsApp instead" lands on the WhatsApp tab (part 3)

**Files:** Modify `web/src/lib/sales/people/OutcomeForm.svelte`, `web/src/routes/(app)/sales/people/[id]/+page.svelte`. Test: `web/tests/e2e/crm-feedback.spec.ts` (create).

**Interfaces:**
- Produces: OutcomeForm prop `onwhatsapp?: () => void`; page function `openWhatsApp(): Promise<void>` (the header button's code: shallow `goto(whatsappHref(id) + queue)`, `openTab('whatsapp')`, then focus the WhatsApp composer box).

- [ ] **Step 1: Failing test** `whatsapp instead saves the no-answer and shows the WhatsApp tab in view`: sign in with the test endpoint, open a lead, start a phone wrap-up (`window.__wrapUp` is not available, so press "Call from my phone" with `tel:` navigation stubbed by `page.route('tel:*', r => r.abort())`), press "No answer", "WhatsApp instead" → the WhatsApp tab is selected, its panel is in the viewport, focus is in the message box, and no full page load happened (`page.on('load')` count unchanged).
- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement.** `whatsappInstead` becomes `save(() => (onwhatsapp ? onwhatsapp() : wa?.run()))`; the page passes `onwhatsapp={openWhatsApp}` to both OutcomeForm uses and the header button calls the same function.
- [ ] **Step 4: Run, expect PASS.** Commit `fix(sales): WhatsApp instead opens the WhatsApp tab in place`.

### Task 4: A cancelled "Call from my phone" logs nothing; a real second call is saved (part 4)

**Files:**
- Create: `crates/db/migrations/0093_call_keys.sql`
- Modify: `crates/domain/src/sales/wrapup.rs`, `crates/db/src/sales/crm/wrapup.rs`, `crates/db/src/sales/calls.rs`, `crates/api/src/routes/sales/people.rs` (wrap-up handler, response)
- Modify: `web/src/lib/sales/wrapup.svelte.ts`, `web/src/lib/sales/wrapup-keep.ts`, `web/src/lib/sales/calls/menu.ts`, `web/src/lib/sales/people/wrapup-form.ts`, `web/src/lib/sales/people/OutcomeForm.svelte`
- Test: `crates/api/tests/it/sales/wrap_up.rs`, `web/src/lib/sales/wrapup-keep.test.ts`, `web/src/lib/sales/people/wrapup-form.test.ts`, `web/src/lib/sales/calls/menu.test.ts`

**Interfaces:**
- Produces: column `app.sales_calls.client_key uuid null`, unique index `(rep_id, client_key) where client_key is not null`; `WrapUp.client_key: Option<Uuid>` (serde default); `NewCall.client_key: Option<Uuid>`; `WrapUpDone.replayed: bool` (in the JSON answer too).
- Produces (web): `PendingWrapUp.key?: string`; `bodyFor` sends `client_key` when `pending.key` is set; OutcomeForm button `data-testid="didnt-call"`.

- [ ] **Step 1: Failing tests.**
  - `wrap_up.rs` `the_same_phone_key_twice_replays_the_first_save`: two phone wrap-ups, same `client_key`, `connected: false` → both `200`; second has `replayed: true`; one call row, one timeline entry, tries counted once.
  - `wrap_up.rs` `two_phone_calls_a_few_seconds_apart_with_new_keys_are_both_saved`: same result, same remark, different keys, 5 s apart → two call rows, two entries, tries +2. (Replaces `a_double_click_on_a_phone_wrap_up_changes_the_person_once`, which now sends one key twice.)
  - `menu.test.ts` `call from my phone opens a wrap-up with a fresh key each press`: two `run()`s (closing between) give two different `key` values, each a UUID.
  - `wrapup-keep.test.ts` `a kept phone wrap-up brings its key back after a reload`.
  - `wrapup-form.test.ts` `bodyFor sends client_key from the pending key` and `bodyFor sends the remark for a no-answer too` (used by Task 13).
- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement.** Migration adds the column and index. In `wrap_up`, for `source = Phone` with a key: `select id, wrapped_up_at from app.sales_calls where rep_id = $actor and client_key = $key for update`; when found and wrapped up, return `WrapUpDone` built from the person's current row (tries, next_try_at, parked, follow-up) with `next_person` from `day::next_in_today` and `replayed: true`, writing nothing. Delete `SAME_CLICK`, the fingerprint query and the `fp` field. `calls::start` stores `client_key`. Web: `fromMyPhone.run` sets `key: crypto.randomUUID()`; `bodyFor` sends it and sends the trimmed remark for both forms.
- [ ] **Step 4: Failing test** (e2e, `crm-feedback.spec.ts`) `didn't call closes the form and logs nothing`: "Call from my phone" (tel stubbed) → the form shows "Didn't call" → press it → the form is gone, Calls tried unchanged, no new History entry, and Call is enabled again.
- [ ] **Step 5: Implement** "Didn't call" in OutcomeForm's foot, only when `pending?.source === 'phone'`, in every form (Answered, No answer, either): `wrapUp.close(); onclose?.()`. No request.
- [ ] **Step 6: Hand-logged outcomes.** Failing unit test `outcome.test.ts` `a hand-logged outcome keeps one key from the card opening to its save` (a pure `cardKey()` helper in `outcome.ts`, made once per form opening, reused on a retry). Implement: OutcomeForm makes the key when it opens by hand and sends it as the `Idempotency-Key` header of its `POST /status` and `POST /notes` (two keys derived as `${key}:status` / `${key}:note` are not valid UUIDs, so make two UUIDs at opening). If `/api/sales/people/{id}/status` and `/notes` are not under the idempotency middleware's covered routes in `crates/api/src/idempotency.rs`, add them, with an `idempotency.rs`-style test that a replayed status change writes one entry.
- [ ] **Step 7: Run all Task 4 tests, expect PASS.** `npm run gen:api`. Commit `fix(sales): Didn't call after Call from my phone, and a key per press instead of the 60-second rule`.

### Task 5: Next action in the data and every status write (part 1, server)

**Files:**
- Create: `crates/db/migrations/0094_next_action.sql`
- Modify: `crates/domain/src/sales/status.rs`, `crates/domain/src/sales/settings.rs`, `crates/domain/src/sales/timeline.rs`, `crates/db/src/sales/people.rs`, `crates/db/src/sales/crm/status.rs`, `crates/db/src/sales/timeline.rs`, `crates/api/src/routes/sales/people.rs` (statuses response), `crates/api/src/routes/sales/lead.rs` (settings)
- Test: `crates/domain/src/sales/status.rs` (unit), `crates/api/tests/it/sales/statuses.rs`, `crates/api/tests/it/sales/wrap_up.rs`, `crates/api/tests/it/sales/table_bulk.rs`

**Interfaces:**
- Produces:
  - Columns `app.sales_people.follow_up_action text null check (follow_up_action in ('call','email','whatsapp'))`, `waiting_for text null check (length(waiting_for) <= 200)`; timeline kind `next_action` added to `sales_timeline_kind_check`.
  - `domain::sales::status::FollowUpAction { Call, Email, WhatsApp }`, serde `"call" | "email" | "whatsapp"`, `as_str()`.
  - `SetStatus` gains `follow_up_action: Option<FollowUpAction>`, `waiting_for: Option<String>`, `keep_next_action: Option<bool>` (all `#[serde(default)]`).
  - `StatusWrite` gains `follow_up_action: Option<FollowUpAction>`, `waiting_for: Option<String>`, `keep_follow_up: bool`.
  - `StatusError::WaitingForTooLong` (code `waiting_for_too_long`).
  - `db::sales::people::write_status_fields(conn, person, w: &StatusWrite, reset_retry: bool, now) -> Result<(), sqlx::Error>`: the one `update app.sales_people` both `set_status_by` and `crm::status::write_status` call.
  - `WaitingForKey` (`"lead.waiting_for"`, `WaitingFor(Vec<String>)`, default the five lines below); `LeadSettings.waiting_for: Vec<String>`; `StatusesResponse.waiting_for: Vec<String>`.
  - `EntryKind::NextAction` (`"next_action"`), which, like `Change`, does not move `last_activity_at`.

- [ ] **Step 1: Failing unit tests** in `status.rs`:
  - `a_follow_up_status_sets_the_action_call_by_default`: def needs follow-up, req with `follow_up_on` and no action → `follow_up_action == Some(Call)`, `keep_follow_up == false`.
  - `a_status_without_follow_up_keeps_the_next_action_by_default`: def `needs_follow_up = false`, lane working, `keep_next_action: None` → `keep_follow_up == true`.
  - `remove_it_clears_the_next_action`: same with `keep_next_action: Some(false)` → `keep_follow_up == false`, `follow_up_on == None`, `follow_up_action == None`, `waiting_for == None`.
  - `a_closed_status_removes_the_next_action_by_default_and_can_keep_it`: closed, `None` → `keep_follow_up == false`; `Some(true)` → `true`.
  - `waiting_for_over_200_characters_is_refused`: 201 characters → `Err(WaitingForTooLong)`; 200 → ok; `"  "` → `None`.
- [ ] **Step 2: Failing integration tests.**
  - `statuses.rs` `a_status_without_follow_up_keeps_a_due_next_action_on_today` (Review Focus 4): person with `follow_up_on = today`, action email, waiting "A reply to my email"; `POST /status {code:"DC"}` → the person's follow-up fields unchanged and Today's `due` section still lists them.
  - `statuses.rs` `the_status_menu_can_remove_the_next_action`: `{code:"DC", keep_next_action:false}` → all four fields null.
  - `statuses.rs` `waiting_for_too_long_is_422`: 201 characters → `422 waiting_for_too_long`, nothing changed.
  - `wrap_up.rs` `a_connected_wrap_up_saves_the_action_and_what_we_wait_for`.
  - `table_bulk.rs` `a_bulk_close_clears_next_actions_and_a_bulk_dc_keeps_them`.
  - `statuses.rs` `the_waiting_for_list_has_its_defaults_and_can_be_edited`: `GET /api/sales/statuses` → `waiting_for` = `["A reply to my email","Meeting date confirmation","Brief or references","Costing approval or PO","Files or documents"]`; `PUT /api/sales/settings/lead` with a new list → returned by both.
- [ ] **Step 3: Run, expect FAIL.**
- [ ] **Step 4: Implement.** `apply_status` rule:

  | Status | `keep_next_action` None | Some(true) | Some(false) |
  |---|---|---|---|
  | needs follow-up | set from req (action default Call) | same | same |
  | no follow-up, not closed | keep | keep | clear |
  | closed | clear | keep | clear |

  `write_status_fields` writes `follow_up_on/time/action/waiting_for = case when $keep then <column> else $value end`. Both existing update statements are replaced by it. The settings follow `LostReasonsKey` (validation like `clean_reasons`: trimmed, no blanks, no duplicates, at most 20 lines of at most 60 characters).
- [ ] **Step 5: Run Task 5 tests, expect PASS.** Run `cargo test -p api --test it sales::statuses sales::wrap_up sales::table_bulk sales::today` to catch knock-on changes. Commit `feat(sales): next action (what and waiting for) on the follow-up; a status change keeps it by default`.

### Task 6: Set next action, the add-lead form, and the fields everywhere they are read (part 1, server)

**Files:**
- Modify: `crates/db/src/sales/crm/write.rs` (`PersonPatch`, `patch_person`, `NewPerson`, `create_person`), `crates/db/src/sales/day/today.rs`, `crates/db/src/sales/people.rs` (person row), `crates/db/src/sales/table/query.rs`, `crates/api/src/routes/sales/people.rs`, `crates/api/src/routes/sales/day.rs`
- Test: `crates/api/tests/it/sales/people.rs`, `crates/api/tests/it/sales/today.rs`, `crates/api/tests/it/sales/tables.rs`

**Interfaces:**
- Consumes: Task 5's columns, `FollowUpAction`, `EntryKind::NextAction`.
- Produces:
  - `PersonPatch` gains `follow_up_action: Option<Option<FollowUpAction>>`, `waiting_for: Option<Option<String>>`. A patch that touches either writes one `next_action` entry, summary `next_action_summary(on, time, action, waiting_for)` → `"Next action: Email on Thu 18 Dec · waiting for a reply"` (Call: `"Next action: Call on Thu 18 Dec 15:30"`; no waiting-for: no tail); a date-only patch from a table cell stays a `change` entry as now.
  - `patch_person` refuses a next action on a closed or parked lead: `422 lead_closed` / `422 lead_parked`.
  - `NewPerson.next_action: Option<NextActionInput>` with `NextActionInput { on: NaiveDate, time: Option<NaiveTime>, action: FollowUpAction, waiting_for: Option<String> }`.
  - JSON: `PersonDetail`, `TodayItem`, `DoneTodayItem` and the People table row gain `follow_up_action` and `waiting_for`. The table gets column key `next_action` and filter key `waiting_for` (exact match on the list value; `"Other"` matches any value not in the list).

- [ ] **Step 1: Failing tests.** `people.rs` `set_next_action_changes_only_the_follow_up_and_writes_one_entry` (status unchanged, summary exact as above, `last_activity_at` unchanged); `people.rs` `a_closed_lead_cannot_get_a_next_action`; `people.rs` `a_new_lead_can_start_with_a_next_action`; `today.rs` `a_due_email_action_is_listed_with_its_action`; `tables.rs` `the_waiting_for_filter_and_the_next_action_column`.
- [ ] **Step 2: Run, expect FAIL.** **Step 3: Implement.** **Step 4: Run, expect PASS.**
- [ ] **Step 5:** `cd web && npm run gen:api` (regenerates `openapi.json` and `schema.d.ts`). Commit `feat(sales): set a next action on its own, on a new lead, and read it in Today and the table`.

### Task 7: Next action on the lead page (part 1, web)

**Files:**
- Create: `web/src/lib/sales/people/next-action.ts`, `web/src/lib/sales/people/next-action.test.ts`, `web/src/lib/sales/people/NextActionFields.svelte`, `web/src/lib/sales/people/SetNextAction.svelte`, `web/src/lib/sales/people/KeepNextAction.svelte`
- Modify: `web/src/lib/sales/people/lead.ts` (`nextStep`/`summaryNext`), `web/src/lib/sales/people/status-picker.ts` (`StatusInput`, `buildStatusBody`), `web/src/lib/sales/people/OutcomeForm.svelte`, `web/src/lib/sales/people/table/StatusForm.svelte`, `web/src/lib/sales/people/table/BulkStatusPicker.svelte`, `web/src/lib/sales/people/PersonForm.svelte`, `web/src/lib/sales/lead/LeadSettings.svelte`, `web/src/lib/sales/people/statuses.ts`, `web/src/routes/(app)/sales/people/[id]/+page.svelte`

**Interfaces:**
- Consumes: Task 5/6 JSON fields and endpoints.
- Produces:
  - `nextActionText(p: { follow_up_on; follow_up_time; follow_up_action; waiting_for }, zone: string): string` → `"Email on Thu 18 Dec · waiting for a reply"`; `"Call on Thu 18 Dec 15:30"`; `""` with no date. The waiting-for value is shown lower-cased after "waiting for " unless it is "Other" text, which shows as typed.
  - `dueAction(p, today: string): 'call' | 'email' | 'whatsapp' | null` (null when no date or the date is after today; a null action is `'call'`).
  - `StatusInput` gains `action: 'call' | 'email' | 'whatsapp'`, `waitingFor: string`, `keepNext: boolean | null`; `buildStatusBody` sends `follow_up_action`, `waiting_for`, `keep_next_action`.
  - `<NextActionFields bind:action bind:waitingFor options={string[]} />` (Do as three toggle buttons, Waiting for as a Select with the list plus "Other…", which reveals a text input, maxlength 200).
  - `<KeepNextAction person closed={boolean} bind:keep />`: draws nothing when the lead has no next action; else "Next action stays: {nextActionText}." with a "Remove it" toggle (closed: "Next action will be removed: {text}." with "Keep it").
  - `<SetNextAction person bind:open />`: a Dialog with the day, time, NextActionFields; saves by `PATCH /api/sales/people/{id}` with the person's `updated_at`; toast "Next action set".

- [ ] **Step 1: Failing unit tests** in `next-action.test.ts` for both functions with the exact strings above, including `nextActionText` for an "Other" value `"Signed NDA"` → `"… · waiting for Signed NDA"`, and `dueAction` for yesterday/today/tomorrow. Add `status-picker` test `a status without follow-up sends keep_next_action only when the rep chose`.
- [ ] **Step 2: Run, expect FAIL.** **Step 3: Implement** the helpers and components. In OutcomeForm, the follow-up row gains NextActionFields (prefilled from the lead's current next action when the status needs a follow-up); KeepNextAction shows under the statuses when the chosen status needs none. StatusForm (table cell) shows KeepNextAction the same way. BulkStatusPicker's confirm line adds "Next actions stay." or, for a closed status, "Next actions are removed.". The lead page: Next step reads `nextActionText` when set; "Set next action" sits beside Next step (a quiet link button) and in the "…" menu, hidden for closed or parked leads. PersonForm gets an optional "Next action" block. LeadSettings edits the Waiting for list beside lost reasons.
- [ ] **Step 4: Failing e2e** (`crm-feedback.spec.ts`) `set next action on a lead and see it in Next step`, and `a refused next action keeps what was typed` (Review Focus 5: route the PATCH to answer `422 waiting_for_too_long`; the dialog stays open with the sentence "Keep what we are waiting for under 200 characters." and the typed text still in the field; the field has `maxlength="200"`). Add `waiting_for_too_long` with that sentence to `PEOPLE_MESSAGES`.
- [ ] **Step 4b: The People table.** Add the `next_action` column (shows `nextActionText`) and the `waiting_for` filter to `web/src/lib/sales/people/table/columns.ts` and `query.ts`, with a `columns.test.ts` case `the next action column shows the action and what we wait for`.
- [ ] **Step 5: Run Task 7 tests, expect PASS.** Commit `feat(sales): next action on the lead page, the outcome form, the status forms and the new-lead form`.

### Task 8: Today, the calling queue, the follow-up template and "What next?" (part 1)

**Files:**
- Create: `crates/db/migrations/0095_follow_up_template.sql`
- Modify: `crates/db/src/sales/google/templates.rs`, `crates/api/src/routes/sales/google.rs` (`TemplateInput`, `EmailTemplateChoice`, `send_email`), `crates/api/src/routes/sales/whatsapp.rs` (send), `crates/db/src/sales/people.rs`
- Modify: `web/src/lib/sales/day/TodayQueue.svelte`, `web/src/lib/sales/day/table/rows.ts`, `web/src/lib/sales/day/calling-queue.ts`, `web/src/lib/sales/google/EmailSettings.svelte`, `web/src/lib/sales/google/EmailTab.svelte`, `web/src/lib/sales/whatsapp/WhatsAppTab.svelte`, `web/src/routes/(app)/sales/people/[id]/+page.svelte`
- Test: `crates/api/tests/it/sales/email.rs`, `crates/api/tests/it/sales/whatsapp.rs`, `web/src/lib/sales/day/calling-queue.test.ts`

**Interfaces:**
- Produces: column `sales_email_templates.for_follow_ups boolean not null default false`, unique index `(studio_id) where for_follow_ups`; `TemplateRow.for_follow_ups`, `TemplateInput.for_follow_ups`, `EmailTemplateChoice.for_follow_ups`; `people::clear_due_action(conn, person, kind: FollowUpAction, today: NaiveDate) -> Result<bool, sqlx::Error>`; send answers gain `next_action_cleared: bool`; web `actionHref(row: { id: string; follow_up_action; follow_up_on }, today: string): { href: string; label: 'Call' | 'Email' | 'WhatsApp' }` in `calling-queue.ts` (Email: `queueHref(id) + '&tab=email&compose=followup'`; WhatsApp: `queueHref(id) + '&tab=whatsapp&compose=1'`; Call: the existing call link).

- [ ] **Step 1: Failing tests.** `email.rs` `a_second_follow_up_template_unticks_the_first`; `email.rs` `sending_from_a_due_email_action_clears_it_and_says_so` (and `an_email_before_the_day_or_to_a_whatsapp_action_leaves_it`); `whatsapp.rs` `sending_from_a_due_whatsapp_action_clears_it`; `calling-queue.test.ts` `actionHref follows a due action and falls back to Call`.
- [ ] **Step 2: Run, expect FAIL.** **Step 3: Implement.** `clear_due_action` clears the four fields only when `follow_up_action = kind` and `follow_up_on <= today` (today in the rep's zone via `rep_zone`), and adds no entry. Today's rows use `actionHref` for the main button and show `nextActionText` in their detail line. The lead page: when `dueAction(person, today)` is email or whatsapp, that button is the main one and Call turns quiet; the `?call=1` auto-dial effect does nothing unless `dueAction` is `'call'` or null. `?compose=followup` makes EmailTab open the composer with the `for_follow_ups` template (an empty composer without one). After a send answers `next_action_cleared: true`, the page opens SetNextAction titled "What next?".
- [ ] **Step 4: Failing e2e** `an email action due today opens on the Email tab with the follow-up template and never dials`, then implement anything missing, run, expect PASS.
- [ ] **Step 5:** `npm run gen:api`. Commit `feat(sales): Today and the queue follow the next action; follow-up email template; What next after a send`.

### Task 9: Edit and delete your own notes (part 2)

**Files:**
- Create: `crates/db/migrations/0096_entry_edits.sql`, `crates/db/src/sales/crm/edits.rs`
- Modify: `crates/db/src/sales/crm/mod.rs`, `crates/db/src/sales/timeline.rs`, `crates/api/src/routes/sales/people.rs` (routes, timeline page items), `web/src/lib/sales/people/Timeline.svelte`, `web/src/lib/sales/people/types.ts`
- Test: `crates/api/tests/it/sales/people.rs` (new section), `web/tests/e2e/crm-feedback.spec.ts`

**Interfaces:**
- Produces: column `app.sales_timeline.edited_at timestamptz null`; routes `PATCH /api/sales/timeline/{entry_id}` body `{ text?: string, connected?: bool, status?: SetStatus }` and `DELETE /api/sales/timeline/{entry_id}`; codes `403 not_your_entry`, `409 cannot_edit`; timeline item JSON gains `mine: bool`, `edited: bool`, `can_undo: bool` (Task 11 fills `can_undo`; false until then); `edits::edit_note(conn, actor, entry, text, now)`, `edits::delete_note(conn, actor, entry)`.

- [ ] **Step 1: Failing tests.** `people.rs` `you_can_edit_and_delete_your_own_note`; `someone_elses_note_is_403_for_everyone_even_the_sales_lead`; `an_email_whatsapp_meeting_import_or_next_action_entry_cannot_be_edited` (`409 cannot_edit`); `an_edited_note_is_marked_and_keeps_its_earlier_text_in_data` (`data.edits[0].text` is the old text, not in the page JSON).
- [ ] **Step 2: Run, expect FAIL.** **Step 3: Implement.** A note's edit rewrites `summary` and `data.text`, appends `{at, text: old}` to `data.edits`, sets `edited_at`. Delete removes the row. The page: own entries get a "…" (visible on hover and on keyboard focus) with Edit (inline textarea, Save/Cancel) and Delete (confirm "Delete this note?"); "(edited)" after the time.
- [ ] **Step 4: Failing e2e** `edit and delete your own note`, run, expect PASS. `npm run gen:api`. Commit `feat(sales): edit and delete your own notes`.

### Task 10: Outcomes remember the lead from just before them (part 2, groundwork)

**Files:** Modify `crates/domain/src/sales/timeline.rs`, `crates/db/src/sales/people.rs`, `crates/db/src/sales/crm/wrapup.rs`, `crates/db/src/sales/followups.rs` (`ask_closer`). Test: `crates/api/tests/it/sales/wrap_up.rs`, `crates/api/tests/it/sales/statuses.rs`.

**Interfaces:**
- Produces: `domain::sales::timeline::Before { status, lane, follow_up_on, follow_up_time, follow_up_action, waiting_for, meeting_at, meeting_remarks, lost_reason, tries, next_try_at, parked_at }` (serde, stored at `data.before`); `people::before_of(conn, person) -> Result<Before, sqlx::Error>` (read under the row lock the writes already take); `people::restore(conn, person, &Before, now) -> Result<(), sqlx::Error>`; entry `data.handed_on: bool` (true when the outcome parked the lead, moved it to another rep, or asked the closer); `ask_closer` returns `Result<bool, _>` (true when it asked).

- [ ] **Step 1: Failing tests.** `wrap_up.rs` `a_wrap_up_entry_keeps_the_lead_as_it_was_before` (status, follow-up, tries before the call); `statuses.rs` `a_status_entry_keeps_the_lead_as_it_was_before`; `wrap_up.rs` `an_outcome_that_reaches_dc_and_asks_the_closer_is_marked_handed_on`.
- [ ] **Step 2: Run, expect FAIL.** **Step 3: Implement** in `wrap_up` (read `before_of` right after the row lock) and in `set_status_by`. **Step 4: Run, expect PASS.** Commit `feat(sales): outcome entries keep the lead as it was before them`.

### Task 11: Change and delete your latest outcome (part 2, server)

**Files:** Modify `crates/db/src/sales/crm/edits.rs`, `crates/db/src/sales/crm/wrapup.rs` (extract the summary builder), `crates/db/src/sales/calls.rs`, `crates/api/src/routes/sales/people.rs`. Test: `crates/api/tests/it/sales/edits.rs` (create; add `mod edits;` in `sales/mod.rs`).

**Interfaces:**
- Consumes: Task 9's routes and columns, Task 10's `Before`, `restore`, `handed_on`.
- Produces: `edits::undo_block(conn, entry: &EntryRow, actor: UserId) -> Result<Option<&'static str>, sqlx::Error>` returning `None` when undo is allowed, else one of `"no_snapshot"`, `"later_change"`, `"not_yours"`, `"handed_on"`; `edits::change_outcome(conn, actor, entry, ChangeOutcome { text, connected, status }, now)`; `edits::delete_outcome(conn, actor, entry, now)`; code `409 real_call` for deleting a browser-call outcome.

  "Later change" = any entry on the lead after this one whose kind is `call`, `status`, `next_action`, `meeting`, `owner`, `onboarded` or `change`, by anyone.

- [ ] **Step 1: Failing tests** in `edits.rs`:
  - `deleting_your_latest_phone_outcome_puts_the_lead_back_and_removes_the_call` (status, follow-up, tries, next try back; call row gone; Today counts it no more).
  - `changing_the_latest_outcome_rewrites_it_in_place` (same entry id and `at`, new summary, `edited_at` set, call `result` updated, the lead carries the new status).
  - `a_browser_call_outcome_can_be_changed_but_not_deleted` (`409 real_call`).
  - `undo_is_refused_after_a_later_change_by_someone_else` (Review Focus 1: the sales lead moves the lead → `can_undo == false`, `DELETE` → `409 cannot_edit`; `PATCH {text}` still works).
  - `an_outcome_saved_before_this_release_lets_you_edit_its_note_only` (Review Focus 2: an entry without `data.before`).
  - `a_handed_on_outcome_cannot_be_undone`.
  - `an_older_outcomes_note_edit_regenerates_its_summary_and_keeps_its_tries`.
  - `the_timeline_page_says_mine_edited_and_can_undo`.
- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement.** `change_outcome` with only `text`: rewrite `data.remark` and the summary (tries frozen as written). With `connected` or `status`: requires `undo_block == None`; `restore(before)`, then apply the new choice with the wrap-up's own status write and attempt rules, recompute the summary, update the call's `result`/`answered_at`, keep the entry's id, `at` and original `data.before`. `delete_outcome`: requires `undo_block == None` and a phone or hand-logged outcome; `restore(before)`, delete the call row (phone), delete the entry, hint the person.
- [ ] **Step 4: Run, expect PASS.** `npm run gen:api`. Commit `feat(sales): change or delete your latest outcome, which puts the lead back`.

### Task 12: Edit and delete outcomes on the page (part 2, web)

**Files:** Modify `web/src/lib/sales/people/Timeline.svelte`, `web/src/lib/sales/people/OutcomeForm.svelte`, `web/src/routes/(app)/sales/people/[id]/+page.svelte`. Test: `web/tests/e2e/crm-feedback.spec.ts`.

**Interfaces:**
- Consumes: Task 9/11 routes and the `mine`, `edited`, `can_undo` fields.
- Produces: OutcomeForm prop `editing?: { entryId: string; connected: boolean; status: string | null; remark: string; follow: {...} }` (prefills; Save sends `PATCH /api/sales/timeline/{entryId}`; the heading reads "Change this outcome").

- [ ] **Step 1: Failing e2e** `change your latest outcome from the history` and `delete your latest outcome and the lead goes back` (confirm text exactly "Delete this outcome? The lead goes back to how it was before it.") and `an older outcome offers Edit note only`.
- [ ] **Step 2: Run, expect FAIL.** **Step 3: Implement.** Your own outcome's "…": Edit note (inline, any outcome); Change (only `can_undo`) opens OutcomeForm with `editing`; Delete (only `can_undo` and not a browser call). **Step 4: Run, expect PASS.** Commit `feat(sales): change, edit and delete your outcomes from the history`.

### Task 13: One card for the call (part 7)

**Files:** Modify `web/src/routes/(app)/sales/people/[id]/+page.svelte`, `web/src/lib/sales/people/OutcomeForm.svelte`. Test: `web/tests/e2e/crm-feedback.spec.ts`, and the existing outcome and calling-layout e2e specs (find them with `rg -l "outcome-form" web/tests/e2e`).

**Interfaces:** Consumes Task 4's "Didn't call", Task 7's NextActionFields, Task 4's remark-for-both-forms `bodyFor`.

- [ ] **Step 1: Failing e2e** `the call card stands at the top of History and the note box hides while it is open`: open a phone wrap-up → `outcome-form` is inside `section.history` above the timeline; the note box is not visible; the card has "Answered", "No answer", "Didn't call" and a field labelled "Note" in both forms; after Save the note box is back. And `the card fits 1366 x 768 with Save and next in view` at that size in the calling layout.
- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement.** Remove `aside.outcome` and the `with-form` grid; in `section.history` render OutcomeForm in the NoteBox's place while `formOpen && !narrow`, NoteBox otherwise. OutcomeForm: label "Remark" becomes "Note", and the Note field is drawn in the No answer form too. Keep the phone sheet as it is (it gains the field through OutcomeForm). Update the existing e2e specs whose selectors assumed the right-hand column.
- [ ] **Step 4: Run the new test and the updated existing specs, expect PASS.** Commit `feat(sales): the call's result, outcome and note in one card at the top of History`.

### Task 14: The full check before the owner's review

- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and with the test endpoints feature for the api crate.
- [ ] `cargo test -p domain -p db -p providers` and `cargo test -p api --test it sales::` (expect every sales test to pass; name any failure).
- [ ] From `web/`: `npm run gen:api` (no diff), `npm run check` (0 errors), `npx vitest run src/lib/sales`, `npx playwright test tests/e2e/crm-feedback.spec.ts` plus the sales e2e specs touched in Task 13.
- [ ] `scripts/ci-secret-scan.ps1`: 0 hits.
- [ ] Ask the owner before pushing, opening a PR, merging or deploying.
