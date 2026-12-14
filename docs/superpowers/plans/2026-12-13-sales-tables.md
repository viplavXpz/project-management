# Sales tables: implementation plan

> **For agentic workers:** this plan is built the way the owner asked on 12 and 13 Dec 2026: parallel lanes, no reviewer per task, tests written with the code but **not run until the end**, then parallel reviews by area, one fix wave, one test pass. Steps use checkboxes for tracking.

**Goal:** People, Companies and Today become real tables: a filter for each kind of column, sort, a choice of columns, named views, editing in a cell, changing several rows at once, and scrolling that stays fast at 50,000 leads.

**Architecture:** TanStack Table v9 (Svelte 5) holds the table's state and TanStack Virtual draws only the rows on screen. The server filters, sorts, counts and pages, under the caller's own row rules. Editing goes through the endpoints the lead's page already uses, so the table can do nothing the page cannot.

**Tech stack:** Rust/Axum, sqlx, Postgres 18 with row-level security; SvelteKit 3, Svelte 5, `@tanstack/svelte-table` 9.x, `@tanstack/svelte-virtual`.

**Spec:** `docs/superpowers/specs/2026-12-13-sales-tables-design.md` (binding where this plan is silent or wrong).

## Global constraints

- Branch `claude/ui-redesign-99753c`, same worktree. No push, pull request, merge or deploy. Commit only at the owner's word; until then work stays in the working folder, lane by lane, with no two lanes editing the same file.
- Never start, stop or quit Docker Desktop or any container. Never `git stash`. No live provider (Google, Exotel, Meta, Apollo). Agents never read `deploy/.env`.
- Helpers run on Sonnet (the owner, 12 Dec).
- **Do not run tests while building** (the owner, 13 Dec). Write each test beside its code. Type-check a file you touched only if you cannot otherwise tell it compiles. Everything owed is listed in `E:/Xplorazzi/project-management-cgi/ux-review/local-demo/TEST-BEFORE-COMMIT.md`; add a row for every test you write.
- The owner's copy is running from this worktree (API 8080, web 5173, database 5642). Web edits reach it by hot reload; that is wanted. **Rust and migration changes need the API restarted: do not restart it yourself, tell the controlling session.** Never reseed or wipe database 5642.
- Migration 0092 only adds things. The previous web version must keep working against the new API: every old query parameter and response field stays.
- Nobody sees more than today: every filter, sort, count, export and bulk change runs in the caller's row-rule context. A rep's Owner and Booked-by columns do not exist (as today, only for `sales.see_all`).
- Plain words in every label and message; no jargon. "Stage", not "lane". Dates as "Mon 14 Dec".
- Phones (under 768 px) keep the two-line rows; no column choice, no cell editing, no grid.
- Accessibility: every control by keyboard; `aria-sort`, `aria-rowcount`, `aria-rowindex`; counts and "N filters on" announced; a greyed control shows its reason as visible text.
- Table pages are centred with a 1,600 px limit; other pages keep 1,120 px.

## Review focus (cases the tests must cover)

