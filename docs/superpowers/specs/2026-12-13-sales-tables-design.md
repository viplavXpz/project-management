# Sales tables: People, Companies and Today as real tables

13 Dec 2026. Part of the UI redesign release (the owner: hold the redesign until the tables are in).

## Why

People, Companies and Today are simple lists: a fixed set of columns, sorted by name only, 50 rows at a time behind "Show more", with a few fixed filters. The team will keep thousands of leads here (4,700 to copy in, built for 50,000). A sales lead needs to slice them ("Dubai leads nobody has called in two weeks"), and a rep needs to see the columns that matter to them. The owner asked for tables with a filter for each kind of column, a choice of columns, sorting, and scrolling that stays fast on huge lists.

## What the owner decided

- People, Companies and Today become tables with filters.
- **Each person chooses their own columns, sort and filters, and it is remembered for them. The sales lead sets the default a person starts from, and anyone can go back to it.**
- **Today keeps its sections and its order** (the order is what tells a rep who to call next). It gains the same columns, column choice and filters; no free sorting.
- Every page is centred on a wide window.
- This ships with the redesign, as one release.
- **Cells are edited in place, every field, not only the plain ones** (the owner, 13 Dec: the sales part is not in use yet, so do not hold back for existing habits). Changing Status in a cell asks for whatever that status needs (a date, a reason) in the cell's own picker. Changing Owner in a cell moves the whole company and says so first.
- **Several ticked rows can be changed at once** for the common fields.
- **Several named views per person**, and views the sales lead shares with the team.
- **No grouping for now** (neither group headings nor count chips).

## Goals

- Any column can be sorted (People, Companies) and filtered in the way that suits its kind.
- 50,000 leads scroll smoothly; the first screen appears as fast as today.
- A rep still sees only their own leads; a filter or sort can never show more than the list shows today.
- A view (columns, order, widths, sort, filters) follows the person to another computer.
- A filtered view can be sent to a colleague as a link.

## Not in this release

