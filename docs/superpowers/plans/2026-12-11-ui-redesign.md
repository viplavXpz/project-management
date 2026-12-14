# The UI Redesign in One Release: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One release that replaces the top menu with a sidebar for every studio and sales person, moves Settings to its own addresses, adds Find, the setup checklist and the calling layout, applies the UI review's 27 findings, and leaves no page, dialog or floating piece that was not adapted to the new layout.

**Architecture:** The signed-in layout draws a sidebar shell for the studio side and keeps `TopBar` for clients and the review room. The menu's rules live in one pure module built from today's rules. Settings pages move to `/settings/…` as real routes; the old addresses redirect for good. Three read-only endpoints (`/api/me/nav-counts`, `/api/find`, `/api/setup`) answer with the asking person's own rights. Database changes only add things, so the previous version still runs on the new schema and a rollback is a redeploy.

**Tech Stack:** Rust (Axum, sqlx), Postgres 18 with forced row-level security, SvelteKit / Svelte 5, Playwright, vitest.

**Spec:** `docs/superpowers/specs/2026-12-11-ui-redesign-design.md` (approved by the owner, 11 Dec 2026: "Approve, plan it"). Its tables (the sidebar's items, the settings addresses, the floating pieces, every page, the checklist's items) are part of this plan: a task that says "per the spec's table" means every row of it. The mock: `ux-review/sidebar-mock/index.html`. The review: `ux-review/ux-pass-10-dec/UX-REVIEW.md`.

## Global Constraints

- Owner: "all in 1 release", "nothing left behind or broken ui, no small part of the ui not thought about with the new layout", "Remove the old layout now", "extreme caution". One pull request. No push, merge or deploy without the owner's word.
- Every database change is expand-only: no table, column, function or value the previous version (main at `f0273df`) reads is dropped, renamed or changed in meaning. Task V3 proves it.
- No address outside Settings changes. Every old Settings address redirects (308) to its new one with its sub-path and query string, for good.
- Who may see or do what does not change. No one is signed out by the release.
- A client's screens change only as the spec's page table says. The review room keeps its layout.
- The phone dock, the reminders and the outcome host stay mounted for sales people on every page, as today; a call is never cut by navigation.
- Sizes: sidebar 236 px, folded 64 px; it folds by itself under 1200 px, beside an open side panel under 1440 px, and in the calling layout under 1500 px. Phone layout under 768 px: top strip 52 px, bottom bar with three items and More. Page widths: wide up to 1120 px, reading up to 720 px, both starting 32 px from the sidebar (16 px on a phone). Calling queue column 280 px. Tap targets at least 24 px; the bar's items and row buttons at least 44 px.
- Words: sentence case; "Settings", never "Admin", in menus and headings; "late" (never "over" or "overdue"); "stage" (never "lane") on screen; "Record the client's answer"; "Has not signed in yet"; "New lead"; a status by its name, never its code alone; counts are numbers, never "(3)".
- Only the shared kit's controls and tokens (`web/src/lib/ui`, `web/src/lib/theme`). No new colour or type token. No native `<select>` or unstyled checkbox (the guard test `no-native-controls.test.ts` stays green).
- Never read or print `deploy/.env`. Never start, restart or quit Docker Desktop; never start, stop or remove a container. Never use `git stash`. Tests never reach Google, Exotel, Meta or Apollo. `scripts/ci-secret-scan.ps1` before any push.
- One cargo run at a time per target directory; never edit Rust files while cargo runs.
- New migration: the next free number at build time (0091 on 11 Dec 2026), recorded in `MAIN_RELEASES` (`crates/db/tests/it/upgrade_order.rs`). Every new SECURITY DEFINER function pins `search_path`, is revoked from public and granted to `xp_app`, and is listed where `crates/db/tests/it/rls.rs` expects it.
- After any API change: `npm run gen:api` in `web/`, generated files committed.
- Test snippets name helpers in the style of the neighbouring tests. Where a helper does not exist, add it to the test support, never to production code. The assertions and their values are the requirement.

## Review Focus

1. **A link from a message already sent.** `/admin/roles/<id>`, `/sales/settings` with nothing after it, `/sales/settings/email?connected=1` coming back from Google while the release is going out, `/admin/people/<id>/data`. Each lands on the right new page for someone allowed, and on Not found (with the sidebar and a way out) for someone who is not. Pinned in Task S4.
2. **Something covered on a phone.** The bottom bar, an action bar, a toast, the call strip and the keyboard at once, on the outcome sheet, a settings page with its Save bar, and the plan table: every button can be tapped and the focused field is in view. Pinned in Tasks S5 and V1.
3. **Find, a count or the checklist showing what the page would not.** A rep finding a colleague's person; an Artist finding a sales company; a client calling the endpoints; Home's count differing from Home's list; a count staying stale after the thing is done. Pinned in Tasks A1 to A3.
4. **The calling queue moving under the rep.** The next lead was reshuffled away, parked or called by someone covering; the queue link opened the next day; Save and next on the last lead. Pinned in Task F3.
5. **The previous version on this release's database.** Pinned in Task V3.

---

# Part A: the server

### Task A1: counts for the sidebar

