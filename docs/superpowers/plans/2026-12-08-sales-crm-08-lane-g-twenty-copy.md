# Sales CRM — Lane G: the copy from Twenty Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** one command copies everything the sales team has in Twenty into the new CRM, can be run again without making doubles, and prints a count report that proves nothing was lost.

**Architecture:** a separate command-line program (`crates/twenty-copy`) that reads a restored Twenty database (read-only connection) and writes into the portal's database through the foundation's tables. Every copied row carries its `twenty_id`, so a re-run updates instead of inserting. It never runs inside the API and never talks to the live Twenty server.

**Tech Stack:** Rust, sqlx (two pools), clap. No web work.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §10.1, §12.

**Read before starting:** the old CRM's data shapes — `E:\Xplorazzi\agency-twenty\agency-twenty\agency-app\src\{objects,fields}\*.ts` (custom objects and person fields), `src\lib\{lead-rules,assignees,group-call-notes,call-note-title}.ts`, `docs\features\multi-assignee-and-phones\decisions.md` (primary assignee), `docs\features\import-and-daily-queue\{decisions,findings}.md` (list names, call notes). Rehearsal data: `E:\Xplorazzi\agency-twenty\db-backups\live-2026-11-29.dump`.

## Global Constraints

- Overview rules 1–12. Own files only (`crates/twenty-copy/**`, `docs/ops/twenty-copy.md`).
- **The dump holds real people.** Restore it only into this lane's own throwaway Postgres (port 5607, a database named `twenty_rehearsal`). Never copy rows, names, numbers or emails into the repository, a test fixture, a log line, a commit message or the report. Reports carry counts and ids only. Tests use made-up data shaped like Twenty's.
- Never touch the `twenty-*` containers, the live Twenty server, or any `.env`.
- The Twenty connection is opened `default_transaction_read_only = on`.
- Nothing is dropped silently: every source row is either copied or counted under a named skip reason.
- Re-runnable: same input twice → second run reports 0 created.
- Design rulings to implement: one owner per person = the primary assignee; one owner per company = the rep with the most people there, ties to the most recent activity, with the split companies listed; invalid phone numbers kept as text with `valid = false`; people without an assignee stay unassigned; campaign sends, flows, tasks, views and Gmail message copies are **not** copied.

## Owned files

`crates/twenty-copy/**` · `docs/ops/twenty-copy.md`

## Review Focus

1. A person edited in Twenty between two runs: the second run updates the changed fields and does not overwrite a field changed in the new CRM since the first run **unless** `--twenty-wins` is passed (the final switch-over run uses it; rehearsals do not need it).
2. Soft-deleted rows in Twenty (`deletedAt` set) are not copied, and are counted.
3. A note attached to several people, or to a company only.
4. Twenty users who are not sales reps, or reps with no account yet in the portal: their people land unassigned and the report names the email with a count.
5. Time zones: Twenty's dates with no time (follow-up, meeting date + `HH:mm` text) become the right calendar day and instant in Asia/Kolkata.

---

### Task G1: Inventory and mapping document

**Files:** `docs/ops/twenty-copy.md`