- Grouping by any column, count chips, or totals rows (Today's sections are the only groups). The owner: skip for now.
- Tables on the studio side (Projects, Settings > People). The table component is built so they can move to it later.

## Would make it a failure

- A slower first screen than today, or a table that stutters at 5,000 rows.
- A filter that quietly leaves out people (the count must always say "312 of 4,712").
- A rep seeing a colleague's lead through a filter, a sort or a count.
- A phone getting a sideways-scrolling grid in place of today's readable rows.

## Approaches considered

1. **TanStack Table with TanStack Virtual, the server doing the filtering and sorting (chosen).** TanStack Table v9 has a real Svelte 5 version. It keeps the table's state (which columns, their order and width, the sort, the filters) and draws nothing itself, so the table keeps this app's look and its keyboard and screen-reader rules. TanStack Virtual draws only the rows on screen. The server filters, sorts and pages, because the rows a person may see are decided in the database.
2. **Extend the app's own List.** No new library, but column order, widths, visibility, sort state and virtual scrolling would all be written and maintained here. More work for a worse result.
3. **AG Grid.** The most features out of the box, but about a megabyte of code, its own look that fights the app's theme and accessibility rules, and the mode needed for server-side data is in the paid edition.

## The design

### What a person sees

```
People                                             4,712 people      [ Add person ]
[ Search name, company, email, number ]  [ Filters 2 ]  [ Columns ]  [ ... ]
 Country: India, UAE  x     Follow-up: late  x      Clear filters   312 of 4,712
+---+------------------+-----------------+-----------+-----------+--------+-------+
| ☐ | Name           ↑ | Company         | Status    | Follow-up | Owner  | Tries |
+---+------------------+-----------------+-----------+-----------+--------+-------+
| ☐ | Anita Rao        | Brightleaf      | Call back | 2 days late | Ravi | 2 of 5 |
| ☐ | Arjun Das        | Lumen Audio     | New lead  |           | Ravi   |       |
```

- **Toolbar:** the search box (as today), a **Filters** button with the number of filters on, a **Columns** button, and a "…" menu with "Save as the team's default" (sales lead), "Back to the team's default", and "Download these rows (CSV)".
- **Filters** show as chips under the toolbar, each removable, with "Clear filters" and the count "312 of 4,712". Adding one: choose a column, then its condition.
- **A column heading:** click sorts (up, down, off). Its small menu offers Sort, "Filter by this column", "Hide column". Drag a heading's edge to resize; drag the heading to reorder (also possible from the Columns list, by keyboard).
- **Columns** opens a list of every column with a tick each and a handle to reorder. Name always stays, first, and stays in view when scrolling sideways.
- **Rows:** the name opens the lead, as today. The tick column and the "Move to…" bar stay. Scrolling loads more rows by itself; there is no "Show more".
- **On a phone (under 768 px):** today's two-line rows, with the same search and filters in a sheet. No column choice and no sideways grid.

### Filters by kind of column

| Kind | Columns | Conditions |
|---|---|---|
| Text | Name, Company, Job title, Email, Location, Last note | contains, does not contain, is empty, is not empty |
| Choice | Status, Stage, Owner, Booked by, List, Country, Source | is any of (tick several), is none of, is empty |
| Date | Follow-up, Last activity, Last call, Added on, Parked on | today, late, next 7 days, last 7 / 30 days, before, after, between, is empty |
| Number | Tries, People (companies), Open leads (companies) | equals, at least, at most, between |
| Yes / no | Do not contact, Parked, Has email, Has number | yes, no |

Country becomes a "tick several" choice with every country in use and "No country".

### Columns

- **People:** Name, Company, Job title, Status, Stage, Follow-up, Last note, Tries, Last activity, Last call, Owner and Booked by (only for those who see the whole team), Country, Their time now, Main number, Email, List, Source, Added on, Parked, Do not contact. Default: Name, Company, Job title, Status, Follow-up, Last note, Owner.
- **Companies:** Name, People, Open leads, Owner, Country, Segment, Website, Location, Last activity, Added on. Default: Name, People, Open leads, Owner, Country.
- **Today:** the People columns plus Why now ("2 days late", "try 3 of 5"), under the section headings Follow-ups due, Timed call-backs, Retries, Fresh, Done today. Default: Name, Company, Job title, Why now, Last note, Their time, and the Call button, which is always there.

### Views

- A view is a named set of columns, their order and widths, the sort and the filters. Each table starts with one view, "All people" ("All companies", "Today").
- A switcher above the table lists the person's own views, then the team's. Changing anything marks the view "changed" with **Save** and **Discard**; "Save as new view" asks for a name. A view can be renamed and deleted by its owner. The table opens on the view the person used last.
- The sales lead (the sales settings right) can **share a view with the team** and choose which team view a new person starts on. Everyone can use a team view and change it for the moment; only the sales lead can save over it. Anyone can "Save as new view" from it.
- Today has views too (columns and filters only; its order is fixed).
- The address carries the sort and filters (`?sort=follow_up:asc&f=country:in:IN,AE`), so a link opens the same rows for a colleague, limited to what that colleague may see. A link's filters win over the saved ones for that visit and are not saved until the person changes something.

### Editing in a cell

- **How it feels:** like a spreadsheet. A click selects a cell; Enter, F2, a double click or starting to type edits it; Enter saves and moves down, Tab saves and moves right, Escape cancels. The name is still a link that opens the lead (and the row has an "open" button), so nothing has to be learnt to reach the lead's page.
- **What can be edited:** every field a person can change on the lead's page today: Name, Company, Job title, Email, Numbers, LinkedIn, Location, Country, Time zone, Status, Follow-up (date and time), Owner, List, Do not contact, No WhatsApp, No email. Companies: Name, Website, Location, Country, Segment, Owner. Values the tool works out are shown and not edited: Tries, Last activity, Last call, Last note, Their time, Why now, Added on, Parked on, Source, the counts on a company.
- **Editors by kind:** text in the cell; a date picker (with a time for Follow-up); a picker for a choice; a switch for yes/no; Company is a search that can also make a new company; Numbers opens a small panel with every number (add, remove, choose the main one).
- **Status:** the cell's picker lists the statuses. When the chosen one needs more (a follow-up date, a closing reason, a meeting time), the picker asks for it there and saves both together. A change of stage shows the same one-line confirmation as today. The rules are the server's own, the same ones the lead's page uses, so the table cannot do what the page cannot.
- **Owner:** the picker lists the reps. Before saving it says what moves: "Moves 4 people at Brightleaf to Rina". It uses the existing move, so a lead's owner still always matches the company's.
- **Saving:** one field at a time, shown at once, put back with a plain sentence if the server refuses. Every save writes the same history entry as the lead's page does. A toast names it with **Undo** for a few seconds ("Status: Call back · Undo"). Undo is a second, opposite save, so the history shows both.
- **Who may edit:** exactly as on the lead's page. A rep edits their own leads; Owner needs the right to move leads; a preview edits nothing.
- **Today:** the same editing. A row whose status or date changes stays where it is, marked "updated", until Today is next read, so the list does not jump under the rep.

### Changing several rows at once

- Tick rows (or "Select all 312 matching"), then **Edit**: Status, Follow-up date, Owner or List, with the same pickers and the same extra questions as a cell.
- A confirmation names the count and the change ("Change the status of 37 people to Not interested?"); for Owner it names the companies that move with them.
- One action changes at most 1,000 rows; above that it asks to narrow the filter first. It all saves or none of it does, and one **Undo** puts every row back.
- Rows the person may not edit are left out and counted ("3 of 40 are not yours and were left as they are").
- "Move to…" becomes the Owner choice of this Edit.

### Server

- `GET /api/sales/people` and `/api/sales/companies` take `sort` (one column and a direction, from a fixed list) and `f` (repeated: column, condition, values, each checked against the column's kind). The old parameters keep working, so the previous web version still runs. Paging stays by cursor, on the sort column and then the id, 100 rows a page.
- Each answers `total` (rows the person may see) and `matching` (rows after filters), counted under the same row rules.
- `GET /api/sales/today` takes the same `f` filters; its sections and order do not change.
- Views: `GET /api/sales/views?table=…` (own and team views), `POST`, `PATCH /{id}`, `DELETE /{id}`, `PUT /api/sales/views/last` (the view last used). Sharing with the team and choosing the team's starting view need the sales settings right. A view is a small checked JSON document; unknown columns are dropped on read, so a later change of columns cannot break a saved view.
- Editing uses the existing endpoints for a person and a company (`PATCH /api/sales/people/{id}`, the status change, the move); each already checks rights and writes history. New: `POST /api/sales/people/bulk` (ids or "all matching these filters", one change, at most 1,000, one transaction, answers what changed and what was left out) and `POST /api/sales/people/bulk/{id}/undo`.
- `GET /api/sales/people/export` (CSV of the matching rows, the person's own columns, formulas neutralised as the existing exports do), audited.
- Migration 0092, only adding things: table `app.sales_views` (studio, owner or none for a team view, table name, view name, view, position, updated at) and `app.sales_view_last` (person, table, view) with row rules (a person reads and writes their own; team views are read by all in sales and written with the sales settings right), `app.sales_bulk_edits` (who, when, what changed, the values before, for Undo; purged after a day), and indexes for the sortable columns that lack one. Every filter and sort is added to the existing queries, which already run under the caller's row rules.

### Web

- `web/src/lib/ui/table/`: `DataTable.svelte` (TanStack Table state, virtual rows, sticky heading and Name column, keyboard: arrows move, Enter opens, Space ticks), `ColumnMenu`, `ColumnsPanel`, `FilterBar`, `FilterEditor` (one editor per kind), `view.ts` (the view document, its address form, merging saved, default and address), `rows.svelte.ts` (pages fetched as the person scrolls; a newer answer never replaced by an older one; live updates refresh what is on screen).
- People, Companies and Today pages use it; `PeopleList` and its fixed filter row go.
- `ui/table/edit/`: the cell selection and keyboard, one editor per kind, the save-and-undo store. Status and Owner reuse the lead page's own pickers and rules (`status-picker.ts`, `MoveDialog`), not copies.
- `ViewSwitcher`, `BulkEdit`.
- Table semantics for screen readers (`aria-rowcount`, `aria-rowindex`, `aria-sort`); the count and "N filters on" are announced; every control reachable by keyboard; headings menu and drag both have keyboard equivalents.
- **Width:** table pages are centred like every page, with a wider limit (1,600 px against 1,120 px) so more columns fit before sideways scrolling. *(My proposal; say if they should keep 1,120.)*

### Country filter (the reported fault)

The filter matches correctly on the server and in a new browser test, and the live data shows no wrong countries (13 India, 3 UAE, 3 with none; counts only). What the tester saw is not known yet. Two things the new filter fixes either way: it offers "No country" (three live leads cannot be found by country today), and it allows several countries at once.

## Left to the builder

File layout inside `ui/table/`, the exact SQL for each condition, index choice after reading the query plans, debounce timings, the shape of the view document.

## Risks

- Editing every field in a table makes mass mistakes easy. The guards are the server's existing rules, the named confirmation on bulk changes, the 1,000-row limit and Undo. There is no approval step.
- A rep can now push a late follow-up date in one keystroke. The numbers already count that as "not late"; a reviewer flagged it. Not solved here.

- TanStack Virtual's Svelte version is older in style than the Table's and needs a small bridge to Svelte 5; its own documents show how. If it misbehaves, a fixed-row-height virtual list written here is a small fallback.
- Sorting by a column with many equal values (Status) needs the id as tie-break in every cursor, or rows repeat or vanish between pages. Pinned by tests.
- "Last note" and "Last call" come from other tables; sorting or filtering on them must not turn into one query per row.
