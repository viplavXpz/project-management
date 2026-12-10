# One company record: design

11 Dec 2026. Status: written for the owner's approval. Nothing is built.
Built after the sidebar work (the navigation redesign of 11 Dec), because the company page and
the Companies and Clients lists are placed by it.

## Why

The studio has "clients" and sales has "companies". They are the same real company at two
moments: before it buys and after. Today they are two records with two names that can drift,
joined only by an optional link set when a company is onboarded. A rep cannot see how a client
they won is doing; the studio cannot see where a client came from; a client the studio created
never exists for sales at all.

Owner's decision (11 Dec 2026): **merge into one record**, not two linked ones. Sales notes and
call history are for **Admins and sales only**.

## What exists today

- `app.client_companies`: `id`, `name` (unique per studio, case-insensitive), `created_at`.
  `app.projects` and `app.client_users` point at it. Every studio-side person can read every
  row; a client's person reads their own; the studio side inserts; nobody updates.
- `app.sales_companies`: `name`, `website`, `location`, `country`, `segment`, `sub_segment`,
  `owner_id`, `notes`, `twenty_id`, `client_company_id` (the optional link). `app.sales_people`
  and the staged import rows point at it. Read by the sales lead and Admin (all), the owner, or
  anyone who can see a person at it; written by the owner or the lead. Names are not unique.
- Onboarding (`db::sales::lead::onboard`) creates a client of the same name, or asks to use an
  existing client of that name, sets the link and makes a draft project.
- Live data (read 11 Dec 2026): 4 clients, 11 sales companies, 0 linked, no shared names,
  19 sales people (all at a company), 5 client sign-in people, 6 projects, 1 sales company with
  no owner. The copy of about 4,700 people from Twenty has not run yet.

## Goals

1. One record per company: one id, one name. A company starts as a prospect and becomes a
   client; it is never copied.
2. The database, not only the screens, keeps three things private:
   - a studio person without sales rights never sees a prospect;
   - notes, owner, segment and anything from a call are seen by Admins and sales only;
   - a client's person sees their own company's name and nothing else.
3. One company page, with sections shown by role.
4. Done before the Twenty copy, while there are 15 companies to move and not thousands.

## Non-goals

- Sales contacts (`app.sales_people`) and a client's sign-in people (`app.client_users`) stay two
  things. Linking them is a later piece.
- Who owns a company, how leads are assigned and what a project's members may do are unchanged.
- No change to client-side screens.

## What must never happen

- An Artist, Lead Artist, Freelancer or client's person reads a prospect, or any company's notes,
  owner, segment, sub-segment or Twenty id, through any query, export, search or the AI helper.
- A client's person reads another company.
- A project's `client_company_id` changes value in the move.
- A Twenty id is lost (the copy from Twenty matches on it).

## Approaches considered

1. **One page over two linked records.** Enforce a one-to-one link, keep names in step, show one
   page. Lowest risk. Not chosen: the owner wants one record.
2. **One table holding everything.** Simple to describe, but row-level rules cannot hide single
   columns, so notes and owner would be readable by anyone who may read the row.
3. **One company record with a protected sales part (chosen).** One table is the company. The
   sales-only facts sit in a second table keyed by the same id, with the sales rules on it. To a
   person it is one company; the database can still refuse the sales part to studio people.

## The design

### Data

