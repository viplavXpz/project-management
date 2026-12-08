# Sales CRM — Lane F: imports (spreadsheets and Apollo) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** the sales lead brings in a list from Apollo or a spreadsheet in minutes, repeats are caught, doubtful rows wait for her decision, and an import can be undone.

**Architecture:** every import is a job: rows are parsed and staged, matched against existing people, then written in small batches by a background job with progress. Matching and merging are pure functions ported from the old CRM with their tests. Apollo sits behind an adapter with a fake.

**Tech Stack:** as the foundation; `csv` and `calamine` for files.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §10.2, §10.3, §6.1 (phone rule), §9.2 (list priority).

**Read before starting (port the logic and the tests):** `E:\Xplorazzi\agency-twenty\agency-twenty\agency-app\src\lib\import\{headers,map-rows,merge,normalize,dates,parse-csv,parse-xlsx,apollo,job-name}.ts` and their `*.test.ts`; `docs\features\import-and-daily-queue\{spec,decisions}.md`. Sample file for tests: copy 30 rows of `E:\Xplorazzi\agency-twenty\CRM_Lead.csv` with names and numbers replaced by made-up ones (never commit real people). Never open any `.env`.

## Global Constraints

- Overview rules 1–12. Own files only.
- **The old "10-digit Indian mobiles only" rule is dropped.** Any number `parse_phone` accepts is kept (default country from the row's location, else `IN`).
- **An import never spends Apollo credits.** It only reads what the Apollo list already holds; it never calls an Apollo endpoint that reveals or enriches.
- A row with no usable number is skipped and counted, unless the import was started with `keep_without_number: true`, in which case the person is created with status NNF.
- A repeat fills empty fields only, never overwrites, and is stamped with the new list.
- A new person at a company that already has an owner goes to that owner.
- Every created person gets `country` and `time_zone` from the main number (`parse_phone`, `zone_for_country`), falling back to the row's location.
- Writes happen in batches of 200 rows, one transaction per batch (long transactions delay live updates for the whole portal).
- An import only ever creates unassigned people (or people of an existing company's owner). Sharing out is lane B's job.
- Environment variable (read in `sales_deps/apollo.rs`): `APOLLO_API_KEY`. Without it the Apollo choice says "Apollo is not set up yet".

## Owned files

`crates/db/migrations/0061_sales_imports.sql` · `crates/providers/src/apollo.rs` · `crates/domain/src/sales/imports/**` · `crates/db/src/sales/imports/**` · `crates/api/src/routes/sales/imports.rs` · `crates/api/src/sales_jobs/imports.rs` · `crates/api/src/sales_deps/apollo.rs` · `crates/api/tests/it/sales/{imports,import_review,lists,routes_f}.rs` · `crates/api/tests/fixtures/sales/*.csv|*.xlsx` · `web/src/lib/sales/imports/**` · `web/src/routes/(app)/sales/imports/**` · `web/tests/e2e/sales-imports.spec.ts`

## Review Focus

1. A 20,000-row file: memory stays flat (streamed parse, staged rows), the job reports progress, and the portal stays responsive.
2. The same file imported twice: the second run creates nobody and says so.
3. The job is killed half-way (deploy): it resumes from the last finished batch, no row written twice.
4. A file with a strange header row, a byte-order mark, semicolons, or dates as `12/11/2026` and `2026-11-12`: mapped or clearly refused, never silently wrong.
5. Undo after some imported people were already called: those people stay; only untouched ones are removed, and the screen says how many of each.

---

### Task F1: Parsing, mapping and matching rules

**Files:** `crates/domain/src/sales/imports/{mod,headers,rows,dates,matching,merge}.rs`

**Interfaces:**
- Produces:
```rust
pub enum Target { LeadDate, DataSource, LeadCategory, Location, Segment, SubSegment, CompanyName, Name, JobTitle, Phone, CorporatePhone, Email, LinkedinUrl, Website, CallDate, LatestCallDate, FollowUpDate, Status, Remarks, MeetingDate, MeetingTime, MeetingRemarks, Assignee }
pub fn preset(header: &str) -> Option<Target>;            // the 23 old sheet labels, case/space-insensitive ("KDM Name" -> Name, "Contact No" -> Phone, …)
pub struct Mapping(pub Vec<Option<Target>>);              // per column
pub fn map_row(cells: &[String], m: &Mapping, default_country: &str) -> MappedRow;   // normalised; phone via parse_phone; bad phone kept in `raw_phone`
pub fn parse_date(s: &str) -> Option<NaiveDate>;          // 2026-11-12, 12/11/2026 (day first), 12-Nov-2026, Excel serials
pub enum Match { New, Repeat { person: Uuid, by: By /* Email | Phone | Apollo */ }, Review(ReviewReason) }
pub enum ReviewReason { StatusWouldChange, NameDiffersOnPhoneMatch, MatchesTwoPeople, BadNumber }
pub fn decide(row: &MappedRow, index: &LookupIndex) -> Match;      // order: email, then phone, then Apollo id
pub fn merge_fields(existing: &ExistingPerson, row: &MappedRow) -> Vec<FieldWrite>;   // empty fields only
pub fn company_key(name: &str, website: Option<&str>) -> String;   // lower-cased name without "pvt ltd|private limited|llp|inc|ltd", plus the site's domain when present
```
- [ ] **Step 1: Port the tests first** from `import.test.ts`, `import-apollo-csv.test.ts`, `import-apollo-rest.test.ts`, `job-name.test.ts`: header presets; date forms; email and phone normalisation; match order; "fill only if empty"; the review reasons. Replace the Indian-mobile assertions with: `+971 50 123 4567` is kept; a landline is kept; `"12345"` → `BadNumber`. Add: `company_key("Brightleaf Appliances Pvt Ltd", Some("https://www.brightleaf.example/in"))` == `company_key("brightleaf appliances", Some("brightleaf.example"))`.
- [ ] **Step 2: Run** `cargo test -p domain sales::imports` — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS. **Commit.**

### Task F2: Import jobs for spreadsheets

**Files:** `0061_sales_imports.sql`, `crates/db/src/sales/imports/{mod,jobs,stage,write}.rs`, `imports.rs` (routes), `sales_jobs/imports.rs`, tests `imports.rs`, `routes_f.rs`, fixtures

**Interfaces:**
- Consumes: C2 `sales_lists`; C4 `assign_company` (for the "owned company" rule), `timeline::add` (kind `Import`), `jobs::enqueue`, `hint_all`.
- Produces:
  - Tables: `sales_import_jobs (id, studio_id, source 'sheet'|'apollo', list_id, file_name null, apollo_list_id null, mapping jsonb, options jsonb, state 'staged'|'running'|'done'|'failed'|'undone', total int, done int, created int, merged int, skipped_no_number int, skipped_other int, review int, started_by, created_at, finished_at null, error null)`; `sales_import_rows (job_id, n int, data jsonb, outcome null|'created'|'merged'|'skipped'|'review', person_id null, reason null; primary key (job_id, n))`; `sales_people_imports (person_id, job_id, created bool; primary key (person_id, job_id))`.
  - `POST /api/sales/imports/preview` (multipart file, or `{ apollo_list_id }`) → `{ token, columns: [{ header, sample, target }], rows: int, counts: { new, repeats, no_number, review }, problems: [] }` — stages the rows; nothing is written to people.
  - `POST /api/sales/imports { token, list_name, mapping?, keep_without_number }` → `202 { id }`; `GET /api/sales/imports` · `GET /api/sales/imports/{id}` (progress and counts) · `GET /api/sales/imports/{id}/people?kind=created|merged&cursor`.
  - `POST /api/sales/imports/{id}/undo` → removes people this job created that have no call, no outgoing message and no note; `{ removed, kept }`.
  - Job `imports.run { job_id }`: batches of 200 by `n`; each batch re-reads the match index for its rows, writes, records outcomes, updates counters, sends `hint_all(sales_board)`; safe to restart (rows with an outcome are skipped).
  - All of it needs `sales.import`.
- [ ] **Step 1: Failing API tests:** `preview_maps_the_old_sheet_headers_by_itself`; `preview_counts_new_repeats_and_no_number`; `a_run_creates_unassigned_people_with_the_list_and_a_timeline_entry`; `a_repeat_fills_only_empty_fields_and_takes_the_new_list`; `a_person_at_an_owned_company_goes_to_that_owner`; `no_number_rows_are_skipped_or_kept_as_nnf_by_the_option`; `the_same_file_twice_creates_nobody`; `a_killed_job_resumes_without_doubles` (run two batches, drop the lease, run again); `undo_removes_untouched_people_only`; `a_rep_gets_404_everywhere`; `a_20000_row_file_is_staged_in_bounded_memory` (generated file; assert the handler streams — no `Vec` of all rows — by running under a 64 MB allocation guard or by asserting batch inserts of at most 1,000 rows).
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::imports` — PASS. **Commit.**

### Task F3: Review queue and list priority

**Files:** `crates/db/src/sales/imports/review.rs`, `imports.rs`, tests `import_review.rs`, `lists.rs`

**Interfaces:**
- Produces: `GET /api/sales/imports/{id}/review?cursor` → rows with the incoming data, the matched person or people, and the reason in plain words; `POST /api/sales/imports/{id}/review/{n} { decision: "merge" | "create" | "skip" | "mark_repeat" }` (`mark_repeat`, offered only for `MatchesTwoPeople`, sets RE on the newer of the two and merges into the older); `GET /api/sales/lists` → lists with counts (people, unassigned, called, meetings); `PUT /api/sales/lists/order { ids: [] }` (sets `priority` 10, 20, 30…); `PATCH /api/sales/lists/{id} { name }`.
- [ ] **Step 1: Failing API tests:** `each_review_reason_is_raised_by_its_case`; `merge_create_and_skip_each_do_what_they_say`; `mark_repeat_sets_re_on_the_newer_person`; `a_decided_row_cannot_be_decided_again`; `ordering_lists_changes_priority_and_only_the_lead_may`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::import_review sales::lists` — PASS. **Commit.**

### Task F4: Apollo

**Files:** `crates/providers/src/apollo.rs`, `crates/domain/src/sales/imports/apollo.rs`, `sales_deps/apollo.rs`, `imports.rs`

**Interfaces:**
- Produces: `trait Apollo { async fn lists(&self) -> Result<Vec<ApolloList /* { id, name, count } */>, ApolloError>; async fn contacts(&self, list_id: &str, page: u32) -> Result<ApolloPage /* { contacts, has_more } */, ApolloError>; }` with `ApolloHttp` and `FakeApollo`; `pub fn from_contact(c: &ApolloContact) -> MappedRow` (name, title, organisation, website, email, the numbers Apollo already holds — mobile first, LinkedIn, city/country, Apollo id, labels); `GET /api/sales/imports/apollo/lists`; preview and run reuse F2 with `source = 'apollo'` (pages are fetched during staging, 100 a page, with a pause between pages and a retry on a rate-limit answer).
- **Port from** `apollo.ts`: which endpoint lists saved contacts by label and its paging. The adapter test asserts that **only** the list and saved-contacts endpoints are ever called.
- [ ] **Step 1: Failing tests:** unit `from_contact` (mobile preferred over other numbers; no number → `raw_phone` none; a contact with only a corporate number keeps it as the main number); adapter `only_read_endpoints_are_called`, `a_rate_limit_answer_is_retried_then_reported`; API `apollo_lists_need_the_key_and_the_capability`, `an_apollo_import_brings_the_list_in_with_its_apollo_ids`, `a_second_import_matches_by_apollo_id`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p providers apollo && cargo test -p api --test it sales::imports` — PASS. **Commit.**

### Task F5: Imports pages (web)

**Files:** `web/src/lib/sales/imports/{ImportStart,MappingTable,PreviewCounts,ImportProgress,ReviewQueue,ListOrder,ImportsList}.svelte`, routes `imports/+page`, `imports/[id]/+page`

**Interfaces:** Consumes the endpoints above; live topic `sales_board` for progress. Produces the three-step flow (choose Apollo list or file → check columns and counts → start), the progress page with counts and "See the people", the review queue (one row at a time with both sides shown and the four buttons), Undo with its confirmation ("Removes 412 people nobody has contacted. 38 already contacted stay."), and list ordering by drag or by Up / Down buttons (both, for keyboard use).

- [ ] **Step 1: Failing unit tests:** `MappingTable.test.ts` (a column can be remapped; two columns on one target shows an error; Start is disabled until Name and one of Phone or Email are mapped); `PreviewCounts.test.ts` (the sentence "1,240 new, 86 already here, 31 without a number, 12 to review").
- [ ] **Step 2: Run** `npx vitest run src/lib/sales/imports` — FAIL. **Step 3: Implement.** **Step 4: Run** vitest, `npm run check` — PASS.
- [ ] **Step 5: Write** `sales-imports.spec.ts`: upload the fixture file, check the mapping, start, watch it finish, open the people; decide a review row; undo; reorder lists with the keyboard; a rep cannot open the page; axe clean. **Commit.**

### Done when

`cargo test -p domain sales::imports`, `cargo test -p providers apollo`, `cargo test -p api --test it sales::imports sales::import_review sales::lists`, `npx vitest run src/lib/sales/imports`, `npm run check` pass; the spec is written; the report lists rulings and the environment variable.
