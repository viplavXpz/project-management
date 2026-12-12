# The UI redesign in one release: design

11 Dec 2026. Status: written for the owner's approval. Nothing is built.
Supersedes `2026-12-11-sidebar-shell-design.md` (four staged releases behind a switch).

## What the owner decided (11 Dec 2026)

- "we want to make it all in 1 release, and i want a through implementation nothing left behind
  or broken ui, no small part of the ui not thought about with the new layout".
- In the release, besides the sidebar and every existing screen, dialog and state adapted to it:
  the UI review's findings; the calling layout for reps; Find, the notifications panel and the
  setup checklist; Settings at its own addresses.
- "Remove the old layout now": no hidden switch back to the top bar.
- Built by a builder session with a reviewer per task; the controlling session checks the code
  and every screen before asking to release.
- Earlier the same day: a left sidebar; Admin and Sales settings become "one Settings"; the mock
  (https://claude.ai/artifact/BodDuL17JvPjNP7jjqAnbP, `ux-review/sidebar-mock/index.html`) "is
  good"; a staff Artist sees Home, Projects, Schedule and My work; "extreme caution".

Not in this release (owner: "do it after the ui change"): one company record and freelancer to
staff (`docs/superpowers/plans/2026-12-11-one-company.md`). The Companies list here is today's
sales companies; the Clients page is today's clients.

## What "one release, nothing left behind" costs, and how it is paid for

There is no try-out stage on live and no switch. The way back, if something is badly wrong, is
redeploying the previous version (about 35 minutes). So:

- Every database change in this release is expand-only, and the previous version must run
  correctly on the new schema: a rollback is then safe at any moment.
- Old addresses keep working through redirects, so links in emails and WhatsApp messages
  already sent keep landing.
- Nothing goes out until the whole inventory below has been walked for every role at four
  widths with no finding open, the full server and browser suites are green, and the owner has
  looked at the running result on this computer.
- The rollback is rehearsed locally before the release: the previous version is started on a
  database migrated by this release, and its browser suite is run against it.

## Part 1: the shell

### The sidebar (768 px and wider)

236 px wide; folded 64 px (icons, the item's name as a tooltip, a dot for a count). Folded by the
person's choice (kept in this browser) and by itself under 1,200 px, while a side panel is open
under 1,440 px, and in the calling layout under 1,500 px. No top bar: the page starts at the top
of the window.

Top to bottom: the brand ("Xperienz", or "Xperienz Sales" for someone with sales items only) and
the fold button; Find; the items in groups; the foot.

| Group | Item | Address | Shown when | Count |
|---|---|---|---|---|
| Studio | Home | `/` | the person lands on Home today (`landing(me) === 'home'`) | things that need you |
| | Projects | `/projects` | any studio role | |
| | Schedule | `/schedule` | `schedule.view_all` | |
| | My work | `/my-work` | `work.status_own`, or work assigned now | open items |
| Sales | Today | `/sales/today` | `sales.use` | "18/50" called of target |
| | Inbox | `/sales/inbox` | `sales.use` | waiting for a reply (accent colour) |
| | People | `/sales/people` | `sales.use` | |
| | Companies | `/sales/companies` | `sales.use` | |
| | My numbers | `/sales/numbers` | `sales.use`, not the team's numbers | |
| Sales team | Team | `/sales/team` | `sales.see_all` | |
| | Numbers | `/sales/numbers` | `sales.numbers` or `sales.see_all` | |
| | Imports | `/sales/imports` | `sales.import` | |
| | Parked | `/sales/parked` | `sales.assign` | leads waiting |

A group's heading shows only when the person has more than one group. The rules are today's
(`mainLinks`, `salesLinks`, `seesTeamNumbers`), in one place.

Foot: the setup checklist (Part 3) while it has open items; the phone's state for people whose
calling is on ("Phone ready", "On a call 02:14", "Phone offline" with the reason on press); Ask
(when the helper is on for them); Notifications with the unread count; Settings (with the Admin's
"2 problems" mark); the person's name and role, opening Help, Sign out and, in a preview, "Leave
the preview".

### On a phone (under 768 px)

A 52 px top strip (brand, Find, the bell) and a bottom bar: the person's first three items and
More. More is a full-height sheet with every group, Settings, Help, Sign out. Counts show on the
bar's items. The bar hides while a dialog, a sheet or the on-screen keyboard is open.

### Who keeps today's top bar

A client's person (brand, bell, account), and the review room (Back, the item's name, versions)
for everyone. `TopBar.svelte` keeps those two forms and loses its menu form.

### Settings at its own addresses

Settings is a view of its own: the sidebar is replaced by the settings menu with "Back to app"
(the last page outside Settings, else the landing page).

| Group | Page | New address | Old address (redirects, with sub-paths and query) |
|---|---|---|---|
| You | Notifications | `/settings/notifications` | same |
| | Email and calendar (sales people: connect Google) | `/settings/email` | part of `/sales/settings/email` |
| Studio | People | `/settings/people` | `/admin/people` |
| | Roles | `/settings/roles` | `/admin/roles` |
| | Clients | `/settings/clients` | `/admin/clients` |
| | Calendar | `/settings/calendar` | `/admin/calendar` |
| Sales | Statuses, The day, Team, Calling, WhatsApp, Email templates, Team board, Reasons | `/settings/sales/<section>` | `/sales/settings/<section>` |
| System | Health (with Jobs, Notifications log, System details) | `/settings/health/…` | `/admin/health`, `/admin/jobs`, `/admin/notifications`, `/admin/system` |
| | AI helper | `/settings/ai-helper` | a block on `/admin/health` |
| | Audit | `/settings/audit` | `/admin/audit` |
| | Setup | `/settings/setup` | new |

`/settings` and `/admin` open the first page the person may see. Each group shows by today's
rights (`adminAccess`, `sales.settings`, `sales.calling_admin`). Every place that writes one of
these addresses is changed to the new one: `crates/notify/src/links.rs` and `facts.rs`, the
Google return address in `crates/api/src/routes/sales/google.rs`, `web/src/lib/assistant/context.ts`,
the walk-through catalogue, Help. The redirects stay for good.

## Part 2: every page, dialog and floating piece in the new layout

### Rules for every page

1. **Width.** Two widths only: wide (lists, tables, a project, Schedule, a lead) up to 1,120 px,
   and reading (forms, settings sections, Help, notifications) up to 720 px. Both start 32 px
   from the sidebar (16 px on a phone), so titles line up from page to page.
2. **Header.** One `PageHeader`: Back (detail pages), title, a quiet state beside it, the page's
   one main button at the right, other actions in "…".
3. **Sticky things** stick to the top of the window (there is no top bar under them): the
   `--top` offset is 0 beside the sidebar and 52 px on a phone. This touches the Schedule's
   header and name column, the plan table's header, the lead page's form, settings' Save bar.
4. **Lists that compare** (People, Companies, Team, Numbers, Projects, Parked, Admin people) get
   a heading row and a count; a filtered list says so and offers "Clear filters".
5. **Disabled main buttons** are grey with the reason beside them, never a dim orange.

### Floating and fixed pieces

| Piece | Rule in the new layout |
|---|---|
| Toasts | Bottom centre of the page area, not of the window; above the bottom bar and any action bar on a phone |
| Dialogs | Centred over the page area; a bottom sheet on a phone, covering the bottom bar (corrected 12 Dec 2026, R34; Find is a full-height sheet, R40) |
| Side panel (project details, versions, clients) | From the right; the page narrows; the sidebar folds while it is open under 1,440 px |
| Action bars (review column, plan table) and settings' Save bar | Stick to the bottom of the page area; on a phone they sit directly above the bottom bar |
| Call card and incoming-call card | Bottom right of the page area; in the calling layout with the queue column open, docked at the foot of the queue column (R44); on a phone a strip above the bottom bar; never over a row's button or a dialog's own buttons |
| Ask panel | Slides over the page from the right, as today; never moves the sidebar |
| Walk-through overlay | Unchanged; steps that point at a menu item point at the sidebar item, opening More first on a phone |
| Loading bar | Across the top of the page area |
| "You are offline / reconnecting" line | Top of the page area |
| Preview banner | Full width above everything, as today |
| First-sign-in WhatsApp notice | Top of the page area |
| Full-screen picture, video and 3D stage | Covers the sidebar too |
| Popovers, menus, date pickers, tooltips | Stay inside the window; a menu opened from the folded sidebar opens to the right of it |

### Every page

W = wide, R = reading. "Lists" means rule 4 above applies.

| Page | Width | What changes besides the shell |
|---|---|---|
| Home (studio) | W | "Client said…" becomes "Record the client's answer", kept in each row's "…" and in the project header; dots get words on hover and for screen readers |
| Projects | W | Lists: Project, Company, Next, Delivery, State; the Find box on Home is replaced by the sidebar's Find |
| New project | R | none |
| Project: Overview, Versions, Files, History, People | W | header's People button removed (the tab stays); "Not assigned · Assign"; the client note sits beside the plan; one word, "late" |
| Review room | full | unchanged (keeps its top bar); for a client, a one-line hint until the first comment: "Tap the picture where you want a change, or write a general comment." |
| Schedule | W | sticky rule 3; nothing else |
| My work | W | "late" for "overdue" |
| Notifications | R | stays as the full list; the bell's panel links to it |
| Help (3 pages) | R | every sentence about where things are is rewritten for the sidebar |
| Today | W | follow-up rows: try "2 of 5" and the first line of the last note; fresh rows: job title, company, local time when it differs; no "new", no "Unknown" pill; a phone row is one compact line with a round Call button |
| Lead | W | the calling layout (Part 4); "Next step" is a sentence; phone-offline says so |
| Inbox | W | two panes as today; one pane at a time on a phone |
| People | W | Lists: Name, Company, Next follow-up, Owner (lead), Status; "Any stage" for "Any lane"; the dot is replaced by the Status column |
| Companies, Company | W | Lists; the page's Name field is removed (the title is the name); "Add website" reads as a link |
| Team | W | columns Called, Pick-up, Meetings, Check |
| Numbers / My numbers | W | header words explained on hover; nothing else |
| Imports, Import | W | none |
| Parked | W | Lists |
| Settings: Notifications | R | the Email switch becomes the words "Always on" |
| Settings: Email and calendar | R | new page for a person's own Google connection |
| Settings: People | W | role shown as text with "Change role" in the row menu; "Has not signed in yet"; a search box |
| Settings: Roles, Role | W | sticky Save bar; the Admin role reads as fixed; other built-in roles are marked built-in and stay editable (corrected 12 Dec 2026, R47) |
| Settings: Clients, Calendar, Audit, Health | W / R | none beyond the shell |
| Settings: AI helper | R | its own page, same content |
| Settings: Sales > Statuses, The day, Team | R / W | none (redone on 10 and 11 Dec) |
| Settings: Sales > Calling | R | units inside the boxes ("15 seconds") |
| Settings: Sales > WhatsApp | W | each template a row (name, language, "the team can send it") with an edit panel; language by name; labels beside switches |
| Settings: Sales > Email templates | W | buttons that insert First name, Company, My name; a preview for a sample person |
| Settings: Sales > Team board | R | each rule a sentence with its numbers inside |
| Settings: Sales > Reasons | R | none |
| Settings: Setup | R | the checklist in full (Part 3) |
| Not found, error | R | keep the sidebar; "Back" and "Go to Home / Today" |
| Sign-in, code, unsubscribe | own | unchanged |
| Client: Home, Project, Files, History, People | own | unchanged, except "Ask for other dates" for "Something doesn't work" and a clear selected state on the date answer |
| Dev pages (`/dev/ui-kit` and the two harnesses) | W | get the shell; the kit page gains the sidebar's pieces |

### Dialogs (44 places open one)

All follow the dialog rule above. Each is opened in the tests at laptop and phone width and
checked: fully inside the window, its main button reachable, nothing behind it reachable, the
bottom bar hidden behind it. The families: review (approve, send, share, QC, rounds, request,
item strip), planning (assign, new date, extra round, note, crossing, consent, change, clash),
people and admin (invite, erase, redact, role change, move, person form), sales (book meeting,
onboard, cover, hand over, rep settings, status edit and delete, move), files (add files,
delivery list), and the shared confirm.

## Part 3: Find, the notifications panel, the setup checklist

**Find.** `Ctrl K` (and the Find item, and the magnifier on a phone) opens a box over the page.
Typing two or more letters lists, in groups of up to five: places (the person's own menu items,
matched in the page), projects (name, code), companies, people in sales (name, company, email,
number), and for people who manage them, studio people. One request, `GET /api/find?q=`, answers
with what the asking person may see by the database's own rules; nothing else can appear. Arrow
keys move, Enter opens, Escape closes. It is a way to jump, not a filter: lists keep their own
search boxes.

**Notifications panel.** The bell's existing panel (latest ten, mark read) opens from the
sidebar item, to its right, and as a sheet on a phone, with "See all notifications".

**Setup checklist.** For people who can act on an item, a small block in the sidebar's foot,
"Setup: 3 of 7", opening `/settings/setup`. Each item says what is missing, why it matters and
where to do it; items only the server's owner can fix say so plainly and name the setting.

| Item | Who sees it | Done when |
|---|---|---|
| Connect your Google account | sales people | their connection exists |
| Set up calling for each rep | `sales.calling_admin` | every active rep has a softphone; shows "2 of 3" |
| Calling is set up on the server | Admin | no required calling setting is missing (names only) |
| WhatsApp sends real messages | Admin | the provider is not the stand-in |
| Email notices are on | Admin | the server's email notices are on |
| Apollo is connected | `sales.import` | the key is present |
| The AI helper is ready | Admin | its key is present (the on/off switch is not a to-do) |
| Invite your team | `users.manage` | more than one active studio person |

A person can hide the block; it stays under Settings > System > Setup. `GET /api/setup` answers
only the items that person may see; it never returns a setting's value.

## Part 4: the calling layout

Opened from Today (a row's Call, a name, or Start calling), the lead page shows the queue as a
280 px column at its left: the sections of Today, the open lead marked, finished ones ticked, the
count "4 of 14". "Save and next" opens the next one and the column follows. A button folds the
column; the sidebar folds by itself under 1,500 px while the column is open. The address carries
`?queue=today`; a lead opened from anywhere else has no column. On a phone there is no column:
a line under the header says "4 of 14 · Next: Pooja Reddy".

If the browser phone is offline when Call is pressed, the page says "The phone is offline.
Reconnect, or call from your own phone." with both as buttons, instead of doing nothing.

## Part 5: the UI review's findings

All 27 findings of `ux-review/ux-pass-10-dec/UX-REVIEW.md` are in. 1 is already live. 2 to 6, 14
to 17, 19 to 25 and 27 are in the tables above; 7 to 9 are the shell itself; 10 to 13 are the
settings rows above; 18 is the AI helper's own page. 26: the People button's spoken name is
fixed with its removal; checkboxes are 24 px (the role editor's too); the client's comment
number chips are 24 px. Words, everywhere: "New lead" as the default name of the first status
(a studio that renamed it keeps its name), "late", "stage", "Record the client's answer",
"Has not signed in yet".

## What does not change

Who may see or do what; any address outside Settings; what a client sees, apart from the two
wording fixes and the review hint; the review room's layout; notifications' content apart from
their links; data. No one is signed out by the release.

## What must never happen

- A menu item for a page the person may not open, or no way to a page they may.
- A call cut, or an unsaved outcome lost, by moving around the new layout.
- A link in a message already sent landing on Not found.
- Find, the checklist or a count showing something the person could not see on its own page.
- A control hidden under the bottom bar, a sticky bar, the call card or a toast, at any width.
- The previous version failing on this release's database.

## Server changes

- `GET /api/me/nav-counts`, `GET /api/find`, `GET /api/setup`: read-only, each with the asking
  person's own rights.
- Link writers in `notify` and the Google return address move to the new settings addresses.
- One expand-only migration: search indexes that Find needs, and the first status's default
  label for studios that never renamed it. No table is dropped or renamed.
- `/api/me` is unchanged: there is no shell switch.

## Verification before the owner is asked to release

1. **The inventory walk.** Every row of the three tables above, for every role that can reach
   it (Admin, Lead Artist, Artist, Freelancer, client, Sales lead, rep, an Admin who takes
   leads, and a preview of each), at 390, 768, 1,280, 1,366 and 1,600 px: no sideways scroll, no
   accessibility violation, no browser error, no failed request, nothing covered. Screenshots
   kept in `ux-review/ui-redesign/`.
2. **Every dialog opened** at 1,366 and 390 px, as listed in Part 2.
3. **The controlling session looks at every screenshot** and clicks through the main journeys
   itself, then shows the owner the running result on this computer.
4. **Full suites:** all Rust tests, all unit tests, the whole browser suite, and the sales QA
   journeys at both widths.
5. **Old addresses:** every address in the redirect table, with a sub-path and a query string,
   as each role; and every link the notifier can write, followed.
6. **A call** survives the sidebar, Settings and back, Find, the calling layout's next and
   previous, and on a phone the More sheet.
7. **Rollback rehearsal:** the previous version's browser suite passes on a database migrated by
   this release.
8. **CI green** on the pull request, apart from the tests already known to be unreliable, each
   named in the pull request.

## Calls I made (correct any of them)

1. **Find jumps, it does not filter**, and it searches projects, companies, sales people, studio
   people and the menu's own places. Not comments, files or notes.
2. **The checklist names server settings by name only** and tells a non-owner plainly that the
   server's owner must set them.
3. **The calling layout appears only when the lead is opened from Today.**
4. **A person's own Google connection moves to Settings > You**; templates stay under Sales.
5. **The first status's default name becomes "New lead"** only where it is still "Unknown".
6. **Redirects from the old settings addresses stay for good.**
7. **The sidebar folds by itself** under 1,200 px, beside an open side panel under 1,440 px, and
   in the calling layout under 1,500 px.
8. **On a phone the bottom bar stays visible under action bars** (they stack), and hides only
   behind a dialog, a sheet or the keyboard.
9. **The rollback is the previous version**, kept safe by expand-only database changes and
   rehearsed before release.

## Left to the builder

Component names; the icon for each item; animation timings; how Find ranks within a group; the
exact SQL of the three read endpoints.
