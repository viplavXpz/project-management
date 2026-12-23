# Sales tables: the contract (task A1)

## Amendments (13 Dec, the controlling session — these override the sections and rulings they name)

- **R1 accepted with a condition on Company (sections 1 and 9).** After a company change a lead's owner always equals the company's owner:
  - a rep may choose only a company they own, or make a new one (which they then own); another rep's company is refused as on create today;
  - someone with `sales.see_all` choosing a company owned by another rep moves the lead to that owner in the same save; the picker says so before saving ("Arjun moves to Rina, who owns Lumen Audio"); the PATCH answer carries the new `owner_id`/`owner_name` so the row updates;
  - a company left with no people stays (nothing is deleted);
  - history: one entry "Company changed from X to Y" (plus the owner change where there is one).
  Section 9 adds the sentence "Arjun moves to Rina, who owns Lumen Audio" (shown before saving) and the refusal for another rep's company in plain words.
- **R2 accepted as written** (`GET /api/sales/people/choices`: only values in the caller's own rows).
- **R16 changed (section 8):** the CSV export needs `sales.see_all`. A rep gets Not found from the export endpoints, and the "Download these rows (CSV)" menu item is not drawn for them.
- **R5 changed (section 3):** `total` and `matching` are computed only when no `cursor` is given (the first page of a query); later pages answer them as `null`. The web keeps the first page's numbers until the sort, filters or search change, or on a live refresh.


13 Dec 2026. The interface the server lane builds and the three web lanes (People, Companies, Today) and the table component build against. Spec: `2026-12-13-sales-tables-design.md`. Plan: `2026-12-13-sales-tables.md`. Where this file and the plan differ, this file wins for the interface; every choice the spec left open is listed under **Rulings** at the end.

Conventions used everywhere below:

- All paths need a signed-in sales user (`SalesUser`). Every read and write runs in the caller's row-rule context: a rep sees and changes only their own leads. "See all" means the right `sales.see_all`; "settings" means `sales.settings`; "assign" means `sales.assign`.
- Error body, as today's `Fail::Coded`: `{ "error": "<code>", "code": "<code>", "message": "<plain words>" }`. `message` is new but additive; old codes keep their bodies. The web shows `message` when present, else the sentence in section 9.
- Dates are `YYYY-MM-DD`, times `HH:MM`, moments RFC 3339 UTC. "Today" for a filter is the caller's own today (their `day.rep` time zone), as the old `follow_up` parameter used.
- Every new response field is optional: a client that ignores it keeps working, and a client must tolerate it missing (an older server).
- Every old query parameter and response field stays (the previous web version runs against the new API).

---

## 1. Columns

Column ids are snake_case and stable. Kinds: `text`, `choice`, `date`, `number`, `yes_no`.
"Field" is the JSON field of the row that carries the value. "Edit" names the existing endpoint and body field; "(new field)" marks an additive field on an existing endpoint (see Rulings R1). A save of a person through `PATCH /api/sales/people/{id}` always sends `updated_at` (the row's, see below); `409 stale` means refetch the person (`GET /api/sales/people/{id}`) and tell the person plainly.

### 1.1 People (`table=people`)

Default columns, in order: `name`, `company`, `job_title`, `status`, `follow_up`, `last_note`, `owner` (the last only for see-all). `name` is always shown, always first, never hidden.

| id | Label | Kind | Sort | Filter | Row field(s) | Edit through | Seen by |
|---|---|---|---|---|---|---|---|
| `name` | Name | text | yes | yes | `name` | `PATCH /api/sales/people/{id}` `{name}` | all |
| `company` | Company | text | yes | yes | `company_id`, `company_name` | `PATCH /api/sales/people/{id}` `{company_id}` or `{company_name}` (a name finds the caller's own company of that name, else makes one; as `POST /api/sales/people` does) (new fields). `company_id: null` removes the company | all |
| `job_title` | Job title | text | yes | yes | `job_title` | `PATCH ...` `{job_title}` (empty text clears) | all |
| `status` | Status | choice | yes | yes | `status` (key), `status_code`, `status_label`, `lane` | `POST /api/sales/people/{id}/status` `{code, follow_up_on?, follow_up_time?, meeting_at?, meeting_remarks?, lost_reason?}` (body unchanged) | all |
| `stage` | Stage | choice | yes | yes | `lane` (`working`, `meeting`, `closed`) | not editable (it follows the status) | all |
| `follow_up` | Follow-up | date | yes | yes | `follow_up_on`, `follow_up_time` | `PATCH ...` `{follow_up_on: "YYYY-MM-DD" or null, follow_up_time: "HH:MM" or null}` (new fields; R1) | all |
| `last_note` | Last note | text | yes | yes | `last_note` (first line), `last_note_at` | not editable | all |
| `tries` | Tries | number | yes | yes | `tries` (and the response's `tries_max` for "2 of 5") | not editable | all |
| `last_activity` | Last activity | date | yes | yes | `last_activity_at` | not editable | all |
| `last_call` | Last call | date | yes | yes | `last_call_at` | not editable | all |
| `owner` | Owner | choice | yes | yes | `owner_id`, `owner_name` | `POST /api/sales/assign` `{person_ids: [id], to: <user id or null>}` (needs assign; moves the whole company; the cell says first "Moves N people at <company> to <rep>", N = `GET /api/sales/people/{id}` `colleagues` + 1, or the bulk `dry_run`, section 7) | **see-all only** |
| `booked_by` | Booked by | choice | yes | yes | `sdr_id`, `sdr_name` | not editable | **see-all only** |
| `country` | Country | choice | yes | yes | `country` (ISO code) | `PATCH ...` `{country}` (ISO code, empty clears) | all |
| `their_time` | Their time now | text | **no** | **no** | `local_time` ("11:20 am"), `inside_hours`, `time_zone` | not editable | all |
| `main_number` | Main number | text | yes | yes (digits match) | `main_phone` (E.164) | the Numbers panel: `GET /api/sales/people/{id}` for `phones`; `POST /api/sales/people/{id}/phones` `{raw, is_main}`, `PATCH .../phones/{phone_id}` `{raw?, is_main?}`, `DELETE .../phones/{phone_id}` | all |
| `email` | Email | text | yes | yes | `email` | `PATCH ...` `{email}` | all |
| `list` | List | choice | yes | yes | `list_id`, `list_name` | `PATCH ...` `{list_id: uuid or null}` (new field; R1) | all |
| `source` | Source | choice | yes | yes | `data_source` | not editable | all |
| `added_on` | Added on | date | yes | yes | `added_at` | not editable | all |
| `parked` | Parked | yes_no | yes | yes | `parked` | not editable (Parked has its own page) | all |
| `parked_on` | Parked on | date | yes | yes | `parked_at` | not editable | all |
| `do_not_contact` | Do not contact | yes_no | yes | yes | `do_not_contact` | `PATCH ...` `{do_not_contact}` | all |
| `no_whatsapp` | No WhatsApp | yes_no | yes | yes | `whatsapp_opt_out` | `PATCH ...` `{whatsapp_opt_out}` | all |
| `no_email` | No email | yes_no | yes | yes | `email_opt_out` | `PATCH ...` `{email_opt_out}` | all |
| `linkedin` | LinkedIn | text | yes | yes | `linkedin_url` | `PATCH ...` `{linkedin_url}` | all |
| `location` | Location | text | yes | yes | `location` | `PATCH ...` `{location}` | all |
| `time_zone` | Time zone | text | yes | yes | `time_zone` (IANA) | `PATCH ...` `{time_zone}` | all |

27 columns. Two more ids exist only as **filters** (they are not columns and never in a view's `columns`): `has_email` (Has email, yes_no) and `has_number` (Has number, yes_no). A client lists them in "Filter by..." after the columns.

Sort keys (server): text columns by lower-cased value; `status` by the status's list position then key; `stage` working < meeting < closed; `follow_up` by date then time (no time sorts as 00:00); `owner`, `booked_by`, `list` by lower-cased name; `country` by ISO code; `parked`, flags: no before yes; empty values always last whatever the direction. The tie-break is always the id.

New row fields on a person (all optional; added to `PersonListItem`): `updated_at`, `last_note`, `last_note_at`, `last_call_at`, `local_time`, `inside_hours`, `email`, `linkedin_url`, `location`, `list_id`, `list_name`, `data_source`, `added_at`, `parked_at`, `do_not_contact`, `whatsapp_opt_out`, `email_opt_out`. Response level: `tries_max` (the studio's try limit, number). `owner_id`, `owner_name`, `sdr_id`, `sdr_name` keep today's rules: the ids only for see-all.

### 1.2 Companies (`table=companies`)

Default: `name`, `people`, `open_leads`, `owner` (see-all only), `country`. `name` is always shown, first.

| id | Label | Kind | Sort | Filter | Row field(s) | Edit through | Seen by |
|---|---|---|---|---|---|---|---|
| `name` | Name | text | yes | yes | `name` | `PATCH /api/sales/companies/{id}` `{name}` (the "Rename company" menu item stays) | all |
| `people` | People | number | yes | yes | `people_count` | not editable | all |
| `open_leads` | Open leads | number | yes | yes | `open_leads` (new) | not editable | all |
| `owner` | Owner | choice | yes | yes | `owner_id`, `owner_name` | `POST /api/sales/assign` `{company_ids: [id], to}` (needs assign; the cell says "Moves N people at <company> to <rep>", N = `people_count`) | **see-all only** |
| `country` | Country | choice | yes | yes | `country` | `PATCH ...` `{country}` | all |
| `segment` | Segment | text | yes | yes | `segment` (and `sub_segment`, unchanged) | `PATCH ...` `{segment}` | all |
| `website` | Website | text | yes | yes | `website` | `PATCH ...` `{website}` | all |
| `location` | Location | text | yes | yes | `location` | `PATCH ...` `{location}` | all |
| `last_activity` | Last activity | date | yes | yes | `last_activity_at` (new; the newest of its people's) | not editable | all |
| `added_on` | Added on | date | yes | yes | `added_at` (new) | not editable | all |

10 columns. Also new and optional: `updated_at` (send it back with `PATCH /api/sales/companies/{id}`; `409 stale` as for people). Kept: `id`, `name`, `website`, `location`, `country`, `segment`, `sub_segment`, `client_company_id`, `people_count`, `owner_id`, `owner_name`. "Open leads" counts the company's people who are not parked and whose stage is not `closed` (R6).

### 1.3 Today (`table=today`)

> **Changed 23 Dec 2026 (owner's rule C):** `why_now` is gone; Status (`status`) takes its place in the default set, and the reason text is a second line under the lead's name. A view that still names `why_now` is read and saved as `status` (its width kept; a view that has both keeps one). The sections are now labelled Replied, Priority, Timed call-backs, Try again, New leads (keys unchanged), and Priority (`due`) is ordered by status MS, CB, MB, FP, then the rest, then most overdue first.

Default: `name`, `company`, `job_title`, `why_now`, `last_note`, `their_time`; the Call button column is always last and is not a column of the view. Today has no `sort`: a request that sends `sort` answers 422 `invalid_sort` ("Today keeps its own order."). Sections and their order are unchanged.

Columns: all of the People columns above, with the same ids, kinds, filters, edit endpoints and see-all rule, **plus** `why_now`. Differences:

| id | Label | Kind | Filter | Row field |
|---|---|---|---|---|
| `why_now` | Why now | text | no | `reason` (existing: "2 days late", "attempt 3 of 4") |
| `their_time` | Their time | text | no | `local_time` (existing), `inside_hours` |
| `tries` | Tries | number | yes | `tries` (new) with `tries_max` at response level |
| `stage` | Stage | choice | yes | `lane` (new) |

28 columns (27 + `why_now`). Sort is "no" for every Today column. A Today item's person id is `person_id` (kept); the people columns map to these `TodayItem` fields: `name`, `company_name` (+ new `company_id`), `job_title`, `status`/`status_code`/`status_label` (+ new `lane`), `last_note` (kept, first line; + new `last_note_at`), `main_phone`, and the new optional fields named for People in 1.1 (`follow_up_on`, `follow_up_time`, `tries`, `last_activity_at`, `last_call_at`, `owner_id`, `owner_name`, `sdr_id`, `sdr_name`, `country`, `time_zone`, `email`, `linkedin_url`, `location`, `list_id`, `list_name`, `data_source`, `added_at`, `parked`, `parked_at`, `do_not_contact`, `whatsapp_opt_out`, `email_opt_out`, `updated_at`). `DoneTodayItem` gains the same new optional fields plus `job_title`, `last_note`, `local_time`, `inside_hours`, `main_phone` and `reason` (e.g. "Called 2:10 pm").

---

## 2. Query grammar

Applies to `GET /api/sales/people`, `GET /api/sales/companies`, `GET /api/sales/today` (only `f`, no `sort`, no cursor), and both exports.

```
sort=<column>:<asc|desc>
f=<column>:<condition>[:<values>]        (repeated: &f=...&f=...)
q=<search words>                          (as today)
cursor=<opaque>
limit=<1..100>
```

### 2.1 `sort`

One column and a direction. A sortable column of that table (section 1). Omitted: `name:asc`. `sort=name` (no direction) means ascending. Empty values are last in both directions. Unknown or unsortable column, bad direction, or a column the caller may not see (`owner`, `booked_by` without see-all): **422 `invalid_sort`**.

### 2.2 `f` (filters)

`<column>:<condition>[:<values>]`. Split on the first two colons only; the rest is the values. A column may appear in several filters (all filters are ANDed). A column the caller may not see, a column that is not filterable on that table, or a filter-only id on the wrong table: 422 `invalid_filter`.

Conditions by kind, exactly:

| Kind | Condition | Values |
|---|---|---|
| text | `contains` | one text |
| text | `not_contains` | one text |
| text | `empty` | none |
| text | `not_empty` | none |
| choice | `any_of` | 1 to 50 ids |
| choice | `none_of` | 1 to 50 ids |
| choice | `empty` | none |
| date | `today`, `late`, `next_7`, `last_7`, `last_30` | none |
| date | `before`, `after` | one date |
| date | `between` | two dates, `from,to`, from not after to |
| date | `empty` | none |
| number | `eq`, `gte`, `lte` | one whole number 0 to 1,000,000 |
| number | `between` | two numbers, `low,high` |
| yes_no | `yes`, `no` | none |

Meaning (R7): text matching is case-insensitive substring; `not_contains` also matches rows with no value; `empty` is no value or only spaces. A date compares the caller's calendar day (a moment is read in the caller's zone). `today` is today; `late` is before today; `next_7` is today to today+7 inclusive; `last_7` is today-7 to today inclusive; `last_30` is today-30 to today inclusive; `before` and `after` are strict; `between` is inclusive; `empty` is no date. Number `between` is inclusive. For Follow-up, `late` and the others compare `follow_up_on`.

Value encoding: values are joined with commas, each value percent-encoded (`encodeURIComponent`) **before** joining, so a comma inside a value is `%2C`. The whole `f` string is then URL-encoded as any query value is. Text takes exactly one value (everything after the second colon, percent-decoded once; commas in text need no escaping). Dates `YYYY-MM-DD`. Numbers digits only. Examples:

```
f=country:any_of:IN,AE
f=country:any_of:IN,_none            (India, or no country)
f=follow_up:late
f=follow_up:between:2026-12-01,2026-12-14
f=name:contains:anita%20rao
f=tries:gte:3
f=do_not_contact:no
f=last_call:before:2026-11-29
```

Choice ids are exactly the ids the API already uses: status = the status `code` (key; the server also accepts the shown short code in any case for hand-written links); stage = `working`, `meeting`, `closed`; owner and booked_by = user id (uuid); list = list id (uuid); country = ISO code upper-case (`IN`); source = the `data_source` text as stored. The token **`_none`** means "no value" (no owner, no list, no country, no source, no booker) and may be mixed into `any_of` and `none_of` lists. `empty` equals `any_of:_none`. `none_of:IN,_none` means "has a country, and it is not India". A value that names nothing (a deleted status or list, a rep who left) is not an error: it matches nobody (`any_of`) or everybody (`none_of`). A malformed value for the kind (a bad uuid for owner or list, a non-date) is 422 `invalid_filter`.

Limits: at most **12** `f` parameters; at most **50** values in a choice filter; a text value at most **80** characters (counted as characters). Over any limit is 422 `invalid_filter`.

Filter-only columns on People and Today: `has_email`, `has_number` (yes_no: `f=has_email:yes`).

### 2.3 Errors

`422 { "error": "invalid_filter", "code": "invalid_filter", "message": "<say which filter and why>" }` e.g. "Filter 3 (tries): 'many' is not a number.". `422 invalid_sort` likewise. A bad `cursor`, or a cursor made for another sort, is the existing `400 invalid_request`; the web drops the cursor and reloads from the first page. `limit` outside 1 to 100 stays `OutOfRange` as today.

### 2.4 Old parameters

Still accepted on `GET /api/sales/people` and `/companies`, exactly as today, and ANDed with `f`. They map to filters (and the web's address reader turns them into chips):

| Old | Same as |
|---|---|
| `status=X` | `f=status:any_of:X` (a status nobody has matches nobody) |
| `lane=X` | `f=stage:any_of:X` |
| `country=XX` | `f=country:any_of:XX` (an unreadable code is ignored, as today) |
| `owner_id=U` | `f=owner:any_of:U` (for a rep without see-all it still changes nothing: only their own rows exist) |
| `unassigned=true` | `f=owner:empty` |
| `follow_up=late` | `f=follow_up:late` |
| `follow_up=today` | `f=follow_up:today` |
| `follow_up=future` | `f=follow_up:after:<caller's today>` |
| `follow_up=none` | `f=follow_up:empty` |
| `list_id=L` | `f=list:any_of:L` |
| `parked=true` / `false` | `f=parked:yes` / `f=parked:no` |
| Companies: `owner_id`, `unassigned` | `f=owner:any_of:U`, `f=owner:empty` |

These count as filters for `matching` (not for `total`). An unknown `follow_up` value stays `400 invalid_request`. The old cursor form is still accepted when `sort` is omitted.

---

## 3. Response

`GET /api/sales/people`:

```json
{ "items": [ ...rows ], "next_cursor": "opaque or null", "total": 4712, "matching": 312, "tries_max": 5 }
```

`GET /api/sales/companies`: the same without `tries_max`.

- `total`: rows the caller may see with no search and no filter. `matching`: rows after `q`, `f` and the old parameters. Both count under the same row rules as the rows; they are returned on every page (the first page's is the one the web shows).
- `next_cursor`: null on the last page. Opaque to clients (base64 of the sort column, direction, last row's sort value or null, and id); the keyset is (sort value, id) with empty values last. It is valid only for the same `sort`, `f`, `q` and old parameters; the web keeps it only with that request.
- `limit`: 1 to 100. **When omitted it stays 50** (old clients); the table sends `limit=100` (R4).
- Rows keep every existing field (`PersonListItem`, `CompanyListItem`) and add the optional ones of section 1.
- Updates between pages can move a row; a row may then be missed or shown twice across the refresh. The web de-duplicates by id and refreshes the pages on screen on a live update.

---

## 4. Today

`GET /api/sales/today?rep_id=&f=...&f=...`. `f` follows section 2.2 (no `sort`, `q`, `cursor`). It is applied inside each section and to `done_today`, with the caller's (or `rep_id`'s) row rules; sections, their keys (`due`, `timed`, `retry`, `fresh`), their labels and their order, and the order of rows inside each, are unchanged. The response keeps every field; additions, all optional:

- each section: `all` (items in the section before the filters; `total` stays "after the filters, the true total beyond the 100 shown");
- response: `filtered` (true when any `f` was sent), `tries_max`;
- each item: the new fields of 1.3.

Done today is shown as the fifth group (key `done`, label "Done today"), built by the web from `done_today`. Today's section labels as the web shows them: Follow-ups due, Timed call-backs, Retries, Fresh, Done today. A filter on `rep_id` data the caller may not see is as today (needs see-all). The calling layout's queue must call Today **without** `f`.

---

## 5. Choice values (where the web gets the options)

| Column | Source |
|---|---|
| `status` | `GET /api/sales/statuses` (existing; `code` is the id, `label`, `short_code`, `lane`, `hidden`; keep hidden ones in the list only if `people` is above 0 or already chosen) |
| `stage` | fixed: `working` "Working", `meeting` "Meeting", `closed` "Closed" |
| `owner`, `booked_by`, `list`, `source`, `country` | **new** `GET /api/sales/people/choices` (below). Existing `GET /api/sales/reps` (see-all), `GET /api/sales/lists` (needs the import right) and `GET /api/sales/people/countries` stay but a rep cannot call the lists one, hence the new endpoint |

`GET /api/sales/people/choices?table=people|companies&column=owner|booked_by|list|source|country` (`table` default `people`; companies support `owner` and `country` only):

```json
{ "column": "list", "options": [ { "id": "uuid", "label": "Dubai Nov import", "count": 812, "gone": false } ], "has_empty": true, "empty_count": 3 }
```

- `options` lists only values present on the rows the caller may see, plus, for `owner`, every sales rep (count 0 allowed) so Owner can be picked for a move; ordered by label (country by code; the web names countries with `Intl.DisplayNames`). `count` is the rows with that value among rows the caller sees (not after filters). `gone` is true for an owner who is no longer a rep (still shown, so a saved filter reads correctly). `label` for `country` is the code; for `source` the text itself.
- `has_empty` and `empty_count`: whether "No owner / No list / No country / No source" applies and how many; the web offers it as the `_none` option.
- `owner` and `booked_by` need see-all: otherwise `422 invalid_filter` "Owner is only for the sales lead." Needs no extra right otherwise. Errors: unknown `column`: 422 `invalid_filter`.
- Options for a choice column with more than 12 values get a search box on the web (client side).

---

## 6. Views

A **view document** (stored as JSON, checked on write, cleaned on read):

```json
{
  "columns": [ { "id": "name", "width": 220 }, { "id": "status" }, { "id": "follow_up", "width": 140 } ],
  "sort": "follow_up:asc",
  "filters": [ "country:any_of:IN,AE", "follow_up:late" ]
}
```

- `columns`: the shown columns in order, ids from section 1 for that table, each once, at most 40; `width` optional, whole pixels 48 to 800 (absent: the column's default). `name` is always first (the server puts it there if it is missing). Today never lists the Call button.
- `sort`: the `sort` grammar of 2.1, or null. Today: always null.
- `filters`: the `f` strings of 2.2 verbatim (not URL-encoded), at most 12. `q` is not part of a view.

A view row (what the API returns):

```json
{ "id": "uuid", "table": "people", "name": "Dubai, not called", "team": false, "mine": true, "can_edit": true,
  "starts_here": false, "position": 2, "view": { ... }, "dropped": [ ], "updated_at": "..." }
```

- `team`: a view the sales lead shared. `mine`: the caller owns it. `can_edit`: the caller may save over it (owner of a personal view; settings for a team view). `starts_here`: this team view is where a person with no saved choice starts (at most one per table).
- `dropped`: what was removed when the stored document was cleaned for this read: `[ { "kind": "column"|"filter"|"sort", "what": "<column id or the filter string>", "reason": "unknown_column"|"unknown_value"|"not_allowed"|"invalid" } ]`. An unknown or not-visible column is dropped from `columns` (and a filter or sort on it); a filter whose condition or value no longer parses is dropped; a filter that merely names a value that no longer exists (a deleted status, a rep who left) is kept out of its `any_of` list and the filter is dropped when nothing is left (`unknown_value`). The stored row is **not** rewritten by a read; it is cleaned again on every read and rewritten by the next save. The web shows "N things in this view no longer exist and were left out." when `dropped` is not empty.
- The built-in views ("All people", "All companies", "Today") are not stored; they are the table's default columns, no filters, default sort, and are always available client side.

Endpoints:

- `GET /api/sales/views?table=people|companies|today` →
  `{ "views": [mine], "team": [team views], "last_view_id": "uuid or null", "team_start_id": "uuid or null" }`. Order: own by `position`, team by `position`. `last_view_id` is the view last used by the caller (`PUT /last`); a deleted one answers null. The web opens: the address's own `sort`/`f` over, else `last_view_id`, else `team_start_id`, else the built-in view.
- `POST /api/sales/views` `{ "table": "...", "name": "...", "view": {...}, "team": false }` → `201` view row. `team: true` needs settings (else `403 forbidden`). The new view goes last.
- `PATCH /api/sales/views/{id}` `{ "name"?: "...", "view"?: {...}, "team"?: bool, "starts_here"?: bool, "position"?: n }` → `200` view row. Only the owner changes a personal view; a team view needs settings. `team` shares a personal view of the caller's with the team (becomes the sales lead's team view) or unshares a team view back to a personal one of the person who saves it; `starts_here: true` needs settings, only on a team view, and clears it from the table's other team view. A person who is not allowed gets `404 not_found` for someone else's personal view and `403 forbidden` for a team one. Anyone can use a team view and save a copy with `POST` (`team: false`).
- `DELETE /api/sales/views/{id}` → `204`. Same rights as `PATCH`. Deleting the team start view clears `team_start_id`; `last` pointing at a deleted view reads as null.
- `PUT /api/sales/views/last` `{ "table": "...", "view_id": "uuid or null" }` → `204`. The view must be the caller's own or a team view of that table; null means the built-in view. The web calls it when the person picks a view (not on every change).
- Limits: **30 personal views per person per table** (and, separately, 30 team views per table): the 31st is `422 too_many_views`. Name 1 to 60 characters after trimming, unique per owner and table (team views unique among the table's team views, compared without case): `422 invalid_name` for length, `409 name_taken` for a repeat. Bad document: `422 invalid_view` with `message` saying what (the parts the `f`/`sort` parser refuses are reported as in 2.3; unknown columns are refused on write, not dropped). Bad `table`: `422 invalid_view`.
- Writes use row rules: a person reads and writes only their own views and the table's team views; no view ever grants rows, filters run as the caller.
- "Save as the team's default" in the "..." menu = `PATCH` `{team: true, starts_here: true}` on a copy; "Back to the team's default" is the web loading `team_start_id`.

---

## 7. Bulk

`POST /api/sales/people/bulk`

```json
{
  "ids": ["uuid", "..."],
  "all_matching": { "f": ["country:any_of:IN"], "q": "anita" },
  "change": { "kind": "status", "code": "NI", "follow_up_on": null, "follow_up_time": null, "meeting_at": null, "meeting_remarks": null, "lost_reason": "No budget" },
  "dry_run": false
}
```

Give exactly one of `ids` (1 to 1,000 uuids) or `all_matching` (the same `f` and `q` as the list; the old parameters are not accepted here). `change` is one of:

| `kind` | Fields | Meaning |
|---|---|---|
| `status` | `code` + the status fields of `POST /api/sales/people/{id}/status` (`follow_up_on`, `follow_up_time`, `meeting_at`, `meeting_remarks`, `lost_reason`) | each row through the same function as the single status change (same rules, history, the company hand-over for "Discovery call done") |
| `follow_up` | `follow_up_on`: date or null, `follow_up_time`: time or null | each row as `PATCH` of the follow-up |
| `owner` | `user_id`: a sales rep, or null for the pool | each row as `POST /api/sales/assign`; the company moves with the person (needs assign) |
| `list` | `list_id`: uuid or null | each row as `PATCH` `{list_id}` |

All in one transaction: it saves all or none. Rows are read in the caller's row rules.

Answer `200`:

```json
{ "changed": 37, "requested": 40, "left_out": [ { "reason": "not_yours", "count": 3, "message": "are not yours" } ],
  "undo_id": "uuid or null", "undo_until": "2026-12-14T10:12:00Z", "companies_moved": 5 }
```

- `requested`: rows named (or matched). `changed + sum(left_out.count) = requested`. `companies_moved` only for `owner`.
- `left_out.reason`: `not_yours` (not visible or not editable by the caller; an id of someone else's lead is counted here and never changed, and the server never says whether it exists), `already_so` ("already have that"), `needs_date` (follow-up cleared on a row whose status needs one: "need a follow-up date"). Every `message` is a plain-words ending for "N people ...".
- `undo_id`: null when nothing changed or `dry_run`. `undo_until`: 24 hours after.
- `dry_run: true`: nothing is written; `changed` is what would change, `left_out` what would be left, and for `owner` also `"companies": [ { "id", "name", "people" } ]` (the first 20) with `companies_moved` the total. The web uses it for "Change the status of 37 people to Not interested?" and "Moves 4 people at Brightleaf to Rina".

Errors (whole-request refusals, nothing changed):

| Status | Code | When |
|---|---|---|
| 422 | `too_many` | more than 1,000 rows (named, or matching): the body adds `limit: 1000` and `matching: N`; the web asks to narrow the filter |
| 422 | `nothing_selected` | `ids` empty, or no row matches |
| 422 | `invalid_change` | both or neither of `ids`/`all_matching`, a missing or unknown `kind`, a change field of the wrong shape, a rep that is not a rep (`not_a_rep`) |
| 422 | `invalid_filter` | the `f`/`q` of `all_matching` |
| 422 | `follow_up_date_required`, `meeting_time_required`, `reason_required`, `status_gone`, `onboard_instead` | a status change that the single status change would refuse (same codes, same messages) |
| 403 | `forbidden` | `owner` without assign |
| 404 | `not_found` | `list_id` names no list |

`POST /api/sales/people/bulk/{id}/undo` (no body), only for the person who made it:

- `200 { "restored": 37 }`: every changed row put back exactly (including an empty follow-up date and the previous status with its dates; an owner move puts back the owners of the people and companies), each with a history entry.
- `410 undo_expired`: after `undo_until` (24 hours), or purged.
- `409 changed_since`: any of the changed rows changed again after the bulk (the whole undo is refused; nothing is restored). The body adds `count` of rows changed since.
- `409 already_undone`.
- `404 not_found`: not the caller's bulk edit.

A single-cell undo is not an endpoint: it is a second save through the cell's own endpoint with the old values (the history shows both).

---

## 8. Export

`GET /api/sales/people/export` and `GET /api/sales/companies/export`: the same `sort`, `f`, `q` and old parameters as the list, plus `columns=<id>,<id>,...` (the shown columns in order; default: that table's default columns). Answers `200 text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="sales-people-YYYYMMDD.csv"` (`sales-companies-...`). One header row with the **labels** of section 1 (e.g. "Job title", "Follow-up"), one row per matching row in the sort order, every cell passed through the existing `csv_cell` helper (formulas neutralised). Cell values: text as is; choice as the label (status label, owner name, list name, country as the ISO code, source as stored); dates `YYYY-MM-DD`; moments `YYYY-MM-DD HH:MM` in the caller's zone; follow-up as `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`; numbers digits; yes_no `Yes` / `No`; Tries as the number; `their_time` is not exportable. At most **50,000** rows. Errors: `422 too_many` (body adds `limit: 50000`, `matching`), `422 invalid_columns` (an unknown, unexportable or not-seen column; message names it), `invalid_filter`, `invalid_sort`. Row rules apply; every export is audited. Today has no export.

---

## 9. Error codes and the sentences the web shows

The web uses the response's `message` when there is one and otherwise this sentence.

| Status | Code | Sentence |
|---|---|---|
| 422 | `invalid_filter` | "That filter is not valid, so it was left off. Remove it or change it and try again." |
| 422 | `invalid_sort` | "That column cannot be sorted." (Today: "Today keeps its own order.") |
| 400 | `invalid_request` (cursor) | (silent: reload from the first page) |
| 422 | `too_many` (bulk) | "That is more than 1,000 people. Narrow the filter first, then try again." |
| 422 | `too_many` (export) | "That is more than 50,000 rows. Narrow the filter first, then try again." |
| 422 | `nothing_selected` | "Nothing is selected." |
| 422 | `invalid_change` | "That change could not be made. Reload the page and try again." |
| 422 | `invalid_columns` | "One of the columns cannot be downloaded." |
| 403 | `forbidden` | "You do not have the right to do that." |
| 404 | `not_found` | "That is not there any more." |
| 409 | `stale` | "This changed while you were looking. It has been reloaded; try again." |
| 422 | `follow_up_date_required` | "This status needs a follow-up date." |
| 422 | `meeting_time_required` | "A meeting needs a time." |
| 422 | `reason_required` | "Choose why it is not going ahead." |
| 422 | `status_gone` | the server's `message` (that status was removed) |
| 422 | `onboard_instead` | "Company onboarded is set by onboarding the company." |
| 422 | `not_a_rep` | "That person does not take leads." |
| 422 | `invalid_name` / `invalid_email` / `invalid_country` / `invalid_job_title` / `invalid_linkedin_url` (single edits, existing) | "That is not a valid name / email / country / job title / LinkedIn address." |
| 422 | `too_many_views` | "You already have 30 views here. Delete one first." (team: "The team already has 30 views here.") |
| 422 | `invalid_name` (view) | "A view's name is 1 to 60 characters." |
| 422 | `invalid_view` | "That view could not be saved." |
| 409 | `name_taken` | "You already have a view with that name." |
| 410 | `undo_expired` | "It is too late to undo that (a day has passed)." |
| 409 | `changed_since` | "Some of these people changed since, so nothing was put back." |
| 409 | `already_undone` | "That was already undone." |

Bulk summary sentence from `left_out`: "3 of 40 are not yours and were left as they are" = `"{count} of {requested} {message} and were left as they are"`.

---

## Rulings (where the spec left the choice to the builder)

- **R1. Cell edits that the existing endpoints cannot do get additive fields, not new endpoints.** `PATCH /api/sales/people/{id}` gains optional `company_id` or `company_name` (not both; as `POST /api/sales/people`), `list_id`, `follow_up_on`, `follow_up_time`; for these four a present `null` clears and an absent field leaves it alone (double-option deserialising). Why: the spec says every field is editable in place and nothing else changes a person's company, list or follow-up date alone (the status change would need a status code and risks a spurious history line). Clearing a follow-up date on a status that needs one answers `422 follow_up_date_required`. Each writes the same history entry the lead's page would. Cost if wrong: if the server lane prefers the status endpoint for follow-up, the web changes one call; the bulk contract does not change.
- **R2. New endpoint `GET /api/sales/people/choices`** (section 5). Why: `GET /api/sales/lists` needs the import right and `GET /api/sales/reps` needs see-all, so a rep could not filter by list or source; one endpoint also gives counts and the "no value" count. Cost if wrong: small, the web could fall back to values in the loaded rows.
- **R3. `dry_run` on bulk.** Why: the confirmation must name the count and, for Owner, the companies that move; computing that client-side would repeat the row rules. Cost: one flag; removable by showing only the filter's `matching` count.
- **R4. `limit` keeps its default of 50; the table sends 100.** Why: the previous web version must behave as before. Cost: none.
- **R5. `total` and `matching` on every page.** Why: simplest, always correct. Cost: two counts per page request; the server lane may skip them when a cursor is given only if it keeps the field present (it may then repeat nothing). Defer to measurement.
- **R6. "Open leads" = a company's people who are not parked and whose stage is not `closed`.** Why: the nearest plain meaning of "still to work". Cost if wrong: a number to redefine in one query.
- **R7. Date windows and text semantics** as stated in 2.2 (`next_7` is today to today+7 inclusive, `last_*` include today, `not_contains` matches empty). Why: the least surprising for "Dubai leads nobody has called in two weeks" (`last_call:before:<14 days ago>` or `last_30`). Cost: one SQL line each.
- **R8. The `_none` token for "no value"** in choice lists. Why: lets "India or no country" be one chip and one address; the old `unassigned=true` maps onto it. Cost: none; a real value `_none` is not possible (country codes, uuids, source text would have to avoid it; a source literally `_none` is treated as no source).
- **R9. Sort keys** as in 1.1 (status by list position, stage working < meeting < closed, country by code, follow-up by date then time). Why: matches what a person expects of the column; cheap with one expression index. Cost: country sorts by code, not by the shown name.
- **R10. Today: `f` also filters `done_today`; section gets `all`; no sort.** Why: the table shows Done today as a fifth group and a filter that left it unfiltered would contradict "N of M". Cost: the web can ignore `all`.
- **R11. `has_email` and `has_number` are filter-only ids** (not columns). Why: the spec lists them as yes/no filters while Email and Main number are text columns. Cost: none.
- **R12. Bulk `left_out` reasons are `not_yours`, `already_so`, `needs_date`; every status-rule failure refuses the whole request** (the rules do not depend on the row, except the follow-up clearing, which is per row). Why: a refusal for 37 rows should read as one sentence. Cost: if the server's status rules turn out to depend on the row, add a per-row reason.
- **R13. Undo is all or nothing** (`changed_since` refuses the whole undo). Why: the spec says "only while no changed row has changed again" and a partial restore is hard to explain. Cost: one later edit blocks an undo of hundreds; acceptable at the 24-hour limit.
- **R14. Views: one `starts_here` team view per table; the built-in view is not stored; a read never rewrites a stored view.** Why: smallest data and no write on read (reads run read-only). Cost: `dropped` repeats until the person saves.
- **R15. A view's `q` is not stored; `total` is not stored; widths 48 to 800.** Why: search is a moment, not a setting. Cost: none.
- **R16. Export: any sales user may export the rows they can see, in the columns they can see; countries as ISO codes.** Why: the spec says "the person's own columns" and audited; the server has no country names. Cost: if the owner wants reps blocked, one capability check.
- **R17. Error `message` is added to every new refusal; old bodies are unchanged except where `message` is added.** Why: the web needs plain words and the old shape stays valid. Cost: none.
