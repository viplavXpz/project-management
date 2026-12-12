# The UI redesign in one release (draft pull request description)

Draft, 12 Dec 2026. Not opened: the owner's word comes first. Branch `claude/ui-redesign-99753c`.

Spec: `docs/superpowers/specs/2026-12-11-ui-redesign-design.md`. Plan: `docs/superpowers/plans/2026-12-11-ui-redesign.md`.

## What changes, in one paragraph

The top menu becomes a left sidebar for everyone on the studio and sales side (a top strip and a bottom bar with More on a phone). Settings gets its own addresses under `/settings/…`, with every old Admin and Sales settings address forwarding for good. Three new things: Find (Ctrl K), the setup checklist, and the calling layout for reps. Every page, dialog and floating piece was adapted to the new layout, and the UI review's 27 findings are in. A client's screens change in four small ways only; the review room keeps its layout.

## What a person will notice changed

**Admin**
- A sidebar on the left: Studio (Home, Projects, Schedule, My work), Sales (Today, Inbox, People, Companies), Sales team (Team, Numbers, Imports, Parked), with counts. Fold it to icons with the button at the top; it folds by itself on smaller screens.
- At the sidebar's foot: Setup ("Setup: 3 of 8" until the server is fully set up; can be hidden), Notifications, Settings (with Health's problem count), and your name and role.
- Settings is one place: You (Notifications, Email and calendar), Studio (People, Roles, Clients, Calendar), Sales (Statuses … Reasons), System (Health, AI helper, Audit, Setup). "Back to app" returns.
- Find: Ctrl K or the Find item jumps to a project, company, person, page or colleague.
- People in Settings: role as text with "Change role…" in the row menu; "Has not signed in yet"; a search above 20 people. Roles: the Admin role reads as fixed; Save stays at the bottom of the window.
- Home: "Record the client's answer" sits in each row's "…" menu and in the project header (no button on every row); the coloured dots have words.
- Old bookmarks to /admin/… open the right Settings page.

**Lead Artist**
- The sidebar with Home, Projects, Schedule, My work. Settings shows Notifications and Clients.
- Projects is a proper list (Project, Company, Next, Delivery, State) with a count; Home's own search box is gone (Find does that).
- A project: the People button in the header is gone (the People tab stays); "Not assigned · Assign"; the client note sits beside the plan; "late" everywhere.

**Artist**
- The sidebar with Home, Projects, Schedule, My work; Settings shows Notifications and Clients. Same project and Projects changes as the Lead Artist.

**Freelancer**
- The sidebar with My work and Projects; Settings shows Notifications. "late" instead of "overdue" in My work.

**Sales lead**
- The sidebar: Today, Inbox, People, Companies; Sales team: Team, Numbers, Imports, Parked.
- Team as columns (Called, Pick-up, Meetings, Check). People and Companies with a heading row, a count and "Clear filters"; "Any stage" instead of "Any lane"; the status in its own column instead of a dot.
- Sales settings under Settings > Sales, one page each, with plain sentences on the Team board, units inside the Calling boxes, WhatsApp templates as rows with an edit panel, Email templates with Insert buttons and a preview.
- Setup in the foot while their own items are open (connect Google, calling for each rep, Apollo).

**Sales rep**
- The sidebar: Today, Inbox, People, Companies, My numbers (on a phone: a bottom bar with Today, Inbox, People and More).
- Today's rows: job title and company for a new lead, "try 2 of 5" and the last note for a follow-up, their local time when it differs; no "new" or "Unknown" pill. The first status is called "New lead".
- The calling layout: opening a lead from Today shows Today's queue beside it ("2 of 14"), "Save and next" follows the queue, the call card sits at the foot of the queue. On a phone a line under the header says "3 of 14 · Next: …".
- When the browser phone is offline, Call says so and offers "Reconnect" (reloads the page) or "Call from my phone".
- "Next step" is a sentence ("Call back today at 3 pm").
- Connect Google moved to Settings > Email and calendar.