`app.companies` is the one record. It is a new table that takes the ids of today's
`app.client_companies` and `app.sales_companies`, so every project, client sign-in and sales
person keeps pointing at the same id. (Planning ruling, 11 Dec: a new table rather than a
rename, because a rename would break the previous release's code during a deploy.)

| Column | Notes |
|---|---|
| `id`, `studio_id`, `name`, `created_at` | as today |
| `website`, `location`, `country` | from the sales company |
| `client_since timestamptz null` | null = prospect. Set once, when the first project is made for it (onboarding, or New project). Never cleared. |
| `updated_at` | new |

`app.company_sales` is the protected sales part, at most one row per company:
`company_id` (primary key, references `app.companies`), `studio_id`, `owner_id`, `segment`,
`sub_segment`, `notes`, `twenty_id`, `created_at`, `updated_at`. A company the studio created has
no row until someone in sales takes it.

`app.sales_people.company_id` and the staged import rows point at `app.companies`.
`app.sales_companies` and `client_company_id` go away.

Names: unique per studio among clients only (a partial unique index on `client_since is not
null`). Prospects may share a name with each other or with a client, as imports produce today.

### Who reads what

| Person | `app.companies` rows | `app.company_sales` rows |
|---|---|---|
| Admin, Sales lead (`sales.see_all`) | all | all |
| Sales rep | every client (as today), plus prospects they own or have a visible person at | those they own, or of a company where they see a person |
| Lead Artist, Artist, Freelancer | clients only | none |
| Client's person | their own company | none |
| Sales system context (imports, the Twenty copy) | all of its studio | all of its studio |

Writes go through definer functions with the rule inside, not broad grants:
- `app.company_create(name, …)`: the studio side (for a project) or a sales person (a prospect).
- `app.company_rename(id, name)`: Admin; the sales owner or lead; nobody on the client side.
- `app.company_details(id, website, location, country)`: the same people as rename.
- `app.company_sales_set(id, owner, segment, sub_segment, notes)`: the sales owner or lead only.
- `app.company_mark_client(id, at)`: called by onboarding and by project creation.

The one-rep-per-company trigger on `app.sales_people` reads the owner from `app.company_sales`.

### Moving the data (one migration, expand-only)

1. Create `app.companies` and `app.company_sales` with their rules.
2. Copy every existing client with its id: `client_since = created_at`.
3. Every sales company with no link: insert a company with the sales company's own id,
   `client_since` null, and its sales part. (Live: 11 rows.)
4. Every linked sales company: write its details and sales part onto the client's row, and move
   its people and import rows to the client's id. (Live: none. Tests cover it.)
5. Replace the unique name index with the clients-only one.
6. Move the foreign keys of projects, sign-in people, sales people and import rows to
   `app.companies`. Keep both old tables for one release, unread: `app.client_companies` mirrors a
   new row into `app.companies` (a New project pressed during the minutes of a deploy), and
   `app.sales_companies` refuses writes with a plain error. Drop both in the following release.
   `app.projects.client_company_id` keeps its name.

If two different clients are linked to one sales company, or one client to two, the migration
stops with an error naming the ids. Live has neither.

### Becoming a client

- **Onboarding a prospect:** marks the same record a client and makes the draft project. No new
  record. If a client of the same name already exists, the dialog offers "This is the same
  company" (merge the prospect into that client) or "Different company" (the person changes the
  name). Today's "use the existing client" becomes the merge.
- **New project in the studio:** the Client field searches every company the person may see,
  prospects included for people with sales rights. Picking a prospect marks it a client. Typing a
  new name creates a company that is a client from the start.

### Merging two records

`app.company_merge(keep, remove)`, for Admin and the sales lead: moves people, import rows,
projects and sign-in people to `keep`, keeps `keep`'s name, fills empty details from `remove`,
keeps the sales part of whichever has an owner (asks if both do), writes one audit entry and a
timeline line on each moved person, then removes `remove`. Used by the onboarding dialog and by a
"Possible duplicates" list (same name, ignoring case and spaces) on the Companies page.

### The company page

One page at `/companies/<id>` (the old `/sales/companies/<id>` redirects).

| Section | Shown to |
|---|---|
| Header: name, "Client since Dec 2026" or "Prospect", website, location | everyone who can open it |
| People at the company (sales contacts), with status and next follow-up | Admin and sales |
| Sales history: owner, segment, notes, last calls and messages | Admin and sales |
| Projects: name, stage, delivery date, link | studio people as today; a rep sees name, stage and delivery date only, and cannot open the project (one definer function returns just those three fields for companies the rep owns; reps get no project rights) |
| Sign-in people (who can use the portal for this client) | people who manage clients today |

Lists: **Companies** (sales sidebar group) shows what the person may see, with a Prospect /
Client filter. **Clients** (Settings > Studio) is the same list filtered to clients.

Words: "company" everywhere. "Client" is a company with at least one project.

### Other code that reads companies

Each of these reads `app.companies` after the change and is checked against the privacy table:
project lists and the project header, the studio home, exports, notification facts, the AI
helper's cards and lookups, the onboarding dialog, sales people and company lists, the imports
(which create companies), and the Twenty copy (which matches on `twenty_id`, now in
`app.company_sales`).

## Calls I made (correct any of them)

1. **A rep sees the name, stage and delivery date of projects at their own companies,** and
   nothing inside them. You said sales history is for Admins and sales; you did not say what
   sales may see of production. This is the least that answers "how is my client doing".
2. **A rep keeps seeing every client's name,** as today (every studio-side person does).
3. **A company never goes back from client to prospect.**
4. **The migration merges only pairs that are already linked** (none on live). Same-name pairs
   are listed for a person to merge, never merged by the machine.
5. **Two releases:** the move, then the clean-up that drops the old table.

## Left to the builder

Names of indexes and policies; how the Companies list pages and searches; the exact wording of
the merge dialog; whether the redirect is a server or client one.

## Tests that must exist

- A table-driven test of the privacy table: each role against a prospect and a client, on both
  tables, for read and for each write function, including the AI helper's lookup and the export.
- An upgrade test from the previous release's schema with: a client with projects and sign-in
  people, an unlinked sales company with people, a linked pair, two prospects sharing a name, and
  the two refused shapes.
- Onboarding: prospect to client keeps the id; same-name client offers the merge.
- Merge: people, projects and sign-in people follow; one audit entry; the removed id is gone.
- The Twenty copy and an import still find a company by `twenty_id` and by name.
