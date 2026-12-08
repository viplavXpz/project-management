# Sales CRM — build overview (how the work is split to run in parallel)

> **For agentic workers:** this file is the map. Each lane has its own plan file listed below. Read this file, then the foundation plan's "Contracts" section, then your lane plan. REQUIRED SUB-SKILL for a lane: superpowers:test-driven-development. Steps use checkbox (`- [ ]`) syntax.

**Goal:** build the sales CRM of the design in three waves, with eight lanes working at the same time in the middle wave and no lane waiting on another.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` (approved by the owner 8 Dec 2026). The spec is the authority; a plan that disagrees with it is wrong.

**How parallel work is made safe:** the foundation lays down, before any lane starts, every table, function signature, file and component that two lanes both touch. After that each lane edits **only files it owns**. Shared files are frozen. A lane that needs a shared file changed asks the coordinator; it does not edit it.

---

## Waves

| Wave | What | Who | Depends on |
|---|---|---|---|
| 0 | **Foundation** (`…-01-foundation.md`): sales access, shared tables, shared functions, job runner, live topics, route and page shells, stubs for every cross-lane seam, test fixtures | one agent (Opus), then a quick review | nothing |
| 1 | **Eight lanes, all at once** (below) | one agent per lane (Sonnet unless marked) | Wave 0 merged |
| 2 | **Integration** (`…-10-integration.md`): merge, cross-lane journeys, full suites, 3-lens review, browser QA, one fix round, speed check | coordinator + reviewers | all lanes |
| 3 | **Switch-over** (same file, part B): rehearsal on real data, rep setup, the day | coordinator with the owner | Wave 2 + the owner's items |

## Wave 1 lanes

| Lane | Plan file | Builds (design §) | Worktree | Branch | Test DB port | Browser port offset | Migration file | Model |
|---|---|---|---|---|---|---|---|---|
| A People | `…-02-lane-a-people.md` | People, companies, person page, notes, status, wrap-up card, settings shell (§6, §7.2, §8.2 card) | `../xp-lane-a` | `sales/a-people` | 5601 | 0 | `0056_sales_people.sql` | Sonnet |
| B Day | `…-03-lane-b-day.md` | Today, retry rule, parked, sharing out, leave cover, reminders (§7.1, §7.3, §9.1–9.3) | `../xp-lane-b` | `sales/b-day` | 5602 | 200 | `0057_sales_day.sql` | Opus (the list and top-up rules are the subtle part) |
| C Calling | `…-04-lane-c-calling.md` | Exotel adapter, phone dock, call card, call records, recordings, incoming calls, calling setup (§8.1, §8.3, §8.7) | `../xp-lane-c` | `sales/c-calling` | 5603 | 400 | `0058_sales_calling.sql` | Opus |
| D WhatsApp and Inbox | `…-05-lane-d-whatsapp-inbox.md` | WhatsApp threads, templates, the shared-number webhook, Inbox (§8.4, §8.6) | `../xp-lane-d` | `sales/d-whatsapp` | 5604 | 600 | `0059_sales_whatsapp.sql` | Sonnet |
| E Google | `…-06-lane-e-google.md` | Connect Google, email threads and templates, brochure, meetings with Meet (§8.5, §8.8) | `../xp-lane-e` | `sales/e-google` | 5605 | 800 | `0060_sales_google.sql` | Opus |
| F Imports | `…-07-lane-f-imports.md` | Spreadsheet and Apollo import, review queue, undo, list priority (§10.2, §10.3) | `../xp-lane-f` | `sales/f-imports` | 5606 | 1000 | `0061_sales_imports.sql` | Sonnet |
| G Copy from Twenty | `…-08-lane-g-twenty-copy.md` | The repeatable copy tool and its count report (§10.1) | `../xp-lane-g` | `sales/g-twenty` | 5607 | none (no web) | none | Sonnet |
| H Lead | `…-09-lane-h-lead.md` | Team board, numbers, CSV export, the path to onboarding and the portal client (§9.4, §9.5, §11) | `../xp-lane-h` | `sales/h-lead` | 5608 | 1200 | `0062_sales_lead.sql` | Sonnet |

- **All eight can start the moment Wave 0 is merged.** None reads another lane's code. Where a lane needs something another lane builds, it calls a stub the foundation already laid, with a fixed signature and a sensible default.
- **If the machine struggles** with eight Rust builds at once, run A–D first (the daily calling loop), then E–H. Nothing else changes.
- Lane G fills two tables other lanes create (WhatsApp messages from D, recordings from C). Those two steps are its last tasks and run in Wave 2, after D and C are merged. Everything else in G runs in Wave 1.

## Branches and merging

- Integration branch: `sales-crm`, cut from `main`. The foundation is committed there.
- Each lane works on its own branch in its own worktree, cut from `sales-crm` after Wave 0.
- Lanes rebase on `sales-crm` only when the coordinator says a shared file changed.
- **Nothing is pushed and nothing is merged into `main` without the owner's word** (standing rule).
- Merge order in Wave 2: A, B, D, C, E, F, H, G. After each merge: regenerate the API contract (below) and run the Rust suite.

## Rules every lane follows

1. **Own files only.** Each lane plan lists the files and folders it owns. Everything else is read-only. The frozen shared files are listed in the foundation plan.
2. **One migration file per lane**, with the number in the table above. A lane never edits another migration. If a lane needs a column on a shared table, it asks the coordinator, who adds a migration numbered 0063 or higher on `sales-crm`.
2a. **No lane edits a `Cargo.toml`, `Cargo.lock`, `crates/api/src/config.rs`, `deploy/.env.example` or the compose file.** The foundation added the crates lanes need. A lane that needs another crate or a new environment variable says so in its report; the coordinator adds it.
3. **Generated contract files** (`web/src/lib/api/openapi.json`, `web/src/lib/api/schema.d.ts`): a lane regenerates them with `npm run gen:api` for its own use and may commit them. On a merge conflict in these two files the coordinator **always regenerates, never hand-merges**. `committed_contract_matches_the_server` is expected to fail on a lane branch until then; lanes do not "fix" it.
4. **Route lists in tests.** Each lane adds its routes to its own list file `crates/api/tests/it/sales/routes_<lane>.rs` (created empty by the foundation). `openapi_lists_all_routes` reads those lists. A lane never edits the main list in `openapi.rs`.
5. **No live provider calls.** Exotel, Meta, Google and Apollo are always the fake in tests. Real keys are never read by an agent; `deploy/.env` is never opened.
6. **Permissions:** a handler takes the `SalesUser` extractor and checks a sales capability through `domain::can`. Anything the caller may not see answers `404`, never `403`.
7. **Every write that changes what a rep sees** adds a timeline entry where the design says so, and sends a live hint (foundation helpers). The actions listed under "Audit events" in the foundation plan also write an audit event.
8. **Tests first.** Unit tests and the lane's own API integration module are written first and run by the lane. Playwright specs are **written** by the lane and run only in Wave 2 (approved test policy of 30 Nov). A spec that needs another lane's screen is tagged `@integration` in its title.
9. **Never `git stash`** (shared across worktrees). Never restart Docker Desktop, never prune, never touch `xperienz-*` (non-demo), `twenty-*` or `slack-*` containers. Stop only your own processes.
10. **Wording:** plain words, the portal's style. Sentence case. No jargon on screen.
11. **Speed budget** (design §14): list endpoints are paged and filtered in SQL with an index for every filter; no endpoint loads a whole table; no screen polls on a timer.
12. **Report back** with: what was built, test commands and their real output, every deviation from the plan as `Ruling: <what> — <why> — <cost if wrong>`, and any question that needs the owner.

## Test setup per lane

```
powershell -File scripts/test-db.ps1 -Port <lane port>     # prints DATABASE_URL etc.; export them in the same shell
cargo test -p domain sales::                                # unit tests
cargo test -p api --test it sales::<lane module>            # the lane's API tests
cd web; npx vitest run src/lib/sales/<lane folder>          # web unit tests
```
If Docker is not usable on the day, the coordinator creates a **new** local Postgres 18 data folder per lane (`initdb` into a new folder; nothing existing is deleted or cleaned) and gives the lane its port.

## What the owner can start now, in parallel (design §15)

None of these blocks Wave 0 or Wave 1, which use fakes. They are needed for Wave 2's real-provider checks and for Wave 3.

1. Exotel API details and number into `deploy/.env` (variable names in the calling lane plan).
2. Google Cloud project set to "Internal", Gmail and Calendar access added, redirect address added (exact steps in the Google lane plan).
3. Apollo API key into `deploy/.env`.
4. A fresh Twenty database backup and read access to its file storage.
5. `intro` and `cgi_call_followup` approved on the WhatsApp number.
6. The list of reps: emails, time zones, who is the sales lead.

## Done means

- Every lane's own tests pass, then in Wave 2 the full Rust suite, the full web unit suite and the full Playwright suite pass on `sales-crm`.
- The cross-lane journeys in the integration plan pass in a real browser.
- The speed numbers of design §14 are met on a database seeded with 100,000 people.
- The existing portal's suites still pass unchanged: the sales area broke nothing on the studio side.