- [ ] **Step 1:** Restore the dump into `twenty_rehearsal` (`pg_restore --no-owner`), find the workspace schema, and list the tables and columns that hold: people, companies, phones and emails (Twenty's composite columns), custom person fields, assignee links, notes and note targets, calls, WhatsApp messages, import jobs, email templates, suppressions, workspace members.
- [ ] **Step 2:** Write the mapping table in `docs/ops/twenty-copy.md`: for each target table and column of foundation C2 (and, for Task G5, lane D's `sales_wa_messages`), the source table and column, the transformation, and what is skipped and why. Record row counts per source table (counts only).
- [ ] **Step 3:** List anything in Twenty that has no home in the new CRM as a question for the coordinator. **Commit** the document.

### Task G2: Core copy — reps, lists, companies, people, phones

**Files:** `crates/twenty-copy/src/{main,config,source,target,report}.rs`, `src/steps/{reps,lists,companies,people}.rs`, `crates/twenty-copy/tests/{common,core}.rs`

**Interfaces:**
- Consumes: foundation tables C2; `domain::sales::phone::parse_phone`, `zone_for_country`; `db::sales::people::assign_company` is **not** used (the tool writes `owner_id` directly as `xp_migrator`, then runs one consistency pass: every person's owner equals their company's).
- Produces: `twenty-copy --twenty-url <url> --portal-url <url> --studio <id> --schema <workspace schema> [--dry-run] [--twenty-wins] [--only <step>]`; `struct Report { steps: Vec<StepReport { name, read, created, updated, unchanged, skipped: BTreeMap<String, u64> }>, split_companies: Vec<{ company_twenty_id, owners: Vec<(rep_email, people)> , chosen }>, unmatched_reps: Vec<(email, people)> }`, printed as a table and written to `--report <file.json>`.
  - Reps: Twenty workspace members matched to portal users by email (case-insensitive); no user is created.
  - Lists: one `sales_lists` row per distinct import list name, `source = 'twenty'`.
  - People: all fields of C2; `status` kept as is (the 21 codes match); `lane` from the status table; `list_id` from the import list name; `twenty_id`.
  - Phones: primary and additional numbers through `parse_phone` (default `IN`); failures stored with `valid = false` and `raw`.
- [ ] **Step 1: Failing tests** (`core.rs`, against a tiny fake Twenty schema built by the test from SQL in `tests/common`, with made-up people): `people_companies_and_phones_arrive_with_their_fields`; `a_second_run_creates_nothing`; `an_edit_in_twenty_is_picked_up_on_the_next_run`; `a_field_changed_in_the_portal_survives_a_rerun_and_twenty_wins_overrides_it`; `the_primary_assignee_becomes_the_owner`; `a_company_split_between_reps_goes_to_the_one_with_most_people_and_is_listed`; `a_tie_goes_to_the_most_recent_activity`; `an_unknown_rep_email_leaves_people_unassigned_and_is_reported`; `soft_deleted_rows_are_counted_not_copied`; `a_bad_number_is_kept_as_text`; `dry_run_writes_nothing`.
- [ ] **Step 2: Run** `cargo test -p twenty-copy` — FAIL. **Step 3: Implement** (upserts keyed on `(studio_id, twenty_id)`, batches of 500, one transaction per batch; "changed in the portal" = `updated_at` later than the row's last copy time kept in a small `twenty_copy_state` table the tool creates in its own schema `twenty_copy`). **Step 4: Run** — PASS. **Commit.**

### Task G3: History — notes, remarks, status dates, meetings, calls

**Files:** `src/steps/{notes,calls}.rs`, `tests/history.rs`

**Interfaces:** Produces timeline entries (kind `Note`, original `createdAt` as `at`, author mapped by email where known), `sales_calls` rows for Twenty's Call objects (`provider = 'exotel'`, provider call id, result, times, durations) with a `Call` timeline entry each, retry fields (`tries` from the call-attempt count, `last_try_at`), `last_call_at`, follow-up and meeting fields.

Rulings to implement:
- Each Twenty note becomes one timeline note. A call-note title like `12 Oct 2026 - Invalid no` uses that date and the remark as the text (as `call-note-title.ts` does).
- The person's whole "SDR Remarks" text is also copied once, as a single note dated at the person's creation, headed "Remarks carried over from Twenty". (Some of its lines repeat call notes. Keeping a repeat is better than losing a line.)
- A note linked only to a company is attached to that company's `notes` text, appended with its date.
- A note linked to several people is copied to each.

- [ ] **Step 1: Failing tests:** `notes_keep_their_dates_and_authors`; `a_dated_call_note_title_sets_the_date`; `remarks_are_carried_over_once_and_not_again_on_a_rerun`; `a_note_on_two_people_lands_on_both`; `calls_arrive_with_results_and_a_timeline_entry`; `attempt_counts_become_tries`; `meeting_date_and_hh_mm_become_one_instant_in_ist`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p twenty-copy` — PASS. **Commit.**

### Task G4: Opt-outs, templates and the count check

**Files:** `src/steps/{flags,templates}.rs`, `src/verify.rs`, `tests/verify.rs`

**Interfaces:** Produces `do_not_contact`, `whatsapp_opt_out`, `email_opt_out` / `email_bounced` (from Twenty's suppression object: MANUAL and unsubscribe → opt-out; bounce and complaint → bounced); the old email templates written to a JSON file `--templates-out <file>` in the shape lane E's `PUT /api/sales/email/templates` accepts (the coordinator loads it in Wave 2, so this lane does not depend on lane E's table); `twenty-copy verify`: for each step, source count − counted skips == target count with a `twenty_id`, plus 20 random people compared field by field (ids and field names only in the output), exit code 1 on any mismatch.
- [ ] **Step 1: Failing tests:** `suppressions_become_the_right_flags`; `templates_are_exported_in_the_agreed_shape`; `verify_passes_after_a_clean_copy`; `verify_fails_and_names_the_step_when_a_row_is_missing`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS.
- [ ] **Step 5: Rehearsal on the real dump** (local, this lane's databases only): run the copy, then `verify`, then the copy again. Expected: verify passes; the second run reports 0 created. Put only the count table, the number of split companies and the number of unmatched reps in the report. **Commit.**

### Task G5 (Wave 2, after lanes D and C are merged): messages and recordings

**Files:** `src/steps/{whatsapp,recordings}.rs`, `tests/late.rs`

**Interfaces:** Consumes lane D's `sales_wa_messages` (with `twenty_id`) and the foundation's `sales_attachments` (kind `recording`); the storage crate. Produces copied WhatsApp threads (direction, body, template name, status, time) and, when `--files <folder or bucket>` is given, each call's recording copied to the portal's storage with its attachment row. Without `--files`, recordings are counted as "not copied: no file access".
- [ ] **Step 1: Failing tests:** `whatsapp_messages_arrive_in_order_and_once`; `a_recording_file_becomes_an_attachment_on_its_call`; `without_file_access_recordings_are_counted_not_failed`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS. **Commit.**

### Done when

`cargo test -p twenty-copy` passes; the rehearsal on the real dump verifies and is re-runnable; `docs/ops/twenty-copy.md` holds the mapping and the exact commands for the switch-over day; the report holds counts only.