**Client**
- Unchanged apart from: "Ask for other dates" (was "Something doesn't work"), the date answer they picked looks picked, a hint in the review room until their first comment ("Tap the picture where you want a change, or write a general comment."), and larger comment number chips.

## Settings addresses (old addresses forward for good)

| New | Old (308 with sub-path and query) |
|---|---|
| /settings/notifications | same |
| /settings/email | /sales/settings/email with a query (a return from Google) |
| /settings/people, /settings/people/<id>/data | /admin/people… (/admin/people/invite → /settings/people?invite=1) |
| /settings/roles, /settings/roles/<id> | /admin/roles… |
| /settings/clients | /admin/clients |
| /settings/calendar | /admin/calendar |
| /settings/health (#jobs, #notifications, #system) | /admin/health, /admin/jobs, /admin/notifications, /admin/system |
| /settings/ai-helper | (was a block on Health) |
| /settings/audit | /admin/audit |
| /settings/sales/<section> | /sales/settings/<section> (/sales/settings/email without a query → templates) |
| /settings/setup | new |

A bare `/admin` opens the person's first admin page (307, it depends on the person); `/settings` opens their first Settings page.

## Server

- Migration 0091 (expand-only): trigram indexes on projects (name, code) and client companies (name); the first sales status "Unknown" becomes "New lead" where a studio never renamed it (and the seed function now seeds "New lead"). No table, column or function dropped or renamed.
- New read-only endpoints, each answering with the asking person's own rights: `GET /api/me/nav-counts`, `GET /api/find`, `GET /api/setup`.
- `/api/me` gains `role_name` (additive; the previous web ignores it). Today's rows gain `job_title` (additive).
- Every page address the server writes (notices, alerts, emails, the Google return) uses the new Settings addresses.
- Test builds only: sales jobs wait while the test seed wipes the database (fixes an intermittent 500 in browser runs; no change outside `test-endpoints`).

## Checks

One final pass on this machine (12 Dec 2026, HEAD 8517712, then the walk fixes 15d4650..1d02625):
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` (also with `test-endpoints`): clean. `npm run gen:api`: no diff. `npm run check`: 0 errors. `npx vitest run`: 1518 passed, 2 skipped. `scripts/ci-secret-scan.ps1`: 0 hits.
- `cargo test --workspace`: api `it` 1210 passed, 1 failed (live::sign_out_ends_the_stream_at_once, passes alone), 2 ignored; db `it` 600 passed, 2 failed (live_events::horizon_never_skips_out_of_order_commits passes alone; privacy::erasure_leaves_other_people_and_projects_alone depends on this local Postgres's text collation, untouched by this branch); storage conformance 12 failed (needs the Garage store; CI).
- Browser suite with the walk and dialogs (`UX_WALK=1`, 3 workers, 4.3 h): 811 passed, 58 failed, 89 skipped. 50 of the 58 were walk rows with findings; flaky, passing alone: fin-b:17, live-updates:79, :128, shell:823, review-room:430 (known unreliable). The walk's findings were then fixed (15d4650..1d02625: the planning dialogs at 390 open from the Schedule's list; 24 px targets; covered Numbers headers; the walk checks buttons in one pass; a preview no longer asks for what it cannot read) and the rows with findings re-run: clean at all five widths for Lead Artist, Artist, Sales lead, rep, previews, client and signed out; the Admin rows' only finding is the review room's `memory://` picture link (the in-memory test store; Garage in CI). Not re-run after the last fix: rep, preview_rep and preview_artist at 768-1600 (their 390 rows pass on the same code). Dialogs: about 100 cases, all pass after the fix.
- Screenshots: `ux-review/ui-redesign/` (1693 files from the final run plus the re-run rows).

Not run here: the production-build specs (need the Garage store; CI runs them); a real phone call (see "To try by hand").

## Rollback rehearsal (V3)

The previous version (main f0273df) ran its browser suite on a database migrated by this release: 678 tests, 583 passed, 10 failed, 85 skipped; alone, 7 of the 10 passed. The 3 left: `sales-people.spec.ts:80` and `:110` assert the old label "Unknown" (expected: the label is now "New lead"; green on a baseline database), and `joined.spec.ts:120` (red on the baseline too: the in-memory store's picture links). No blocker. By eye, Today, a lead and Statuses show "New lead" and work in the previous version.
Known rollback cost: notices and emails sent after the release link to `/settings/…`, which the previous version does not have (Not found); tell people to use the old address (e.g. `/admin/notifications`).

## To try by hand on the first real call day

1. With the browser phone Ready and idle, take the network away for 30 seconds, restore it, press Reconnect (the page reloads), ring the rep from another phone: exactly one tab rings and Answer works.
2. The same after pressing Reconnect twice.
3. With two tabs open, close the phone tab: the other becomes the phone and an incoming call rings there only.

## Rulings

R1-R48 are in the build ledger; the ones the owner should look at:
- Phone dialogs are bottom sheets covering the bottom bar (R34); Find is a full-height sheet (R40).
- In the calling layout the call card docks at the foot of the queue column (R44); where the queue sits while calling is open with the owner.
- Reconnect reloads the page (R46): the phone SDK cannot drop a phone inside a page.
- Only the Admin role reads as fixed; other built-in roles stay editable (R47).
- The phone bar shows the first three sidebar items (R22; choosing per role is open with the owner).
- The Admin's sidebar scrolls a little at 1366x768 while the setup block shows.
- Two rows are named "Notifications" in Settings (the page and the bell).
- The review room keeps its "Client said…" button (the room's layout is frozen); its dialog says "Record the client's answer".
- Pages start 32 px from the sidebar, left-aligned (spec rule 1).

## Existing assertions that changed

Only assertions that existed before this branch and were edited are listed (new tests are left out). Line numbers are as in the task reports. "Menu walk → goTo" means the test now reaches the page through the sidebar, bottom bar or More with the `nav.ts` helpers, because the top menu and the tab rows are gone.

### Rust tests

- `crates/api/tests/it/isolation.rs` (`me_lists_capability_keys_not_role_names`, about :355-390) — the raw `/api/me` text must not contain "Admin", "Lead", "Artist", "role_name" or `"role"` → the key list gains `role_name`, `role_name == "Admin"` is checked, and the same forbidden-words check runs over the payload with `role_name` removed — the person's own role name is now sent (R6, for the account button only); no role name may appear anywhere else, so the web still decides by capability keys. This test is narrowed on purpose.
- `crates/api/tests/it/sales/rep_screens.rs:54` — status_label "Unknown" → "New lead" — migration 0091 renames the seeded UNKNOWN status label (code unchanged).
- `crates/api/tests/it/sales/rep_screens.rs:400-401` — "Unknown → Future prospect" / from_label "Unknown" → "New lead → Future prospect" / "New lead" — same rename.
- `crates/api/tests/it/sales/rep_screens.rs:417` — "Unknown → Ring back", "Unknown" → "New lead → Ring back", "New lead" — same rename (a code-only entry reads today's names).
- `crates/api/tests/it/sales/statuses.rs:111` — label "Unknown" → "New lead" — same rename.
- `crates/api/tests/it/sales/statuses.rs:579` — status_label "Unknown" → "New lead" — same rename.
- `crates/api/tests/it/sales/journeys.rs:671` — "Unknown → Meeting scheduled" → "New lead → Meeting scheduled" — same rename.
- `crates/api/tests/it/sales/meetings.rs:103` — "Unknown → Meeting scheduled" → "New lead → Meeting scheduled" — same rename.
- `crates/api/tests/it/sales/people.rs:920` — "Unknown → Discovery call done" → "New lead → Discovery call done" — same rename.
- `crates/notify/src/links.rs` (`links` test) — AdminAlert link `/admin/notifications` → `/settings/health/notifications` — old address → new address.
- `crates/api/src/abuse.rs` (unit tests) — `/admin/people/{user}/data` → `/settings/people/{user}/data`, `/admin/audit?` → `/settings/audit?` — old address → new address.
- `crates/api/tests/it/watchdog.rs` — `/admin/jobs` → `/settings/health/jobs`, `/admin/system` → `/settings/health/system`, `/admin/audit?` → `/settings/audit?`, `/admin/people/{}/data` → `/settings/people/{}/data` — old address → new address.
- `crates/api/tests/it/sales/google_connect.rs` — every `/sales/settings?google=X#email` → `/settings/email?google=X` — the Google connection moved to Settings > You (the return table also gained rows; the old `/sales/settings/email` return is kept).
- Rust digest test (`digest.rs`) — "overdue by 4 days" → "late by 4 days", heading "Overdue" → "Late" — the words say Late everywhere (P5).
- Rust `fin_a` test — "overdue by 11 days" → "late by 11 days" — same words change.

### Web unit tests (vitest)

- `web/src/lib/sales/day/queue.test.ts:73,81` — fixture label and expected value "Unknown" → "New lead" — mirrors the renamed seed (the "never shows UNKNOWN" check no longer passes only on letter case).
- `web/src/lib/sales/day/queue.test.ts:61` — `callHref('p1')` `/sales/people/p1?call=1` → `/sales/people/p1?call=1&queue=today` — Today's Call opens the calling layout.
- `web/src/lib/sales/settings/sections.test.ts:13` — "Email and meetings" → "Email templates" — the section was renamed.
- `web/src/lib/settings` groups test (S1 brief) — `headings(settingsGroups(artist, '/settings/notifications'))` `['']` → `['You','Studio']` — the staff Artist holds project.create, which opens Clients (R11).
- `web/src/lib/admin/access.test.ts:10,28-29,35-39` — `/admin/…` → `/settings/…` — old address → new address.
- `web/src/lib/nav.test.ts:30-31,64-65` — `/admin/people|clients` → `/settings/people|clients` — old address → new address.
- `web/src/lib/sales/nav.test.ts:51` — `current('/sales/settings')` → `current('/settings/sales')` — old address → new address.
- `web/src/lib/sales/people/outcome.test.ts:141` — `/sales/settings/statuses` → `/settings/sales/statuses` (and `/settings/email` → null added) — old address → new address.
- `web/src/lib/sales/people/lead.test.ts:56` (source-text check) — parent `{ label: 'People', href: '/sales/people' }` → `queued ? { label: 'Today', href: '/sales/today' } : { label: 'People', href: '/sales/people' }` — in the calling layout the lead's parent is Today; the direct-open back link checks are unchanged.
- `web/src/lib/shell/sidebar.test.ts:195` — read the chip's text → reads the chip's `data-chip`; expected values unchanged — the number is now drawn by CSS (label-in-name fix, WCAG 2.5.3).
- `web/src/lib/shell/sidebar.test.ts` ("Settings mode starts with Back to app") — Health's expected name "Health" → "Health, 2 problems" — the problems mark moved onto the Health item.
- `web/src/lib/shell/sidebar.test.ts` (More, R28) — order "…, Leave the preview, Close" → "Close, …" (`controls(none)[0]` → `[1]`, `.slice(0, 2)` → `.slice(1, 3)`) — Close now comes first in More.
- `web/src/lib/sales/day/queue-feed.test.ts` ("a lead saved here comes back…") — data had 'a' done and expected `['a', true]` → 'a' not done, `f.saving('b')` called before the dropping read, expected `['a', false]` — the race it pins is now the save-time one (F3, this was F3's own test from the first round).
- `person-roles.test` (`move_leads_first`), `team-settings.test`, `Card.test` (`assistant_off`) — old sentences → the new Settings wording ("Settings > AI helper", "Team page", and so on) — the words no longer name the Admin menu or the top bar.
- `web/src/lib/admin/health.test.ts` — the `adminMenuLabel` test removed — the function was deleted with the old menu.
- `web/src/lib/nav.test.ts` — the `mainLinks` / `NavLink` tests removed — the old menu code was deleted (V2); `access.test` now checks the same rights through `adminAccess` / `firstAdminPage`.

### Browser specs (`web/tests/e2e/`)

- `ui-kit-redesign.spec.ts` (`top_bar_is_one_row_and_the_account_menu_signs_out` → `…_account_menu_opens`) — read the app's top bar with Main nav and Settings/Help/Admin items → checks the kit's TopBar sample (<= 56 px, account and Back targets >= 44, its menu has Sign out and runs it) — it had been failing since the sidebar shell; the app's top bar is gone, the kit sample remains for clients and the review room.
- `ui-kit-redesign.spec.ts` (`old_addresses…`) — Lead `/projects?archived=1` expected to land on `/?archived=1` → stays `/projects?archived=1` with the Projects heading — Projects is a real list now.
- `nav.ts:16-17` (`bottomBar`) — `[data-bottom-bar]` → `nav[data-bottom-bar]` — ActionBar and the review room's composer sheet carry the same attribute, so "no bottom bar in the review room" could never pass.
- `nav.ts:18-19` (`moreButton`) — added `includeHidden: true` — the bar is hidden while More is open, so the role lookup never resolved.
- `shell.spec.ts:147-151` (`expectHeadings`) — `toBeVisible()` straight away → the heading's group is scrolled into view first, then the same `toBeVisible()` — at 1366x768 the foot makes the sales lead's Settings menu longer than the window and "System" sits under the fade until Setup is in view.
- `shell.spec.ts:753-772` (#5, menu fits the window) — sign in, open `/`, `main.scroll <= 0`, every item in view, no `data-more-bottom` → the same three assertions with the Admin's setup block hidden, then with the block shown `scroll <= 38` (later `<= 36`, the foot's rows are 34) and `data-more-bottom` set when it scrolls — the Admin's foot gained a Setup row (+36 px), so at 1366x768 the main menu scrolls 27 px.
- `shell.spec.ts:753` title words — retitled to the new words — follows the test's new content.
- `sign-in.spec.ts:143-150` — `waitForRequest(/api/auth/google/start/)` → a main-frame navigation request to that path, the routed answer shown, and no `/api` `__data.json` — stricter, as asked in review.
- `sign-in.spec.ts:265` — old settings address → new address — old address → new address.
- `sales-calling.spec.ts:63,71,94,119,140,162,202` — `toContainText('Ready')` → `toContainText('Phone ready')` — the dock is the sidebar foot's phone row, whose words are "Phone ready".
- `sales-calling.spec.ts:124-125` — account menu → menuitem "Settings" → `openSettings(page)` — menu walk → goTo (the top menu is gone).
- `sales-calling.spec.ts:188-205` — "phone pill in the top bar at 390" → `openMore` and the More sheet's `phone-dock` reads "Phone ready", then Escape — R28 puts the phone state in More on a phone.
- `sales-shell.spec.ts:43-45` — Sales tab row `['Today','Inbox','People','Companies','Numbers']` → the sidebar links `['Today','Inbox','People','Companies','My numbers']` — the tab row is gone; the spec's table names the item "My numbers".
- `sales-shell.spec.ts:54-56` — the sales lead's tabs (with "Settings") → the sidebar's 8 items plus Settings as the foot's item — the tab row is gone.
- `sales-inbox.spec.ts:75-77,81,100,113` — the `inbox-count` badge → the sidebar Inbox item's accessible name ("Inbox", "Inbox, 1 …") — the count lives on the sidebar item (R16, R23).
- `sales-qa.spec.ts:488,497` — `inbox-count` badge → the sidebar Inbox item's name — same change (gated by SALES_QA, not run).
- `sales-qa.spec.ts` (four Sales-nav clicks; `/sales/settings` at about :310, :681, :859) — Sales nav click → `goTo`; `/sales/settings` → goTo Statuses in Settings / `/settings/sales` — menu walk → goTo; old address → new address (gated by SALES_QA, not run).
- `sales-qa.spec.ts:517,574,588,632` and `sales-team.spec.ts:112,124,129,141` — walk of the old "Sales" nav → goTo (P2 and P3 moved them) — menu walk → goTo.
- `sales-today.spec.ts:50` — URL `…(\?call=1)?$` → `…\?(call=1&)?queue=today$` — Start calling carries `?queue=today`.
- `sales-today.spec.ts:130-153` (menu list at :135-136) — `settings-menu` links with 'Email and meetings' → `settingsNav(page).locator('a[href^="/settings/sales/"]')` with the same eight names in the same order, 'Email and meetings' → 'Email templates' — the sales settings side menu is gone (menu walk → goTo) and the section was renamed.
- `sales-today.spec.ts` (fresh row) — `toContainText('new')` → no date text, no pill, no "Unknown" or "New lead" — the spec says a fresh row shows no "new"; `goto('/sales/settings/…')` → `/settings/sales/…`.
- `sales-wrap-up.spec.ts:148` — Sales nav link "Today" click → `goTo(page, 'Today')` — menu walk → goTo (the Sales tab row is gone).
- `sales-people.spec.ts:94,133` — timeline "Unknown → Call back" / "Unknown → Meeting scheduled" → "New lead → …" — the seeded label rename.
- `sales-team.spec.ts` (rep Numbers click) — click on Numbers → `goTo 'My numbers'`; the Team link count is read through `mainNav` — menu walk → goTo.
- `sales-team.spec.ts` ("tabs that do not fit are hinted") — removed and replaced by "the lead reaches Team, Numbers, Statuses through the bottom bar and More at 390" — the tab row it tested no longer exists.
- `sales-team.spec.ts:149` and `sales-settings.spec.ts` — `/sales/settings/<s>` → `/settings/sales/<s>` — old address → new address.
- `sales-settings.spec.ts` — each section's own h2 heading → exactly one heading with the section's name (the h1) — the layout h1 now names the section (P4).
- `sales-settings.spec.ts` (team board) — read `/api/sales/settings/lead` after saving 40/4/80/7/6 — new three-sentence board; the ratio 0.4 and the days, dials, late and fresh values are the same (P4).
- `sales-email-meetings.spec.ts:107-125` — "the sales lead connects Google" ran on the Sales settings and expected the "Email and meetings" heading → runs on `/settings/email` (h1 "Email and calendar", `google-connection`, URL `/settings/email?google=connected`); the templates check moved to `/settings/sales/email`, whose h1 is "Email templates" — the connection moved to Settings > You and the templates stay under Sales.
- `sales-email-meetings.spec.ts:130,174` — old address → new address.
- `sales-email-meetings.spec.ts:263-275` — axe on one page → axe on both pages — stricter.
- `planning.spec.ts:100,111-117` — Home's "Find a project" box narrows Running to Beta and Waiting to 0, "nothing like it" + Clear brings back 2 → Home has no such box (count 0); the sidebar's Find "bet" shows Beta under Projects; Escape; Running still 2 — Home's box is replaced by the sidebar's Find (F1).
- `planning.spec.ts` (Admin menu step; `/admin` for a Lead; "Nobody: assign") — account-menu click → `goTo(page,'Clients',{area:'Settings'})`; `/admin` for a Lead → `/settings/clients`; "Nobody: assign" → "Not assigned · Assign" — menu walk → goTo; old address → new address; new words.
- `planning.spec.ts:421,429,447,463,570` — old settings addresses → new addresses.
- `planning.spec.ts:516,521-527` — "a lead can open the admin area" clicking the account menu item "Admin" → goes through the Settings link; `/admin` for a Lead lands on `/settings/notifications`, not `/admin/clients`; `:525,:527` kept to test that old `/admin` lands on the first page and `/admin/people` is Not found for a lead — menu walk → goTo; old address → new address.
- `planning.spec.ts` ("Client said…" regex) — "Client said…" → "Record the client's answer" — the dialog is renamed.
- `admin.spec.ts` (every `open('/admin/…')` at :50, 80, 93, 116, 143, 160, 172, 188, 200, 221, 235, 268, 287, 293, 352-361, 374) — `/admin/…` → `/settings/…`; `/settings/ai-helper` added to the axe list — old address → new address.
- `admin.spec.ts:154` — `/admin\/people$/` → `/settings\/people$/` — old address → new address.
- `admin.spec.ts:283` (client-preview account menu) — `['Settings','Sign out']` → `['Settings','Sign out','Leave the preview']` — a preview adds "Leave the preview" to the menu (not run since S3).
- `admin.spec.ts:301-303` — the admin tab strip's "Roles" → `goTo(page, 'Roles', { area: 'Settings' })` — menu walk → goTo (the tab strip is gone).
- `admin.spec.ts:320` — `/admin\/roles\?side=studio/` → `/settings\/roles\?side=studio/` — old address → new address.
- `admin.spec.ts:331-338` ("old addresses") — `/admin/jobs|notifications|system` → `/admin\/health$/` became `/settings/health#<part>$`; `/admin` → `/admin\/people$/` became `/settings\/notifications$/` — the Health parts are anchors (R3) and `/admin` lands on the first Settings page.
- `admin.spec.ts` (`pickRole`) — combobox in the row → menu, dialog and a button; the row combobox text checks → row text — the People role control is now a dialog (P6).
- `admin.spec.ts` ("roles" tests) — Admin role: Name is read-only and the note says "The Admin role cannot be changed" — added with the fix wave; the Admin role is the one role that reads as fixed (R47).
- `admin-audit.spec.ts` — every `/admin/audit` → `/settings/audit` — old address → new address.
- `admin-health.spec.ts:39,172` — open and the Lead's 404 list → the new addresses — old address → new address.
- `admin-health.spec.ts:62,163` — h1 "System health" → "Health" — the page h1 was renamed (P7).
- `admin-health.spec.ts:87-89` — the dot on the initials (`account-mark`) and the account menu item "Admin, 2 problems" → the `settingsItem` named `/^Settings, 2 problems/` — the problems mark moved to the sidebar foot's Settings item.
- `admin-health.spec.ts:65-66,181-185` — `account-mark` count 0 → `settingsItem` accessible name `/^Settings$/`, and for the Lead no Health link in the Main nav and Health absent from the Settings nav — the old checks asserted nothing once the element was gone, so they were repaired (stricter; shown to fail when the mark was wrongly present).
- `settings-addresses.spec.ts` rows "System health" → "Health" (:62/:163 family) — the h1 was renamed.
- `settings-addresses.spec.ts:69` — each Sales settings page's heading "Sales settings" → the section's own name (Statuses, The day, Team, Email templates) — P4 made each h1 its own name.
- `settings-addresses.spec.ts:164` — h1 "Settings" → "Notifications" — the page is named for what it is (P6).
- `notify-settings.spec.ts:97` — h1 "Settings" → "Notifications" — same change.
- `notify-admin.spec.ts:35,44` — `/admin\/health$/` → `/settings\/health#notifications$/` — old address → new address (R3 anchor).
- `notify-admin.spec.ts:62-63` — click "Details" → expect `health-details` already visible — the anchor opens the details, and a click would have matched "Hide details" and closed them.
- `notify-admin.spec.ts:71` — old settings address → `/settings/health/notifications` — old address → new address.
- `assistant-chat.spec.ts:176-183` — the AI helper test opened `/admin/health` → opens `/settings/ai-helper`, title and axe label say Settings — the block left Health.
- `assistant-chat.spec.ts:217` — `/admin/people` → `/settings/people` — old address → new address.
- `assistant-chat.spec.ts` (top bar test id; Ask; People button) — studio top bar test id → `mainNav`; Ask pressed through More on a phone (`pressAsk`); the "People" button check → the Arjun person button on the milestone row — menu walk → goTo (no top bar); the project header lost its People button.
- `media-brief-delivery.spec.ts:218-219` — opened `/admin` and clicked the Admin nav's Health link → opens `/` and `goTo(page, 'Health', { area: 'Settings' })` — menu walk → goTo.
- `media-brief-delivery.spec.ts:317,334` — old addresses → `/settings/health/jobs` and the new addresses — old address → new address.
- `media-versions.spec.ts:339` (`review_page_phone_layout_at_375px`) — a lead's top bar with its menu links on the versions page → the phone's top strip height <= 56 and each bottom-bar word on one line — the top bar with menu links no longer exists there.
- `deep-links.spec.ts:72` — Lead's `/projects` expected `/` → expects `/projects`; the admin's `/admin` → `/settings/people`; jobs, notifications and system → `/settings/health` (with the part as the anchor); roles and invite → `/settings/...` — old addresses land on Settings and an Admin's first page is People (P5).
- `fx7-web-flow.spec.ts:58,85` — `/admin\/people/` → `/settings\/people`; `/admin/roles` → `/settings/roles`; exit-preview URL `/settings/people`; invite address — old address → new address.
- `decision-fixes.spec.ts:369`, `privacy.spec.ts:56,115,166,195`, `saves.spec.ts:326,364,382,390,406` — old settings page addresses → new addresses (same assertions; the old address was a 308 to the same page).
- `decision-fixes.spec.ts`, `record-decisions.spec.ts`, `final-review-client.spec.ts`, `review-room.spec.ts`, `review-status.spec.ts`, `studio-helpers.ts` — "Client said…" → "Record the client's answer" (dialog name, the final-files gate, regexes) — the studio's button was renamed (the review room's own bar button stays "Client said…").
- `studio-pages.spec.ts:51` — "Client said" on the row → in the "…" menu (clicks 4 → 5: menu plus item); Copy message by keyboard is the second item — a row no longer has a button for it.
- `joined.spec.ts`, `studio-helpers.ts`, `studio-pages.spec.ts` — the project header's People button → the People tab (`project-tab-people`); joined also asserts the button is gone — People moved to a tab.
- `my-work.spec.ts` — "Overdue" / "Overdue 1" / "1 day overdue" → "Late" / "Late 1" / "1 day late" — the words say Late.
- `saves.spec.ts` (the arrowing test) — rewritten for the dialog: nothing is sent by arrowing or picking; the button sends — the People role control is a dialog (P6).
- `ux-dialogs` "clients panel" — main control → first link or Close — the clients page moved and its panel has a different first control.
- `calling-layout.spec.ts` (the offline test, F3's own) — opens with `?call=1&queue=today` and checks nothing dials after Ready — follows the queue address.
- `setup.spec.ts` (F2's own) — titles → the new words; "a 44 px row" rounds the height (43.999996 at 390) — rounding only.

## Known unreliable tests

media-review.spec.ts:352, sharing.spec.ts:197, sharing.spec.ts:118, deep-links.spec.ts:72, my-work-fixes.spec.ts:162, decision-fixes.spec.ts:147, notify-settings.spec.ts:39, studio-pages.spec.ts:51, sales-calling.spec.ts:242, sales-team.spec.ts:203, review-room.spec.ts:430 (fails about 1 in 4 on the base too).

## Screenshots

`ux-review/ui-redesign/` (the walk and dialogs), `ux-review/ui-redesign/rollback/`.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
