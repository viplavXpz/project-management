# Sales CRM — Lane A: people, companies and the wrap-up card Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** a rep can find, open, edit and note a person or company, change status, and wrap up a call in one card.

**Architecture:** thin Axum handlers over SQL in `db::sales::crm`, rules in `domain::sales::crm`. The web pages use the shared UI kit. The wrap-up card is one component driven by the foundation's `wrapUp` store, so calling (lane C) opens the same card.

**Tech Stack:** as the foundation.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §5, §6, §7.2, §8.2.

## Global Constraints

- Overview rules 1–12 apply. Own files only.
- A rep never learns that another rep's record exists: a duplicate check that hits someone else's record answers `409 { code: "with_sales_team" }` with no id and no name.
- Lists are paged (`limit` at most 100, keyset cursor), filtered and sorted in SQL.
- Editing a person or company writes `updated_at` and sends `hint_user(owner, sales_person, id)`.

## Owned files

`crates/db/migrations/0056_sales_people.sql` (only if needed) · `crates/domain/src/sales/crm/**` · `crates/db/src/sales/crm/**` · `crates/api/src/routes/sales/{people,settings}.rs` · `crates/api/tests/it/sales/{people,companies,wrap_up,routes_a}.rs` · `web/src/lib/sales/people/**` · `web/src/routes/(app)/sales/{people,companies,settings}/**` · `web/tests/e2e/sales-people.spec.ts`, `sales-wrap-up.spec.ts`

## Review Focus

1. Two reps create the same person at the same moment (same phone): one wins, the other gets the duplicate answer; no second row.
2. A wrap-up sent twice for one call (double click, retry after a timeout) changes the person once.
3. A status that needs a date, sent without one, changes nothing at all (no half-saved remark).
4. Search text with `%`, `_`, quotes or 200 characters neither errors nor scans the whole table.
5. A person whose company is reassigned while their page is open: the next save answers `404`, and the page says the person is no longer theirs.

---

### Task A1: People and companies API

**Files:** `crates/db/src/sales/crm/{mod,list,write}.rs`, `crates/domain/src/sales/crm/{mod,search,dupe}.rs`, `crates/api/src/routes/sales/people.rs`, tests `people.rs`, `companies.rs`, `routes_a.rs`

**Interfaces:**
- Consumes: C1 `SalesUser`; C4 `person`, `set_status`, `assign_company`, `assign_person`, `timeline::{add,page}`, `settings::get::<LostReasons>`.
- Produces (HTTP, all under `SalesUser`):
  - `GET /api/sales/people?q&status&lane&list_id&country&owner_id&follow_up=late|today|future|none&parked=true&cursor&limit` → `{ items: PersonListItem[], next_cursor }`. `PersonListItem { id, name, job_title, company_id, company_name, status, lane, follow_up_on, follow_up_time, main_phone, country, time_zone, tries, parked, last_activity_at, owner_id, owner_name }`. `owner_id` filter and `owner_name` need `sales.see_all`.
  - `POST /api/sales/people` `{ name, company_id? | company_name?, job_title?, email?, phones: [{ raw, is_main }], linkedin_url?, location? }` → `201 { id }`.
  - `GET /api/sales/people/{id}` → `PersonDetail { ...PersonListItem, email, linkedin_url, location, meeting_at, meeting_remarks, lost_reason, do_not_contact, whatsapp_opt_out, email_opt_out, email_bounced, lead_date, data_source, lead_category, list_name, phones: PhoneRef[], colleagues: [{ id, name, job_title, status }], counts: { calls } }`.
  - `PATCH /api/sales/people/{id}` (any editable field; `If-Unmodified-Since`-style `updated_at` guard → `409 stale`).
  - `POST /api/sales/people/{id}/phones`, `PATCH|DELETE /api/sales/people/{id}/phones/{phone_id}`.
  - `POST /api/sales/people/{id}/status` body `SetStatus` → `200 PersonDetail`; `422 { code: "follow_up_date_required" | "meeting_time_required" | "unknown_status" | "reason_required" }`.
  - `GET /api/sales/people/{id}/timeline?before&limit` · `POST /api/sales/people/{id}/notes { text }`.
  - `GET /api/sales/companies?q&owner_id&cursor&limit` · `POST /api/sales/companies` · `GET /api/sales/companies/{id}` (with its people) · `PATCH /api/sales/companies/{id}`.
  - `POST /api/sales/assign { company_ids?: [], person_ids?: [], to: user_id | null }` (`sales.assign`; at most 500 ids).
  - `GET /api/sales/statuses` → `{ statuses: StatusDef[], lost_reasons: string[] }`.

