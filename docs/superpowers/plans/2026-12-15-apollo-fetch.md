# Apollo: find numbers and emails, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A "Find numbers and emails" button (Apollo import page, People bulk bar) that shows the credit cost, then fetches emails at once and phone numbers through Apollo's webhook, in a background job of batches of 10.

**Architecture:** A press stores one `sales_apollo_fetches` row and one `sales_apollo_fetch_people` row per lead, then enqueues the sales job `imports.apollo_fetch`. Each batch of 10 calls `POST /api/v1/people/bulk_match`; emails are written from the answer; when numbers are wanted the call carries `webhook_url = {APP_ORIGIN}/api/sales/apollo/numbers/{token}` and a `sales_apollo_requests` row keeps only the token's SHA-256. The public webhook adds numbers to that request's leads only.

**Tech Stack:** Rust (Axum, sqlx, Postgres 18 with forced RLS), SvelteKit / Svelte 5, vitest.

**Spec:** `docs/superpowers/specs/2026-12-15-apollo-fetch-design.md`

## Global Constraints

- Migration `crates/db/migrations/0098_apollo_fetch.sql` (0097 belongs to another branch). Every new table: RLS enabled and forced, `owner_all` policy for `xp_migrator`, grants to `xp_app`; a populate row in `db::sales::testing` (the RLS test's "zero rows is meaningful" check). Record `&[93, 94, 95, 96]` (released 15 Dec in afefe3a) in `upgrade_order.rs` MAIN_RELEASES; 0097/0098 stay "newer".
- Who: `sales.import` (sales lead, Admins); anyone else `404`. At most 500 leads per press.
- Batches of 10 (`BATCH = 10`). Credit rates: setting `imports.apollo_credits` `{email: 1, phone: 8}`, no UI.
- Webhook: unknown, used or expired token: `404` with an empty body. Single use, expires 24 h after the request. Body limit `notify::webhooks::MAX_BODY`; an in-memory bucket (5 per second, burst 20) answers `429` beyond.
- Words (spec): "Find numbers and emails", "Find both", "Emails only", "Cancel", "12 leads have no email, 30 have no number. Up to 12 email credits and 240 phone credits (Apollo charges only for what it finds).", "Finding numbers and emails… 30 of 42", "Number on its way from Apollo", "Apollo found no number", "Found through Apollo: email", "Found through Apollo: number", "Apollo is out of credits", "Check the Apollo key", "Apollo is not set up".
- Tests never call real Apollo; only `sales::apollo_fetch` api tests run locally (shared database); no Playwright run.

## Rulings (the builder's calls)

1. The ids: we send `{"id": apollo_id}` plus name, company, domain and LinkedIn per lead (imports keep Apollo's *contact* id; the extra fields let Apollo match when the id is not a person id). The answer's `matches[i]` lines up with `details[i]`; its `id` is stored as `apollo_person_id`, which the webhook matches on (falling back to `sales_people.apollo_id`).
2. Rows are re-checked when their batch is sent: an email or a valid number that arrived meanwhile drops that part.
3. Do-not-contact leads are skipped (no credits spent on them).
4. An import press takes the first 500 leads that need anything (press again for the rest); a selection over 500 is refused (`422 too_many`). "All matching" in the bulk bar is not offered: tick up to 500.
5. A webhook is the whole answer for its request: every waiting lead of that request it gives no number to becomes "Apollo found no number".
6. Expiry is read, not written: a wait older than 24 h reads as "Apollo found no number" and no longer blocks a new press. No timer.
7. "Apollo found no number" shows only while the lead still has no valid number.
8. Apollo errors: out of credits (402, or a message naming credits) and a refused key (401/403) stop the fetch with that reason; busy/unavailable retry the job; any other refusal of one batch marks that batch's leads done (numbers "none") and goes on.
9. Email credits are estimated as the leads with no email (the spec's sentence); Apollo may charge a matched lead that wanted only a number too — the dialog says "Up to".
10. The credit rates have no settings screen (no Imports settings page exists); defaults 1 and 8.
11. The rate limit is in-memory and global (the other public hooks have only a body limit and a secret).
12. The fake Apollo's sample list (dev server, e2e) gets one lead without an email and one without a number, so the button has something to find.

## Review Focus

- A replayed or guessed webhook URL: `404`, nothing written (test `a_token_works_once_and_only_for_its_leads`).
- A webhook naming a lead outside its request: that lead is untouched (same test).
- Two presses on the same leads: the second skips leads waiting or queued (test `nothing_is_fetched_twice`).
- Apollo out of credits halfway: the fetch stops, the page can say so, no retries burn the queue (test `out_of_credits_and_a_refused_key_stop_the_fetch`).
- A lead whose email was typed meanwhile: never replaced (test `emails_fill_only_empty_fields`).

---

### Task 1: Provider `bulk_match` and the fake

**Files:** Modify `crates/providers/src/apollo.rs` (doc comment, trait, http client, fake, unit tests).

**Interfaces (produces):**
- `pub const MATCH_BATCH: usize = 10;`
- `pub struct MatchDetail { pub apollo_id: String, pub first_name: Option<String>, pub last_name: Option<String>, pub organization_name: Option<String>, pub domain: Option<String>, pub linkedin_url: Option<String> }`
- `pub struct MatchedPerson { pub id: String, pub email: Option<String> }`
- `ApolloError::OutOfCredits`, `ApolloError::KeyRefused` (Display "Apollo is out of credits", "Check the Apollo key").
- `Apollo::bulk_match(&self, people: &[MatchDetail], webhook_url: Option<&str>) -> Result<Vec<Option<MatchedPerson>>, ApolloError>` — one entry per detail, in order. `webhook_url` given ⇒ `reveal_phone_number=true`.
- Fake: `FakeApollo::with_person(self, apollo_id: &str, email: Option<&str>, phones: &[&str]) -> Self`; `FakeApollo::take_webhooks(&self) -> Vec<(String, Value)>` (url, body `{"status":"success","people":[{"id","phone_numbers":[{"raw_number","sanitized_number","type_cd":"mobile"}]}]}`); logs `bulk_match:<n>` or `bulk_match:<n>:phones`.

- [ ] Tests: `bulk_match_posts_ten_and_asks_for_phones_only_with_a_webhook` (axum stub: path `/api/v1/people/bulk_match`, query has `reveal_phone_number=true` and `webhook_url` only when given, body `details` length 10, answer `matches` with a null maps to `None`); `bulk_match_maps_402_and_401`; `the_fake_matches_known_people_and_queues_a_webhook`. Update `only_read_endpoints_are_called` to keep proving the import's two calls.
- [ ] Implement; update `imports.rs`'s `ApolloError` match (`OutOfCredits` → `422 apollo_out_of_credits`, `KeyRefused` → `422 apollo_key_cannot_read`).
- [ ] `cargo test -p providers apollo`; commit.

### Task 2: Migration, db layer, domain helpers

**Files:** Create `crates/db/migrations/0098_apollo_fetch.sql`, `crates/db/src/sales/imports/apollo_fetch.rs`, `crates/domain/src/sales/imports/fetch.rs`; modify `crates/db/src/sales/imports/mod.rs`, `crates/domain/src/sales/imports/mod.rs`, `crates/db/src/sales/testing.rs`, `crates/db/tests/it/upgrade_order.rs`.

Tables:
- `sales_apollo_fetches(id, studio_id, import_job_id null → sales_import_jobs on delete set null (import_job_id), started_by → users, want_phone bool, state running|done|stopped, stop_reason null|out_of_credits|key_refused|not_set_up, total, done, emails_found, numbers_asked int, created_at, finished_at)`. RLS: `app.sales_import_access()`.
- `sales_apollo_fetch_people(fetch_id, person_id, studio_id, n, want_email, want_phone, sent_at, request_id, apollo_person_id, email_found bool, phone_state null|waiting|found|none, phone_until)`; PK `(fetch_id, person_id)`; cascades from fetch and person. RLS: read by import access **or** when the person is visible (the Details tab); write by import access.
- `sales_apollo_requests(id, studio_id, fetch_id, token_hash bytea unique, created_at, expires_at, used_at)`. RLS: import access.

Domain (`fetch.rs`): `MAX_PER_PRESS = 500`, `BATCH = 10`, `NUMBER_WAIT_HOURS = 24`; `ApolloCredits {email: u32, phone: u32}` + `ApolloCreditsKey` ("imports.apollo_credits"); `cost_sentence(need_email, need_phone, rates) -> String` (spec words); `webhook_numbers(&Value) -> Vec<(String, Vec<String>)>` (people|matches, phone_numbers[].sanitized_number|raw_number|number, sanitized_phone, mobile_phone).

Db (`apollo_fetch.rs`), all on `&mut PgConnection`:
- `eligible(conn, Target, want_phone, now) -> Eligible { leads, no_apollo_id, need_email, need_phone, people: Vec<(Uuid, bool, bool)> }` (Target = `Import(Uuid)` | `People(Vec<Uuid>)`; rulings 2–4).
- `create(conn, studio, by, import_job_id, want_phone, &people, now) -> Uuid`.
- `next_batch(conn, fetch_id) -> Option<Batch>` / `mark_request(conn, fetch_id, &persons, token_hash, now) -> Uuid` / `record_answer(conn, fetch, &rows, &answers, now)` / `stop(conn, fetch_id, reason, now)` / `finish(conn, fetch_id, now)`.
- `take_request(conn, token_hash, now) -> Option<(Uuid, Uuid)>` (marks used) / `apply_numbers(conn, request_id, &numbers, now) -> (found, none)`.
- `view(conn, fetch_id)`, `latest_for_import(conn, import_id)`, `number_wait(conn, person, now) -> Option<&'static str>` ("waiting" | "none").

- [ ] Domain unit tests: `the_cost_sentence_is_the_specs`, `webhook_numbers_reads_people_and_matches`.
- [ ] Write the migration, db functions, populate rows; `cargo check -p db -p domain`; `cargo test -p domain fetch`; commit.

### Task 3: API routes, job, webhook, person detail

**Files:** Create `crates/api/src/routes/sales/apollo_fetch.rs`, `crates/api/src/sales_jobs/apollo.rs`, `crates/api/tests/it/sales/apollo_fetch.rs`; modify `routes/sales/mod.rs`, `sales_jobs/mod.rs`, `routes/sales/people.rs` (`PersonDetail.apollo_number: Option<String>`), `sales_deps/apollo.rs` (doc, sample fake per ruling 12), `tests/it/sales/mod.rs`.

Routes (`sales.import` unless public):
- `POST /api/sales/apollo/fetch/preview` `{import_id?|person_ids?}` → `FetchPreview {leads, no_apollo_id, need_email, need_phone, email_credits, phone_credits, too_many, cap, sentence}`; `409 apollo_not_set_up`.
- `POST /api/sales/apollo/fetch` `{import_id?|person_ids?, phones}` → `202 FetchView`; `409 apollo_not_set_up`, `422 too_many`, `422 nothing_to_find`.
- `GET /api/sales/apollo/fetches/{id}`, `GET /api/sales/imports/{id}/apollo` → `{fetch: FetchView|null}`.
- `POST /api/sales/apollo/numbers/{token}` (public) → `200 {}` | `404` | `413` | `429`.

Job `imports.apollo_fetch {fetch_id}`: batches until done or 150 s, then a follow-up keyed `imports.apollo_fetch:{id}:{done}`; pause `ApolloDeps.page_pause` between batches.

- [ ] Tests (`sales::apollo_fetch`): `the_button_needs_the_key_and_sales_import`, `the_preview_counts_and_prices`, `emails_fill_only_empty_fields` (+ timeline line, batches of 10 in `fake.calls()`), `numbers_arrive_through_the_webhook` (main only when none, Details waiting → found/none), `a_token_works_once_and_only_for_its_leads`, `a_wait_ends_after_24_hours`, `nothing_is_fetched_twice`, `emails_only_asks_for_no_numbers`, `out_of_credits_and_a_refused_key_stop_the_fetch`, `a_rep_sees_the_wait_on_their_lead`.
- [ ] Implement; `cargo test -p api --test it sales::apollo_fetch`; commit.

### Task 4: Web

**Files:** Create `web/src/lib/sales/imports/apollo-fetch.ts` (+ `.test.ts`), `ApolloFetchButton.svelte`, `ApolloFetchProgress.svelte`, `web/tests/e2e/sales-apollo-fetch.spec.ts` (unrun); modify import page (+ server load), `web/src/lib/ui/table/BulkBar.svelte` (optional `extra` snippet), People page, `PersonHeader.svelte`, `web/src/lib/sales/people/types.ts`; regenerate `openapi.json` / `schema.d.ts`.

- `apollo-fetch.ts`: `progressLine(v)`, `doneLine(v)`, `stopLine(reason)`, `refusalLine(code)`, `numberWaitLine(state)`.
- [ ] vitest for those lines; components; `npm run gen:api`; `npx svelte-check` 0 errors; `npx vitest run src/lib/sales`; commit.

### Task 5: Gates

- [ ] `cargo fmt --all --check`; clippy `-p api -p db -p domain -p providers -D warnings`; `cargo test -p db --test it rls security_checklist`; module tests; web checks; `scripts/ci-secret-scan.ps1`; whole-branch review (opus); fix Critical/Important with tests.