**Files:** create `crates/db/src/nav_counts.rs`; modify `crates/db/src/lib.rs`, `crates/api/src/routes/me.rs`; test `crates/api/tests/it/nav_counts.rs` (new; add to the `it` module list)

**Interfaces (produces):** `GET /api/me/nav-counts` → `{ home?: number, my_work?: number, today?: { called: number, target: number }, inbox?: number, parked?: number }`. A field is present only when the person has that sidebar item. Each number is read by the same function the page itself uses for its headline (Home's "N things need you", My work's open items, Today's "N of M called", the Inbox's waiting count, Parked's list length), under `with_user`, never by a second query that could drift.

- [ ] **Step 1: Failing tests**

```rust
#[sqlx::test]
async fn each_person_gets_only_the_counts_of_their_own_items(pool: PgPool) {
    assert_eq!(keys(counts(&t.rep_a).await), ["inbox", "today"]);
    assert_eq!(keys(counts(&t.sales_lead).await), ["inbox", "parked", "today"]);
    assert_eq!(keys(counts(&t.artist).await), ["home", "my_work"]);
    assert_eq!(counts(&t.client).await, json!({}));
}
#[sqlx::test]
async fn a_count_is_the_number_its_page_shows(pool: PgPool) {
    // studio fixture with 5 things needing the Admin: counts.home == the length of GET / home data's "needs you"
    // sales fixture: rep A called 2 of target 50 → today == {"called":2,"target":50}; one lead parked → lead's parked == 1
    // after the parked lead is brought back → parked == 0
}
```

- [ ] **Step 2:** `cargo test -p api --test it nav_counts` fails (404). **Step 3:** implement. **Step 4:** run again plus `isolation`; pass. **Step 5:** `npm run gen:api`; commit.

### Task A2: Find

**Files:** create `crates/db/migrations/0091_ui_redesign.sql`, `crates/db/src/find.rs`, `crates/api/src/routes/find.rs`; modify the router, `crates/db/tests/it/upgrade_order.rs`; test `crates/api/tests/it/find.rs`, `crates/db/tests/it/find.rs`

**Interfaces (produces):**
- `GET /api/find?q=<text>` → `{ projects: [{ id, name, code, company }], companies: [{ id, name, kind: "sales" | "client" }], people: [{ id, name, company, status_label }], staff: [{ id, name, role }] }`, at most 5 per group, best match first (a name that starts with the text before one that contains it). `q` is trimmed; under 2 characters answers every group empty; over 80 characters is 422. Clients get 404.
- `projects`: what the person's project list shows. `companies`: clients for the studio side; sales companies for a sales reader, by the sales row rules. `people`: `app.sales_people` by name, company name, email or a number's digits, by the sales row rules. `staff`: only for `users.manage`.
- Migration 0091, expand-only: trigram indexes on `lower(name)` of `app.projects` and `app.sales_people` (companies have one), and the label change of Task P8. Nothing else.

- [ ] **Step 1: Failing tests**

```rust
#[sqlx::test]
async fn find_answers_only_what_the_asker_could_open(pool: PgPool) {
    // "anita" (rep A's lead): rep A → 1 person; rep B → 0; sales lead → 1; an Artist → people == [] and companies has no sales company
    // "kestrel" (a client with a project): Lead Artist → 1 company kind "client" and its projects; rep A → the client by name only
    // a project the Artist is not on is not in the Artist's projects
    // staff: Admin searching "ravi" → 1; rep searching "ravi" → staff == []
    assert_eq!(t.call(Method::GET, "/api/find?q=anita", &t.client, None).await.status(), 404);
}
#[sqlx::test]
async fn find_ranks_and_limits(pool: PgPool) {
    // 7 people named "Arun …": 5 come back; "Arun Das" (starts with) is before "Varun Mehta" (contains) for q=arun
    // q="a" → every group empty; q of 81 characters → 422; q="  ANITA  " equals q="anita"
    // q="98765" finds the person whose number contains those digits
}
```

- [ ] **Steps 2 to 5:** fail, implement (every query under `with_user`; no definer function), pass with `cargo test -p api --test it find` and `cargo test -p db --test it find upgrade_order rls`, `gen:api`, commit.

### Task A3: the setup checklist

**Files:** create `crates/api/src/routes/setup.rs`, `crates/domain/src/setup.rs`; test `crates/api/tests/it/setup.rs`, unit tests in `crates/domain/src/setup.rs`

**Interfaces (produces):** `GET /api/setup` → `{ items: [{ id, label, done, detail, href, owner_only }] }` with the eight items of the spec's table, each present only for people the table names. `detail` is a sentence ("2 of 3 reps are set up", "Missing on the server: EXOTEL_VOIP_API_KEY"); it holds setting names, never values. `owner_only` marks items only the server's owner can fix. `href` is the page that fixes it, or null. Ids: `google`, `calling_reps`, `calling_server`, `whatsapp_real`, `email_notices`, `apollo`, `ai_helper`, `invite_team`.

- [ ] **Step 1: Failing tests**

```rust
#[sqlx::test]
async fn each_person_sees_only_their_items(pool: PgPool) {
    assert_eq!(ids(&t.rep_a).await, ["google"]);
    assert_eq!(ids(&t.sales_lead).await, ["google", "calling_reps", "apollo"]);
    assert_eq!(ids(&t.admin).await, ["google", "calling_reps", "calling_server", "whatsapp_real", "email_notices", "apollo", "ai_helper", "invite_team"]);
    assert_eq!(ids(&t.artist).await, Vec::<String>::new());
    assert_eq!(t.call(Method::GET, "/api/setup", &t.client, None).await.status(), 404);
}
#[sqlx::test]
async fn items_follow_the_facts(pool: PgPool) {
    // test server: calling runs on the fake → calling_server.done == true; with a softphone for 1 of 2 reps
    // calling_reps.done == false and detail == "1 of 2 reps are set up"; after the second → done
    // whatsapp_real.done == false with WHATSAPP_PROVIDER=fake, owner_only == true
}
#[test]
fn details_never_carry_a_value() { /* domain: built from names only; a value passed in by mistake is not in the output */ }
```

- [ ] **Steps 2 to 5:** as above.

### Task A4: links written by the server

**Files:** `crates/notify/src/links.rs`, `crates/notify/src/facts.rs`, `crates/api/src/routes/sales/google.rs`; tests beside each (`crates/notify/tests`, `crates/api/tests/it/sales/google*.rs`)

- [ ] Failing tests first: every link the notifier can write is listed in one test and none starts with `/admin` or `/sales/settings`; the Google return lands on `/settings/email?connected=1` (and the old return address still works through Task S4's redirect, for a person who left for Google before the release). Implement, run `cargo test -p notify` and the sales Google tests, commit.

---

# Part S: the shell

### Task S1: the menu's rules

**Files:** create `web/src/lib/shell/items.ts`, `items.test.ts`. Read: `web/src/lib/nav.ts`, `web/src/lib/sales/nav.ts`, `web/src/lib/admin/access.ts`, `web/src/lib/sales/settings/sections.ts`.

**Interfaces (produces):**

```ts
export interface NavItem { id: string; label: string; href: string; icon: string; current: boolean; count?: 'home' | 'my_work' | 'today' | 'inbox' | 'parked' | 'notifications' }
export interface NavGroup { heading: string; items: NavItem[] }
export function mainGroups(me: Me, path: string, hasWork: boolean): NavGroup[];
export function settingsGroups(me: Me, path: string): NavGroup[];   // You, Studio, Sales, System
export function inSettings(path: string): boolean;                   // /settings and below
export function barItems(groups: NavGroup[]): NavItem[];             // the first three
export function brandName(groups: NavGroup[]): 'Xperienz' | 'Xperienz Sales';
export function backFromSettings(lastOutside: string | null, me: Me): string;
export function oldSettingsAddress(path: string): string | null;     // the redirect table, pure
```

Rules: the spec's sidebar table and settings table, row for row. Built by calling `landing`, the rules inside `mainLinks`, `salesLinks`, `seesTeamNumbers`, `adminAccess`, `adminTabs` and `settingsSections`; those modules are then reduced to what `items.ts` still needs (Task V2 deletes the rest).

- [ ] **Step 1: Failing tests**

```ts
test('a rep: five items, no heading, Xperienz Sales', () => {
	const g = mainGroups(rep, '/sales/today', false);
	expect(g.map((x) => x.heading)).toEqual(['']);
	expect(labels(g)).toEqual(['Today', 'Inbox', 'People', 'Companies', 'My numbers']);
	expect(brandName(g)).toBe('Xperienz Sales');
});
test('a staff Artist: Home, Projects, Schedule, My work', () => expect(labels(mainGroups(artist, '/', true))).toEqual(['Home', 'Projects', 'Schedule', 'My work']));
test('a Freelancer: My work, Projects', () => expect(labels(mainGroups(freelancer, '/my-work', true))).toEqual(['My work', 'Projects']));
test('an Admin: Studio, Sales, Sales team', () => expect(mainGroups(admin, '/', false).map((x) => x.heading)).toEqual(['Studio', 'Sales', 'Sales team']));
test('a sales lead: sales group without a heading is not allowed when there are two', () =>
	expect(mainGroups(salesLead, '/sales/today', false).map((x) => x.heading)).toEqual(['Sales', 'Sales team']));
test('settings groups by person', () => {
	expect(headings(settingsGroups(artist, '/settings/notifications'))).toEqual(['']);
	expect(labels(settingsGroups(rep, '/settings/email'))).toEqual(['Notifications', 'Email and calendar']);
	expect(headings(settingsGroups(salesLead, '/settings/sales/statuses'))).toEqual(['You', 'Sales', 'System']); // System: Setup only
	expect(headings(settingsGroups(admin, '/settings/people'))).toEqual(['You', 'Studio', 'Sales', 'System']);
});
test('the open item is the longest match', () => {
	expect(current(mainGroups(admin, '/projects/abc/versions', false))).toEqual(['/projects']);
	expect(current(mainGroups(admin, '/sales/people/abc', false))).toEqual(['/sales/people']);
	expect(current(settingsGroups(admin, '/settings/roles/abc'))).toEqual(['/settings/roles']);
});
test('every old settings address has its new one', () => {
	expect(oldSettingsAddress('/admin/people')).toBe('/settings/people');
	expect(oldSettingsAddress('/admin/people/abc/data')).toBe('/settings/people/abc/data');
	expect(oldSettingsAddress('/admin/roles/abc')).toBe('/settings/roles/abc');
	expect(oldSettingsAddress('/admin/jobs')).toBe('/settings/health/jobs');
	expect(oldSettingsAddress('/admin')).toBe('/settings');
	expect(oldSettingsAddress('/sales/settings')).toBe('/settings/sales');
	expect(oldSettingsAddress('/sales/settings/day')).toBe('/settings/sales/day');
	expect(oldSettingsAddress('/sales/settings/email')).toBe('/settings/sales/email');
	expect(oldSettingsAddress('/sales/today')).toBeNull();
});
test('back from settings', () => {
	expect(backFromSettings('/sales/people', rep)).toBe('/sales/people');
	expect(backFromSettings(null, rep)).toBe('/sales/today');
	expect(backFromSettings('/settings/roles', admin)).toBe('/');
});
```

- [ ] **Steps 2 to 4:** fail, implement, pass, commit.

### Task S2: the pieces

**Files:** create in `web/src/lib/shell/`: `Sidebar.svelte`, `SidebarItem.svelte`, `SidebarFoot.svelte`, `BottomBar.svelte`, `MoreSheet.svelte`, `TopStrip.svelte`, `fold.svelte.ts`, `counts.svelte.ts`, `last-outside.svelte.ts`, with `fold.test.ts`, `counts.test.ts`, `sidebar.test.ts`; modify `web/src/lib/sales/calls/PhonePill.svelte`, `web/src/lib/assistant/AskButton.svelte`, `web/src/lib/notify/NoticeBell.svelte` (each gains a `row` form; `NoticeBell`'s panel opens to the right of the sidebar and as a sheet on a phone, with a "See all notifications" link), `web/src/lib/ui/icons.ts`, `web/src/routes/(app)/dev/ui-kit/+page.svelte` (the pieces shown in the kit)

**Interfaces (produces):** `<Sidebar groups mode brand person role account folded onfold backHref counts />`; `<BottomBar items counts onmore />` (carries `data-bottom-bar`, so toasts lift over it); `<MoreSheet groups settings account bind:open />`; `fold: { folded, toggle(), watch(width, { panelOpen, calling }) }` stored in `localStorage['xp.sidebar.folded']`; `counts: { value: NavCounts, refresh() }` (one read per page load, again on the live hints `work`, `sales_board`, `sales_today`, `sales_inbox`, `notices`; a failed read shows no count).

Fixed by the tests: one `nav` named "Main" or "Settings"; exactly one `aria-current="page"`; every item a link with its name kept when folded (tooltip with the name; a count as a dot with the number in the accessible name, "Inbox, 2"); fold button named "Fold the sidebar" / "Open the sidebar" and keeping focus; settings mode starts with the link "Back to app"; the foot's order: setup (when it has open items), phone (calling on), Ask (helper on), Notifications, Settings, the account button "{name}, {role}"; the bottom bar hides while `html[data-dialog-open]` or the keyboard is up (the rule `ActionBar` uses).

- [ ] **Step 1:** failing unit tests for `fold` (1100 folds; 1400 reopens after an auto fold; a manual fold at 1400 survives 1300; `panelOpen` under 1440 folds and returns; `calling` under 1500 folds and returns), `counts` (a failed read leaves `{}`; a hint refreshes once per burst) and `sidebar.test.ts` (the facts above for the Admin's groups, folded and open).
- [ ] **Steps 2 to 4:** fail, build, `npm run check` and vitest pass, commit.

### Task S3: the layout

**Files:** `web/src/routes/(app)/+layout.svelte`, `web/src/lib/ui/TopBar.svelte` (keeps the client form and the focused form; the menu form and its props go), `web/src/routes/(app)/sales/+layout.svelte` (the tab row goes), `web/src/lib/theme/tokens.css` and `ui-kit.css` (`--top`, the two page widths), `web/src/routes/(app)/+error.svelte`

Rules:
- Studio side, not a `topBar` page: `html[data-shell="sidebar"]`; `Sidebar` (or `TopStrip` + `BottomBar` under 768 px); `main#main` beside it. Client side or a `topBar` page: `html[data-shell="top"]` and today's `TopBar`.
- `--top` is `0px` under `[data-shell="sidebar"]` at 768 px and wider, `52px` below; every `position: sticky` that used `var(--top)` keeps using it. Check each: `Timeline.svelte`, `TimelineRow.svelte`, `Bar.svelte`, `PlanTable.svelte`, `ui-kit.css`, `ClientSaid.svelte`, the lead page's form, `SettingsFoot.svelte`.
- Page width: `.content` takes `--page-max: 1120px` by default; a page that returns `{ width: 'read' }` from its load (settings sections, Help, Notifications, New project, errors) gets 720 px. Both start 32 px from the sidebar (16 px on a phone); nothing is centred.
- The skip link stays first; the preview banner stays above everything.
- Not found and error pages keep the shell and offer "Back" and the person's landing page by name ("Go to Today").

- [ ] Write the shell tests of Task V1 first and see them fail; implement; `npm run check`; commit.

### Task S4: Settings at its own addresses

**Files:**
- Create under `web/src/routes/(app)/settings/`: `+layout.svelte`, `+layout.server.ts`, `+page.server.ts`, and the pages `people/`, `people/[id]/data/`, `people/invite/`, `roles/`, `roles/[id]/`, `clients/`, `calendar/`, `health/`, `health/jobs/`, `health/notifications/`, `health/system/`, `audit/`, `ai-helper/`, `setup/`, `email/`, `sales/+page.server.ts`, `sales/[section]/`
- Move (with `git mv`, then fix imports): each page from `routes/(app)/admin/**` and `routes/(app)/sales/settings/**` to its new folder; their loads keep their rights checks unchanged
- Replace: `routes/(app)/admin/[...rest]/+page.server.ts` and `routes/(app)/sales/settings/[...rest]/+page.server.ts`, each a load that answers `redirect(308, oldSettingsAddress(path) + url.search)`. One exception, for a person coming back from Google: `/sales/settings/email` with any query string goes to `/settings/email` with that query (the connection lives there now); without a query it goes to the templates page.
- Modify: `web/src/lib/admin/access.ts`, `web/src/lib/sales/settings/sections.ts` (addresses; "Email and meetings" is named "Email templates" there, the connection moves out), `web/src/lib/sales/google/EmailSettings.svelte` (split: `GoogleConnection.svelte` for Settings > You, templates stay), `web/src/lib/assistant/context.ts`, `web/src/lib/guides/catalogue.ts`, every file the grep `"/admin\|/sales/settings"` finds in `web/src`
- Test: `web/tests/e2e/settings-addresses.spec.ts` (new)

- [ ] **Step 1: Failing browser test**

```ts
const MOVES: [string, string][] = [
	['/admin', '/settings/people'], ['/admin/people', '/settings/people'], ['/admin/roles', '/settings/roles'],
	['/admin/clients', '/settings/clients'], ['/admin/calendar', '/settings/calendar'], ['/admin/health', '/settings/health'],
	['/admin/audit?action=user.invited', '/settings/audit?action=user.invited'], ['/admin/jobs', '/settings/health/jobs'],
	['/sales/settings', '/settings/sales/statuses'], ['/sales/settings/day', '/settings/sales/day'],
	['/sales/settings/email', '/settings/sales/email'], ['/sales/settings/email?connected=1', '/settings/email?connected=1']
];
test('old settings addresses land on the new ones', async ({ page }) => {
	// as the Admin: for each pair, page.goto(old) ends at new with the page's own heading visible
	// plus /admin/roles/<a real role id> → /settings/roles/<id>, and /admin/people/<a real id>/data → /settings/people/<id>/data
});
test('someone without the right gets Not found, with the sidebar and a way out', async ({ page }) => {
	// a rep on /admin/people and on /settings/people: the Not found page, navigation "Main" present, "Go to Today" works
});
test('no page links to an old settings address', async ({ page }) => {
	// on every page of the walk (Task V1) no <a href> starts with /admin or /sales/settings
});
```

- [ ] **Steps 2 to 4:** fail, move and redirect, pass together with `admin*.spec.ts` and `sales-settings.spec.ts` (their addresses updated through `nav.ts`, Task V2), commit.

### Task S5: floating and fixed pieces

**Files:** `web/src/lib/ui/Toaster.svelte`, `Dialog.svelte`, `SidePanel.svelte`, `ActionBar.svelte`, `NavProgress.svelte`, `web/src/lib/sales/calls/CallCard.svelte`, `IncomingCard.svelte`, `web/src/lib/sales/settings/SettingsFoot.svelte`, `web/src/lib/notify/WhatsAppNotice.svelte`, the live-status line, `web/src/lib/assistant/Panel.svelte`, `web/src/lib/ui/Menu.svelte` / `Popover.svelte` (side for the folded sidebar); test `web/tests/e2e/floating.spec.ts` (new)

Rule: the spec's "Floating and fixed pieces" table, row for row. One CSS variable, `--page-left` (the sidebar's current width, `0px` on a phone and in the top shell), set on `html` by the layout; pieces that centre or stick use it instead of the window's edge. Dialogs set `html[data-dialog-open]`.

- [ ] **Step 1: Failing browser test** (`floating.spec.ts`), at 1366x768 and 390x844:

```ts
// a toast's centre is the centre of main#main (± 2 px), not of the window, with the sidebar open and folded
// a dialog's centre likewise; at 390 px it covers the bottom bar (the bar is not reachable)
// with a side panel open at 1366 px the sidebar is folded; closing it reopens it
// on /settings/sales/day at 390 px: the Save bar's bottom edge equals the bottom bar's top edge; both buttons reachable
// on Today at 390 px during a fake call: the call strip sits above the bottom bar; every row scrolled to the end is reachable
// the plan table's action bar at 390 px sits above the bottom bar; a toast shown then is above both
// the loading bar starts at the page area's left edge
// a menu opened from the folded sidebar's account button is fully inside the window
```

(`reachable(locator)` is the helper in `sales-calling.spec.ts`; move it to `web/tests/e2e/reach.ts`.)

- [ ] **Steps 2 to 4:** fail, implement, pass, commit.

---

# Part F: the new features

### Task F1: Find

**Files:** create `web/src/lib/shell/Find.svelte`, `find.ts`, `find.test.ts`; modify `Sidebar.svelte`, `TopStrip.svelte`, the Home page (its "Find a project" box goes); test `web/tests/e2e/find.spec.ts`

**Interfaces (produces):** `places(groups, settings, q): NavItem[]` (the person's own menu items whose label starts with or contains `q`); `flat(result, places): FindRow[]` (the order of the list: Places, Projects, Companies, People, Staff; a group with nothing is left out); `hrefOf(row)`.

Behaviour: `Ctrl K` (`Cmd K` on a Mac) and the Find item open a dialog with one field, placeholder "Find a project, company, person or page". Two letters or more ask `/api/find` after 150 ms without typing; an older answer never replaces a newer one. Arrow keys move through `flat`, Enter opens, Escape closes and returns focus. Nothing found: "Nothing matches “{q}”." A failed request: "Find is not answering. Try again."

- [ ] Failing unit tests (`places` for a rep typing "pe" → People only; `flat` order and group omission; a stale answer is dropped), failing browser test (rep A types "ani", sees Anita under People, presses Enter, lands on her page; types "numbers", Enter lands on `/sales/numbers`; an Artist typing a sales person's name sees "Nothing matches"); implement; pass; commit.

### Task F2: the setup checklist

**Files:** create `web/src/lib/shell/SetupBlock.svelte`, `web/src/lib/setup/{Checklist.svelte,setup.ts,setup.test.ts}`, `web/src/routes/(app)/settings/setup/+page.svelte` and its load; test in `web/tests/e2e/shell.spec.ts`

Words: the block reads "Setup: {done} of {total}" with a thin progress line; pressing it opens `/settings/setup`. The page: title "Setup", one row per item with a tick or an open circle, the item's `detail` under it, and its link named for the place ("Open Calling"). An `owner_only` item says "Only the person who runs the server can change this." and has no link. Its menu offers "Hide from the sidebar" (kept in `localStorage['xp.setup.hidden']`); the page then shows "Show in the sidebar". With nothing open the block is not drawn. A person whose only item is `google` (a rep) gets no Setup page in the menu: their block reads "Connect your Google account" and opens `/settings/email`. The Setup item under Settings > System shows for holders of `sales.settings`, `users.manage` or `settings.manage`.

- [ ] Failing unit tests (`progress(items)`; `visible(items, hidden)`), then the browser test (a sales lead sees "Setup: 1 of 3"; a rep with Google connected sees no block; hiding it removes it and the page offers to show it again); implement; pass; commit.

### Task F3: the calling layout

**Files:** create `web/src/lib/sales/day/QueueColumn.svelte`, `queue.ts`, `queue.test.ts`; modify `web/src/routes/(app)/sales/people/[id]/+page.svelte` and its load, `web/src/lib/sales/day/TodayQueue.svelte` (its links carry `?queue=today`), `web/src/lib/sales/people/OutcomeForm.svelte` (Save and next asks `queue.ts` for the next), the phone-offline message in `web/src/lib/sales/calls/`; test `web/tests/e2e/calling-layout.spec.ts`

**Interfaces (produces):** `queueOf(today): QueueRow[]` (Today's sections flattened in Today's order, each `{ id, name, company, section, done }`); `position(queue, id): { index: number, total: number, next: QueueRow | null }` (next = the first not-done row after `id`, else the first not-done row before it, else null); `queueLine(position): string` ("4 of 14 · Next: Pooja Reddy", or "14 of 14 · Last one").

Behaviour: with `?queue=today` the page shows `QueueColumn` (280 px) at its left; the open lead is marked (`aria-current`); done rows are ticked. The column is refetched on the hints Today listens to, so a lead that was reshuffled, parked or called by a covering colleague leaves it; if the open lead is no longer in the queue the column says "This lead is no longer in today's list." and Save and next goes to the first lead not done. After the last one: "That was the last one for today." and a link back to Today. A queue link opened on a later day shows today's queue. Under 768 px there is no column: `queueLine` shows under the header. A fold button hides the column for the session. Pressing Call with the browser phone offline shows "The phone is offline. Reconnect, or call from your own phone." with the buttons "Reconnect" and "Call from my phone".

- [ ] **Step 1: Failing tests**

```ts
// queue.test.ts
expect(position(q14, q14[3].id)).toMatchObject({ index: 4, total: 14, next: q14[4] });
expect(position(lastOpenOnly, lastOpenOnly.at(-1)!.id).next).toBeNull();
expect(position(q14, 'gone')).toMatchObject({ index: 0, total: 14, next: q14.find((r) => !r.done) });
expect(queueLine({ index: 4, total: 14, next: { name: 'Pooja Reddy' } as QueueRow })).toBe('4 of 14 · Next: Pooja Reddy');
// calling-layout.spec.ts
// from Today, Call on the second row: the lead opens with ?queue=today, the column lists Today's rows, row 2 is current
// Save and next (no answer) → row 3 opens, row 2 is ticked, the count reads "3 of N"
// the sales lead parks row 4 in another browser: within the live refresh the column no longer lists it
// at 390 px: no column; the line "3 of N · Next: …" is under the header
// phone offline (fake softphone unregistered), press Call: the sentence and its two buttons show; nothing is dialled
// opened from People (no ?queue): no column
```

- [ ] **Steps 2 to 4:** fail, implement, pass together with `sales-today.spec.ts`, `sales-wrap-up.spec.ts`, `sales-calling.spec.ts`, commit.

---

# Part P: every page

Each task: the page table's rows for those pages, the review's finding numbers in brackets. Each starts by changing or adding the unit and browser tests named, seeing them fail, then the change, then the page walked at 390, 1280 and 1366 px.

### Task P1: shared patterns
`web/src/lib/ui/List.svelte` gains an optional `columns` heading row (labels aligned to `ListRow`'s columns, hidden under 768 px), a `filtered` note and a "Clear filters" action; `ListRow` gains named columns so headings and cells share one template; `.btn[aria-disabled]` for a main button is grey (finding 24) with `ActionButton`'s reason beside it; checkboxes are 24 px (26). `PageHeader` is the only header in use: replace any hand-made `h1` row (grep `<h1` in `web/src/routes`). Tests: `ui-kit.spec.ts` gains the heading row, the disabled look (computed background is not the accent's) and the 24 px box.

### Task P2: the rep's pages [2, 3, 4, 5, 6]
Today's rows per the page table (`web/src/lib/sales/day/TodayQueue.svelte`, `today.ts`: `rowDetail(row, repZone)` → "Lumen Audio · try 2 of 5 · “Liked the mixer film.”" / "Head of Marketing · Brightleaf Appliances · 2:40 pm their time"); the lead's Next step sentence (`web/src/lib/sales/people/lead.ts`: `nextStep` returns "First call", "Call back today at 3 pm", "Call back on Fri 11 Dec", "Meeting on Fri 11 Dec, 9:00 am", "Try 3 of 5, due today", "Closed: Not interested"); People with heading row, count, "Any stage", Clear filters, no dot (`PeopleList.svelte`, `filters.ts`); Companies list and the company page without its Name field. Unit tests give the exact strings above for fixed inputs.

### Task P3: the sales lead's pages [14]
Team as columns Called ("18 of 50"), Pick-up ("12%"), Meetings ("2"), Check (`TeamBoard.svelte`, `board.ts`: `repDetail` goes, `repColumns(rep)` comes); Parked and Numbers per the table (header words get a `Tooltip`: Pick-up rate "Answered calls out of people called", Not going ahead "Leads closed for a reason other than onboarding").

### Task P4: sales settings [10, 11, 12, 13]
Team board as sentences with the numbers inside (`LeadSettings.svelte`): "Flag a rep whose pick-up rate is under [50] % of the team's over the last [3] working days, once they have made [60] dials.", "Flag a rep with more than [5] late follow-ups.", "Warn when fresh leads cover fewer than [3] working days."; Calling with units inside the boxes; WhatsApp templates as `List` rows with an edit `SidePanel` (the statuses pattern), language as a `Select` of names; Email templates with "Insert" buttons (First name, Company, My name) writing the existing codes at the cursor and a preview filled for "Anita at Brightleaf Appliances, from {the signed-in person}". The saved values and the API do not change; `sales-settings.spec.ts` asserts the same saved numbers through the new controls.

### Task P5: the studio's pages [15, 16, 21, 25, 27]
Home: "Record the client's answer" in each row's "…" and the project header (`ClientSaid.svelte` keeps its behaviour), dots with a `title` and a visually hidden word (`ListRow` tone: red "Late", orange "Your move", blue "Waiting on the client"); Projects with the heading row; the project page per the table (`ProjectHead.svelte`, `PeopleCell.svelte`: "Not assigned · Assign", the client note beside the plan in `ProjectPage.svelte`); "late" everywhere (grep `overdue\|days over` in `web/src` and in `crates/*/src` for words sent to people; unit tests of the words modules updated).

### Task P6: Settings' studio pages [17, 18, 19, 20]
People: the role as text, "Change role…" in the row menu opening the existing change with its confirmations, "Has not signed in yet", a search field filtering by name or email above 20 people; Roles: `SettingsFoot` Save bar, built-in roles' boxes `aria-disabled` with "Built-in roles cannot be changed." above them; Notifications: "Always on" in place of the Email switch; AI helper's page (moved in S4) and Health without that block.

### Task P7: the client's screens [22, 23] and the comment chips [26]
`web/src/lib/client/` and `web/src/lib/review/`: "Ask for other dates"; the picked date answer has `aria-pressed="true"` and the selected surface; the hint "Tap the picture where you want a change, or write a general comment." above the comments until the reviewer's first comment exists (never for the studio side); comment number chips 24 px. `client-home.spec.ts` and `media-review.spec.ts` gain one assertion each.

### Task P8: words and Help [3]
Migration 0091 also: `update app.sales_statuses set label = 'New lead' where code = 'UNKNOWN' and label = 'Unknown'`, and `app.sales_seed_studio` seeds "New lead" (a db test: a renamed one keeps its name; a fresh studio gets "New lead"). Help (`web/src/routes/(app)/help/**`): every sentence about where something is, rewritten for the sidebar and the new Settings; a unit test fails on the strings "top bar", "Admin >", "Sales tab" and "/admin" anywhere in `web/src` outside tests and redirects.

---

# Part V: tests, the walk, the release

### Task V1: the walk and the dialogs (kept in the repository this time)

**Files:** create `web/tests/e2e/ux-walk.spec.ts`, `ux-dialogs.spec.ts`, `shell.spec.ts`, `reach.ts`; a fixture route `POST /api/test/ux-world` if one call can build the stacked world (`crates/api/src/test_support*.rs`), else the two-pass seeding of `ux-review/ux-pass-10-dec/scripts/zz-ux-crawl.spec.ts`

- `ux-walk.spec.ts` (runs with `UX_WALK=1`, output to `UX_OUT`): for Admin, an Admin who takes leads, Lead Artist, Artist, Freelancer, client, Sales lead, rep, and a preview of a rep and of an Artist; every page of the spec's page table that the person can reach (statics, then one detail page of each kind found by its links); at 390, 768, 1280, 1366 and 1600 px. Per page: a full-page and a window screenshot; fails on sideways scroll, an axe violation (WCAG 2.2 AA), a console error, a failed request, a tap target under 24 px outside running text, text under 12 px, a link to an old settings address, or any button of the page not `reachable`.
- `ux-dialogs.spec.ts`: a table of every dialog and side panel (the 44 places of the spec, by family) with the steps to open each from fixture data; at 1366 and 390 px each is opened and checked: inside the window, its main button reachable, the bottom bar and the page behind not reachable, Escape closes and focus returns to the opener.
- `shell.spec.ts`: each person's sidebar (the lists of Task S1, read from the page); Settings swaps the menu and Back to app returns; folding keeps names and focus and survives a reload; 1100 px folds by itself; 390 px shows the bar and More (every group, Settings, Help, Sign out); the review room and a client have no "Main" navigation and keep `data-testid="top-bar"`; a call survives People → Settings → Back to app → Find → a lead, and on a phone More opened and closed; a preview shows that person's shell and "Leave the preview" works at both widths; counts equal the numbers on their pages and change after the action (an Inbox reply, a parked lead brought back).

- [ ] Write the three first (they fail until Parts S, F and P land); they are the definition of done for those parts.

### Task V2: the existing specs, and the old menu's code goes

- [ ] Create `web/tests/e2e/nav.ts`: `goTo(page, 'People', { area?: 'Settings' })` clicks the sidebar item (opening Settings, or More on a phone, first). Replace every menu walk in `web/tests/e2e/*.spec.ts` with it and every old settings address with the new one. No other assertion changes; each assertion that had to change is listed in the pull request with the reason.
- [ ] Delete what nothing uses any more: `TopBar`'s menu form, the admin and sales tab rows, the sales settings' own menu, the unused parts of `nav.ts`, `sales/nav.ts`, `admin/access.ts`; `grep` proves no import is left. `npm run check` has 0 errors and no new warning.

### Task V3: the rollback rehearsal

- [ ] In a second worktree of main at `f0273df`: start its API binary and web (without its own `migrate` step, which would refuse a database that is ahead of it) against a fresh database migrated with **this branch's** `migrate` binary, and run its browser suite (`npx playwright test` with `E2E_SUBSET` unset) and `cargo test -p api --test it sales isolation` from that worktree with `DATABASE_URL` pointing at such a database. Record the counts. Anything red that is green on plain main is a release blocker: the migration is changing something the previous version reads.

### Task V4: everything, then the pull request

- [ ] `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (the full Rust suites, with `PG_DUMP`).
- [ ] `npm run gen:api` (no diff); `npm run check`; `npx vitest run`.
- [ ] The whole browser suite (`npx playwright test`), then `UX_WALK=1` for `ux-walk.spec.ts` and `ux-dialogs.spec.ts` with screenshots to `ux-review/ui-redesign/`, then `SALES_QA=1` for the five journeys at both widths, then `npx playwright test -c playwright.prod.config.ts` where the local store allows (else CI).
- [ ] `scripts/ci-secret-scan.ps1`: 0 hits.
- [ ] One pull request. Its description: what changes for each kind of person; the settings address table; what 0091 does (two indexes, one label); the three new endpoints; every existing assertion that changed and why; every ruling made; what could not be run here; the rollback rehearsal's counts; the folder of screenshots.
- [ ] **Stop.** The controlling session reads the diff by part, looks at every screenshot, clicks through the journeys, and shows the owner the result running on this computer. Merge and deploy only on the owner's word, each asked for separately.

## Not in this plan

One company record and freelancer to staff (`docs/superpowers/plans/2026-12-11-one-company.md`, built after this release; it takes the next migration numbers after 0091).