- [ ] **Step 1: Write the failing unit tests** (`domain::sales::crm`):
  - `search::terms("  Anita   rao ")` → `["anita","rao"]`; a 300-character query is cut to 100; `%` and `_` are escaped.
  - `dupe::key(email, phones)` normalises email case and uses E.164.
  - `reason_needed(from_status, from_lane, to_lane)`: true only when leaving MS or DC for a closed status other than CO.
- [ ] **Step 2: Run** `cargo test -p domain sales::crm` — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS.
- [ ] **Step 5: Write the failing API tests:**
  - `people.rs`: `a_rep_lists_only_their_people`; `filters_combine` (status + follow_up=late + q); `paging_walks_every_row_once` (250 people, limit 100 → 3 pages, 250 distinct ids); `create_normalises_phones_and_sets_country_and_zone` (`"98765 01234"` → `+919876501234`, `IN`, `Asia/Kolkata`); `create_with_a_bad_number_keeps_it_as_invalid_text`; `duplicate_of_my_own_person_names_it` (`409 { code: "duplicate", id }`); `duplicate_of_another_reps_person_reveals_nothing` (`409 { code: "with_sales_team" }`, body has no `id`); `two_creates_at_once_make_one_person`; `patch_with_a_stale_updated_at_is_refused`; `status_cb_without_a_date_is_422_and_changes_nothing`; `leaving_ms_for_ni_needs_a_reason`; `a_note_lands_on_the_timeline_newest_first`; `another_reps_person_is_404_on_every_route`.
  - `companies.rs`: `adding_a_person_to_my_company_makes_them_mine`; `assign_moves_company_and_people_and_needs_the_capability` (a rep → `404`); `assign_to_null_returns_them_to_the_pool`.
- [ ] **Step 6: Run** `cargo test -p api --test it sales::people sales::companies` — FAIL. **Step 7: Implement** (unique partial index on `(studio_id, e164)` for main phones is *not* used; the duplicate check runs under `pg_advisory_xact_lock(hashtext(studio_id || key))`). Add every route to `routes_a.rs`. **Step 8: Run** — PASS. **Commit.**

### Task A2: Wrap-up endpoint

**Files:** `crates/domain/src/sales/crm/wrapup.rs`, `crates/db/src/sales/crm/wrapup.rs`, `people.rs` (handler), test `wrap_up.rs`

**Interfaces:**
- Consumes: C3 `WrapUp`, `may_auto_no_response`; C4 `calls::{start,finish,mark_wrapped_up}`, `set_status`, `timeline::add`, `day::record_attempt`, `day::next_in_today`.
- Produces: `POST /api/sales/people/{id}/wrap-up` exactly as C5.1; `409 { code: "already_wrapped_up" }` when the call already has `wrapped_up_at`.

Behaviour, in one transaction:
1. `source = Phone` and no `call_id`: create the call (`start` then `finish`, result `answered` or `no_answer`, no duration).
2. Not connected: if `may_auto_no_response(current)` and no `status` was sent, set NR. A sent `status` (the "Call back on…" choice) is applied instead.
3. Connected: `status` is required; `remark` becomes the note text.
4. One timeline entry of kind `Call` with summary `"<CODE>. <remark>"` (or `"NR. No answer, attempt N."`), `ref_id` = the call.
5. `record_attempt(connected)`; `mark_wrapped_up`; `next_in_today`.