1. **Paging under a sort with equal values** (Status, Owner, empty dates): no row repeated or skipped across pages. The cursor is always (sort value, id), nulls last.
2. **A filter or bulk change reaching another rep's leads:** a rep filtering, sorting, counting, exporting or bulk-editing gets only their own; ids of others in a bulk request are left out and counted, never changed.
3. **Status rules through a cell and through bulk:** a status that needs a date or a reason is refused without it (422 with the same code as the lead's page); "Discovery call done" still hands the company over.
4. **Undo:** a cell undo and a bulk undo restore the exact values before (including an empty follow-up date), write history, and refuse after the row changed again.
5. **A saved view naming a column that no longer exists, or a filter value that is gone** (a deleted status, a rep who left): the view opens, the unknown parts are dropped and said so.

## Lanes

Lane A and Lane B run first, in parallel (A owns `crates/**` and the generated API types; B owns `web/src/lib/ui/table/**` and the dev kit page). Lanes C, D and E follow in parallel once A's contract (A1) is written down and B's `DataTable` exists; each owns its own page folder.

### Lane A: server

**Files:** create `crates/db/migrations/0092_sales_tables.sql`, `crates/domain/src/sales/table/{mod,columns,filter,sort,view}.rs`, `crates/db/src/sales/table/{mod,query,views,bulk}.rs`, `crates/api/src/routes/sales/{tables,views,bulk}.rs`, tests under `crates/*/tests/it/sales/`. Modify `crates/db/src/sales/crm/list.rs`, `crates/api/src/routes/sales/{people,day}.rs`, `crates/db/tests/it/upgrade_order.rs` (add `&[92]`), `web/src/lib/api/{openapi.json,schema.d.ts}` (generated).

- [ ] **A1 The contract, written first** into `docs/superpowers/plans/2026-12-13-sales-tables-contract.md`, so the web lanes can start: the column ids of each table with their kind, whether sortable, filterable, editable and who sees them; the `sort` and `f` query grammar; the response shape (`items`, `next_cursor`, `total`, `matching`); the view document; the bulk request and answer. Column ids are snake_case and stable (`name`, `company`, `job_title`, `status`, `stage`, `follow_up`, `last_note`, `tries`, `last_activity`, `last_call`, `owner`, `booked_by`, `country`, `their_time`, `main_number`, `email`, `list`, `source`, `added_on`, `parked`, `do_not_contact`, `no_whatsapp`, `no_email`, `linkedin`, `location`, `time_zone`; companies: `name`, `people`, `open_leads`, `owner`, `country`, `segment`, `website`, `location`, `last_activity`, `added_on`; today adds `why_now`).
- [ ] **A2 Domain:** `ColumnKind { Text, Choice, Date, Number, YesNo }`; `Condition` per kind (text: contains, not_contains, empty, not_empty; choice: any_of, none_of, empty; date: today, late, next_7, last_7, last_30, before, after, between, empty; number: eq, gte, lte, between; yes_no: yes, no); `parse_filters(&[String]) -> Result<Vec<Filter>, FilterError>` (at most 12 filters, 50 values each, text at most 80 characters, unknown column or condition is a 422 `invalid_filter`); `parse_sort(&str) -> Result<Sort, SortError>`. Unit tests for every kind and every refusal.
- [ ] **A3 Queries:** `people_page(conn, &TableQuery) -> Page<PersonRow>` and `companies_page`, built on today's list queries with the filters and sort pushed into SQL and a keyset cursor on (sort value, id), nulls last. `counts(conn, &filters) -> (total, matching)`. `last_note` and `last_call` come from one lateral join each, never one query per row. `today` takes `f` and applies it inside each section without changing section or order. Tests: each condition, each sort both ways, paging with equal values (Review focus 1), a rep's rows only (Review focus 2), the old parameters still answering as before.
- [ ] **A4 Views:** tables `app.sales_views` and `app.sales_view_last` with row rules; `GET /api/sales/views?table=`, `POST`, `PATCH /{id}`, `DELETE /{id}`, `PUT /api/sales/views/last`; sharing with the team and the team's starting view need `sales.settings`. A view document is checked on write and cleaned on read (Review focus 5). At most 30 views per person per table; names 1 to 60 characters, unique per owner and table.
- [ ] **A5 Bulk:** `POST /api/sales/people/bulk` with `{ ids | all_matching: { filters, q }, change: status | follow_up | owner | list }`, at most 1,000 rows, one transaction, each row through the same functions the single edits use (status rules, the company move), answering `{ changed, left_out: [{ reason, count }], undo_id }`; `POST /api/sales/people/bulk/{id}/undo` within 24 hours and only while no changed row has changed again. Table `app.sales_bulk_edits` (purged after a day by the existing hourly purge). Audit entry per bulk action. Tests: Review focus 2, 3 and 4.
- [ ] **A6 Export:** `GET /api/sales/people/export` and `/companies/export`: CSV of the matching rows and the asked columns, formulas neutralised with the existing helper, at most 50,000 rows, audited.
- [ ] **A7 Indexes** in 0092 for the sort columns that lack one (decide from the query text; list them in the lane report), then `npm run gen:api` text regenerated by hand-off to the end (do not run; note it in the test list).

### Lane B: the table component

**Files:** create `web/src/lib/ui/table/{DataTable.svelte,HeadCell.svelte,ColumnMenu.svelte,ColumnsPanel.svelte,FilterBar.svelte,FilterEditor.svelte,ViewSwitcher.svelte,BulkBar.svelte,rows.svelte.ts,view.ts,columns.ts,keys.ts}`, `web/src/lib/ui/table/edit/{selection.svelte.ts,CellEditor.svelte,TextCell.svelte,ChoiceCell.svelte,DateCell.svelte,SwitchCell.svelte,saves.svelte.ts}`, tests beside each `.ts`. Modify `web/package.json` (add the two TanStack packages), `web/src/routes/(app)/dev/ui-kit/+page.svelte` (a sample table), `web/src/routes/(app)/+layout.svelte` (the 1,600 px width for a page that asks for it).

- [ ] **B1 `columns.ts` and `view.ts`:** `ColumnDef { id, label, kind, sortable, filterable, editable, width, minWidth, alwaysShown, cell }`; `View { name, columns: [{ id, width }], sort, filters }`; `toAddress(view)` / `fromAddress(params)`; `merge(builtIn, saved, address)`; `clean(view, columns)` dropping what is unknown and returning what it dropped. Unit tests for each, including Review focus 5.
- [ ] **B2 `rows.svelte.ts`:** pages of 100 fetched as the person nears the end; a newer answer never replaced by an older one; a failed page keeps what is shown and offers "Try again"; `refresh()` re-reads the pages on screen (for live updates); `patch(id, fields)` for a saved cell. Unit tests with a fake fetch.
- [ ] **B3 `DataTable.svelte`:** TanStack Table in manual sort and filter mode; column visibility, order and sizing from the view; TanStack Virtual for rows at a fixed row height (44 px); a sticky heading row and a sticky Name column; the tick column; `aria-*` as in the constraints; an empty state with "Clear filters"; a loading and an error row. Under 768 px it renders the `phoneRow` snippet for each row and no grid.
- [ ] **B4 Headings and columns:** click sorts (up, down, off); the heading menu (Sort, Filter by this column, Hide column); resize by dragging the edge and by keyboard (the menu's "Wider" and "Narrower"); reorder by dragging and from `ColumnsPanel` with Move up and Move down buttons.
- [ ] **B5 Filters:** `FilterBar` (chips, each removable, "Clear filters", "312 of 4,712" announced) and `FilterEditor` (choose a column, then the editor for its kind; a choice lists its values with a search above 12).
- [ ] **B6 Views:** `ViewSwitcher` (own views, then the team's; "changed" with Save and Discard; Save as new view; Rename; Delete; "Share with the team" and "Team starts here" for those allowed).
- [ ] **B7 Editing:** cell selection and the keyboard (arrows move; Enter, F2, double click or typing edit; Enter saves and moves down, Tab right, Escape cancels); editors by kind; `saves.svelte.ts` (shown at once, put back on refusal with the server's sentence, a toast with Undo); a column may give its own editor (`editor` snippet) for Status, Owner, Company and Numbers.
- [ ] **B8 `BulkBar`:** "N selected", "Select all 312 matching", Edit (Status, Follow-up, Owner, List) and the confirmation; it never changes position when the count changes.

### Lane C: People

**Files:** `web/src/routes/(app)/sales/people/{+page.svelte,+page.server.ts}`, create `web/src/lib/sales/people/table/{columns.ts,StatusCell.svelte,OwnerCell.svelte,CompanyCell.svelte,NumbersCell.svelte,PhoneRow.svelte}`; delete `PeopleList.svelte` and its filter helpers once nothing imports them. Tests: `web/tests/e2e/sales-people-table.spec.ts`.

- [ ] Columns from the contract; the Status cell uses `status-picker.ts` and asks for the date or reason in its own picker; the Owner cell says what moves and uses the existing move; Company searches and can make a new company; Numbers opens the panel (add, remove, main).
- [ ] The old address parameters (`?status=`, `?lane=`, `?country=`, `?owner_id=`, `?follow_up=`, `?list_id=`, `?unassigned=`, `?parked=`) open as the matching filters, so old links and Find keep working.
- [ ] "Add person" and the WhatsApp button's reason shown as visible text (the audit's open point).

### Lane D: Companies

**Files:** `web/src/routes/(app)/sales/companies/{+page.svelte,+page.server.ts}`, create `web/src/lib/sales/companies/table/columns.ts`. Tests: `web/tests/e2e/sales-companies-table.spec.ts`.

- [ ] Columns from the contract; Owner moves the company and says how many people; "Rename company…" becomes editing the Name cell (the menu item stays).

### Lane E: Today

**Files:** `web/src/routes/(app)/sales/today/{+page.svelte,+page.server.ts}`, `web/src/lib/sales/day/TodayQueue.svelte` (becomes the sectioned table), `web/src/lib/sales/day/calling-queue.ts` only if the row shape changes. Tests: `web/tests/e2e/sales-today-table.spec.ts`.

- [ ] One table with the section headings as group rows in today's order; no sort control; the Call button column always shown and last; filters and columns as People; a row edited stays in place marked "updated" until Today is next read.
- [ ] The calling layout's queue (`QueueColumn`) keeps reading Today unfiltered: a rep's filter on the Today page must not change who "Save and next" goes to. Say so under the filter bar when a filter is on ("Save and next still follows the whole list").

## After the lanes

- [ ] **Reviews in parallel, by area** (server and row rules; the table component and accessibility; People and Companies; Today and the calling layout), each against the spec and the Review focus list. Findings into one fix wave.
- [ ] **One test pass** (the controlling session starts it at the owner's word): `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace`, `npm run gen:api` (no diff), `npm run check`, `npx vitest run`, the browser suite once on a separate test copy, `scripts/ci-secret-scan.ps1`, and every row of `TEST-BEFORE-COMMIT.md`.
- [ ] **Report** in the plan's workspace: what was built per lane, each ruling with its cost if wrong, what a person will notice, what could not be checked, and screenshots of People, Companies and Today at 1,366, 1,920 and 390 wide with a filter on, a cell being edited, the Columns panel, the view switcher and a bulk edit.