- [ ] **Step 1: Failing unit tests** (`wrapup.rs`): `connected_needs_a_status`; `not_connected_defaults_to_nr_only_from_early_statuses` (a person at CB stays CB); `summary_text` for both forms.
- [ ] **Step 2: Failing API tests** (`wrap_up.rs`): `no_answer_sets_nr_counts_the_try_and_adds_one_timeline_entry`; `no_answer_on_a_person_at_cb_keeps_cb`; `connected_saves_status_remark_and_follow_up`; `connected_ms_without_a_time_is_422_and_nothing_is_saved`; `a_phone_call_creates_the_call_row`; `the_same_call_cannot_be_wrapped_up_twice`; `call_back_on_a_date_from_the_no_answer_form_sets_cb`; `it_returns_what_record_attempt_and_next_in_today_say` (with the foundation defaults: `tries` 1, `next_person_id` null).
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::wrap_up` — PASS. **Commit.**

### Task A3: People, Companies and the person page (web)

**Files:** `web/src/lib/sales/people/{PeopleList,PersonHeader,PhoneMenu,StatusPicker,Timeline,NoteBox,PersonForm,CompanyPeople,filters.ts,local-time.ts}.svelte|ts`, routes `people/+page`, `people/[id]/+page`, `companies/+page`, `companies/[id]/+page`

**Interfaces:**
- Consumes: C6 stubs `callItem`, `whatsappItem`, `CallsTab`, `WhatsAppTab`, `EmailTab`, `BookMeeting`, `SendBrochure`, `OnboardButton`; UI kit `List`, `ListRow`, `Status`, `Select`, `DatePicker`, `Tabs`, `PageHeader`, `EmptyState`, `OverflowMenu`.
- Produces: `PhoneMenu` (items: `callItem`, `whatsappItem` if not null, Copy number; Enter runs the first enabled item); `StatusPicker { personId, current, onsaved }` (six quick buttons from `quick_button`, "More", follow-up chips Tomorrow · 3 days · Next week · Pick date, optional time, reason select when `reason_needed`).

- [ ] **Step 1: Failing unit tests** (vitest): `local-time.test.ts` — `localTime("Asia/Kolkata", now)` → `"3:26 pm"`; `insideHours(zone, now, "09:00", "18:00")`; `filters.test.ts` — query string ↔ filter object round trip; `PhoneMenu.test.ts` — with the foundation defaults the items are "Call from my phone" and "Copy number"; a `do_not_contact` person has Call disabled with the reason "Marked do not contact".
- [ ] **Step 2: Run** `npx vitest run src/lib/sales/people` — FAIL. **Step 3: Build** the pages: People (search box, filter chips, boxed rows with a tone dot by lane, one action "Open" plus "⋯"), person page (header as design §7.2, tabs Notes · Calls · WhatsApp · Email · Company, in-place edit), Companies, company page with `OnboardButton` in the header. **Step 4: Run** vitest and `npm run check` — PASS.
- [ ] **Step 5: Write** `sales-people.spec.ts` (run in Wave 2): a rep searches and opens a person; edits the job title in place; adds a note; sets CB with "Tomorrow"; the phone menu opens with the keyboard and Copy number copies E.164; phone width shows the header stacked and no sideways scroll; no axe violations. **Commit.**

### Task A4: Wrap-up card and settings shell (web)

**Files:** `web/src/lib/sales/people/{WrapUpHost,WrapUpCard,WrapUpPill,StatusSettings}.svelte`, `settings/+page.svelte`

**Interfaces:** Consumes `wrapUp` store (C6), `StatusPicker`, `BookMeeting`, `SendBrochure`. Produces the card of design §8.2 and the settings page that mounts the six section components of C6 in this order: Statuses, The day, Calling, WhatsApp, Email, Team board.

- [ ] **Step 1: Failing unit tests** (`WrapUpCard.test.ts`): `connected: false` shows the no-answer form with "Save and next", "Call again", "WhatsApp instead", "Call back on…"; `connected: true` shows status buttons, remark, follow-up; `connected: null` shows a toggle between both; Save is disabled while saving; after a save with `next_person_id` it navigates to that person, otherwise it closes; while the card is open the next person in Today is fetched ahead with SvelteKit's `preloadData`, so "Save and next" opens at once; Escape shrinks the card to the pill, never closes it.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** The pill reads "1 call to wrap up". **Step 4:** `StatusSettings`: rename, reorder, hide, choose the six quick buttons, set "needs a follow-up date"; `PUT /api/sales/settings/statuses` (`sales.settings`; codes of built-in statuses cannot be deleted, only hidden) with API tests `a_rep_cannot_edit_statuses`, `exactly_up_to_six_quick_buttons`.
- [ ] **Step 5: Run** all lane tests, `npm run check`. **Step 6: Write** `sales-wrap-up.spec.ts`: "Call from my phone" → card → No answer → Save → the person shows NR and "attempt 1"; connected → CB tomorrow with a remark → timeline shows it; the pill blocks a second call until saved. **Commit.**

### Done when

`cargo test -p domain sales::crm`, `cargo test -p api --test it sales::people sales::companies sales::wrap_up`, `npx vitest run src/lib/sales/people` and `npm run check` pass; both Playwright specs are written; the report lists rulings and any new environment variables (none expected).
