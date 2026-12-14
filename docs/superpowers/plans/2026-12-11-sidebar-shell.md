# The Sidebar Shell: Implementation Plan

> **Superseded on 11 Dec 2026**: the owner chose one complete release (see `docs/superpowers/specs/2026-12-11-ui-redesign-design.md`). Do not build from this plan; its Tasks 2, 3 and 6 carry over into the new one.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every signed-in studio and sales person gets a left sidebar holding only their own places, one Settings menu, and a bottom bar on a phone, switched on in stages by an Admin and switched off again without a release.

**Architecture:** A studio-wide setting decides the shell; the API reports it per person in `/api/me`. The web keeps both shells: the signed-in layout draws today's `TopBar` or the new `Sidebar` from that one value. The menu's rules are one pure module that reuses today's rules (`mainLinks`, `salesLinks`, `adminTabs`), so the two shells cannot disagree about what a person may open. No page address changes.

**Tech Stack:** Rust (Axum, sqlx), Postgres 18 with forced row-level security, SvelteKit / Svelte 5, Playwright, vitest.

**Spec:** `docs/superpowers/specs/2026-12-11-sidebar-shell-design.md` (approved by the owner, 11 Dec 2026: "Approve, plan it"). The clickable mock: `ux-review/sidebar-mock/index.html`.

## Global Constraints

- Owner: "lets implement this with extreme caution". Four releases; each needs the owner's yes before merge and again before deploy. Nothing is pushed without the owner's word.
- With the switch Off, nothing a person sees changes. The existing browser specs are the proof: they run unmodified in their assertions (only the way they reach a place may go through the new helper).
- No address changes. No page content changes except: the sales and admin tab rows and the sales settings' own left menu are not drawn in the sidebar shell; the AI helper block is shown on its own page there.
- Clients and the review room keep today's top bar in both shells.
- The phone dock, reminders and the outcome host stay mounted exactly where they are in `(app)/+layout.svelte`.
- Never read or print `deploy/.env`. Never start, restart or quit Docker Desktop; never start, stop or remove a container. Never use `git stash`. `scripts/ci-secret-scan.ps1` before any push.
- One cargo run at a time per target directory; never edit Rust files while cargo runs. Targeted runs locally; CI runs the full suites.
- New table: RLS enabled and forced, `owner_all` for `xp_migrator`, listed in `ALL_TABLES` (`crates/db/tests/it/rls.rs`); the release recorded in `MAIN_RELEASES` (`upgrade_order.rs`). Migration number below (0091) is the next free one on 11 Dec 2026: take the next free one at build time.
- After an API change: `npm run gen:api` in `web/`, generated files committed.
- Words: sentence case; "Settings", never "Admin", in the new menu; a count is a number, never "(3)".
- Sizes from the spec: sidebar 236 px, folded 64 px, folds by itself under 1200 px, phone layout under 768 px, page column max 1120 px starting 32 px from the sidebar.
- Test snippets name helpers in the style of the neighbouring tests. Where a helper does not exist, add it to the test support, never to production code. The assertions and their values are the requirement.

## Review Focus

1. **Rights that change while signed in.** A role change or the Takes leads switch ends sessions; after signing in again the sidebar shows the new set and no item leads to Not found. Pinned in Task 2 (rules equal what the API allows) and Task 6.
2. **Keyboard only, sidebar folded.** Every item is reachable by Tab, has its name read out, shows a visible focus ring, and folding does not drop focus to the page top. Pinned in Task 3 and Task 6 (axe at each width).
3. **A call in progress.** A call started on Today survives opening People, opening Settings, coming back, and on a phone opening and closing More. Pinned in Task 6.
4. **Preview as someone.** An Admin previewing a rep sees the rep's shell, the banner stays above the sidebar, and "Leave the preview" is reachable on laptop and phone. Pinned in Task 6.
5. **A direct link into Settings, or to a page the person may not open.** The settings menu shows with "Back to app" going to the person's landing page; a Not found page still has the sidebar and a way out. Pinned in Task 2 and Task 6.

---

# Release 1: build it behind the switch (default Off)

### Task 1: the switch (server)

**Files:**
- Create: `crates/db/migrations/0091_shell_setting.sql`, `crates/db/src/shell.rs`, `crates/api/src/routes/shell.rs`
- Modify: `crates/db/src/lib.rs`, `crates/api/src/routes/mod.rs` (router), `crates/api/src/routes/me.rs`, `crates/api/src/config.rs` (`SHELL_DEFAULT`), `crates/db/tests/it/rls.rs`, `crates/db/tests/it/upgrade_order.rs`
- Test: `crates/api/tests/it/shell.rs` (new)

**Interfaces (produces):**
- Table `app.shell_settings (studio_id uuid primary key references app.studios (id), mode text not null check (mode in ('off', 'admins', 'everyone')), updated_at timestamptz not null, updated_by uuid null)`. Select for the studio side of its studio; insert and update for holders of `settings.manage`.
- `db::shell::mode(conn, studio) -> Option<ShellMode>`, `db::shell::set_mode(conn, studio, mode, actor, now)`; `enum ShellMode { Off, Admins, Everyone }`.
- Config: `SHELL_DEFAULT` = `off` (default) | `admins` | `everyone`: the mode when the studio has no row. Any other value stops the API at start with a plain message.
- `GET /api/shell/settings` → `{ mode }`; `PUT /api/shell/settings { mode }` → `{ mode }`; both `settings.manage` (others 404, as `/api/assistant/settings`). The change writes an audit entry `shell.mode_changed { before, after }`.
- `MeResponse.shell: "classic" | "sidebar"`: `classic` for the client side; `sidebar` when the mode is `everyone`, or `admins` and the person holds `settings.manage`; else `classic`. A preview session reports the previewed person's value.

- [ ] **Step 1: Write the failing tests** in `crates/api/tests/it/shell.rs`

```rust
#[sqlx::test]
async fn the_shell_follows_the_mode_and_who_asks(pool: PgPool) {
    // default: no row, SHELL_DEFAULT unset
    for who in [&t.admin, &t.lead_artist, &t.artist, &t.rep_a, &t.client] {
        assert_eq!(me(who).await["shell"], "classic");
    }
    put_mode(&t.admin, "admins").await;                 // 200 {"mode":"admins"}
    assert_eq!(me(&t.admin).await["shell"], "sidebar");
    assert_eq!(me(&t.rep_a).await["shell"], "classic");
    assert_eq!(me(&t.lead_artist).await["shell"], "classic");
    put_mode(&t.admin, "everyone").await;
    for who in [&t.admin, &t.lead_artist, &t.artist, &t.rep_a] {
        assert_eq!(me(who).await["shell"], "sidebar");
    }
    assert_eq!(me(&t.client).await["shell"], "classic"); // a client never gets it
}

#[sqlx::test]
async fn only_settings_manage_reads_or_changes_the_mode(pool: PgPool) {
    assert_eq!(t.call(Method::GET, "/api/shell/settings", &t.rep_a, None).await.status(), 404);
    assert_eq!(t.call(Method::PUT, "/api/shell/settings", &t.lead_artist, Some(json!({"mode":"everyone"}))).await.status(), 404);
    assert_eq!(t.call(Method::PUT, "/api/shell/settings", &t.admin, Some(json!({"mode":"sideways"}))).await.status(), 422);
}

#[sqlx::test]
async fn a_preview_reports_the_previewed_persons_shell(pool: PgPool) {
    put_mode(&t.admin, "admins").await;
    // the Admin previews rep A: /api/me in that session says "classic"
}

#[sqlx::test]
async fn the_change_is_audited(pool: PgPool) {
    // one audit row: action "shell.mode_changed", data {"before":"off","after":"admins"}
}

#[test]
fn shell_default_is_read_from_the_environment() {
    // config from a lookup: unset → Off; "everyone" → Everyone; "sideways" → Err naming SHELL_DEFAULT
}
```

- [ ] **Step 2: Run** `cargo test -p api --test it shell` and see it fail (no such route; `shell` missing from `/api/me`).
- [ ] **Step 3: Implement** the migration, `db::shell`, the routes (modelled on `crates/api/src/routes/assistant/settings.rs`), the `MeResponse` field and the config value.
- [ ] **Step 4: Run** `cargo test -p api --test it shell isolation preview_as` and `cargo test -p db --test it rls security_checklist upgrade_order` (with `PG_DUMP`); all pass. `isolation.rs` lists the fields of `/api/me`: add `shell`.
- [ ] **Step 5:** `npm run gen:api`; commit `feat(api): a studio-wide switch for the new navigation, reported in /api/me`.

### Task 2: the menu's rules

**Files:**
- Create: `web/src/lib/shell/items.ts`, `web/src/lib/shell/items.test.ts`
- Read, not changed: `web/src/lib/nav.ts`, `web/src/lib/sales/nav.ts`, `web/src/lib/admin/access.ts`, the sales settings sections list (`web/src/lib/sales/settings/sections.ts`)

**Interfaces (produces):**

```ts
export interface NavItem { id: string; label: string; href: string; icon: string; current: boolean; count?: 'inbox' | 'notifications' }
export interface NavGroup { heading: string; items: NavItem[] }   // heading '' when it is the only group

export function mainGroups(me: Me, path: string, hasWork: boolean): NavGroup[];
export function settingsGroups(me: Me, path: string): NavGroup[];   // You, Studio, Sales, System
export function inSettings(path: string): boolean;                   // /settings, /admin, /sales/settings and below
export function barItems(groups: NavGroup[]): NavItem[];             // the first three items, in order
export function brandName(groups: NavGroup[]): 'Xperienz' | 'Xperienz Sales';
export function backFromSettings(lastOutside: string | null, me: Me): string; // lastOutside, else the landing page
```

Rules (from the spec's two tables): Studio group = Home (`landing(me) === 'home'`), Projects (any studio role), Schedule (`schedule.view_all`), My work (as `mainLinks` decides). Sales group = Today, Inbox, People, Companies (`sales.use`), My numbers (`sales.use` and not `seesTeamNumbers`). Sales team group = Team, Numbers, Imports, Parked by the rights `salesLinks` uses. A group with no items is dropped; with one group left its heading is `''`. Settings groups: You (Notifications, `/settings/notifications`), Studio (`adminTabs`' People, Roles, Clients, Calendar), Sales (the sales settings sections, each at its `/sales/settings/<slug>`), System (Health, AI helper at `/admin/ai-helper` when Health is allowed, Audit). `current` is true for the item whose address is the longest prefix of the path.

- [ ] **Step 1: Write the failing tests**

```ts
const hrefs = (g: NavGroup[]) => g.flatMap((x) => x.items.map((i) => i.href));

test('a rep has five items and no heading', () => {
	const g = mainGroups(rep, '/sales/today', false);
	expect(g).toHaveLength(1);
	expect(g[0].heading).toBe('');
	expect(g[0].items.map((i) => i.label)).toEqual(['Today', 'Inbox', 'People', 'Companies', 'My numbers']);
	expect(brandName(g)).toBe('Xperienz Sales');
});
test('a staff Artist has Home, Projects, Schedule and My work', () => {
	expect(mainGroups(artist, '/', true)[0].items.map((i) => i.label)).toEqual(['Home', 'Projects', 'Schedule', 'My work']);
});
test('a Freelancer has My work and Projects', () => {
	expect(mainGroups(freelancer, '/my-work', true)[0].items.map((i) => i.label)).toEqual(['My work', 'Projects']);
});
test('an Admin has three headed groups', () => {
	expect(mainGroups(admin, '/', false).map((x) => x.heading)).toEqual(['Studio', 'Sales', 'Sales team']);
});
test('nothing the old menus reach is lost, and only Projects is added', () => {
	for (const me of [admin, salesLead, rep, leadArtist, artist, freelancer, customNoSchedule, customSalesImportOnly]) {
		const old = new Set([...mainLinks(me, '/', true).map((l) => l.href), ...salesLinks(me, '/').map((l) => l.href)]);
		for (const h of [...old]) if (h.startsWith('/admin') || h.startsWith('/sales/settings')) old.delete(h); // these live in Settings now
		const now = new Set(hrefs(mainGroups(me, '/', true)));
		for (const h of old) expect(now.has(h)).toBe(true);
		expect([...now].filter((h) => !old.has(h) && h !== '/projects')).toEqual([]);
	}
});
test('settings groups follow the person', () => {
	expect(settingsGroups(rep, '/settings/notifications').map((g) => g.heading)).toEqual(['']);
	expect(settingsGroups(salesLead, '/sales/settings/statuses').map((g) => g.heading)).toEqual(['You', 'Sales']);
	expect(settingsGroups(admin, '/admin/people').map((g) => g.heading)).toEqual(['You', 'Studio', 'Sales', 'System']);
});
test('the open item is the longest match', () => {
	const cur = (path: string) => hrefs(mainGroups(admin, path, false).map((g) => ({ ...g, items: g.items.filter((i) => i.current) })));
	expect(cur('/projects/abc/versions')).toEqual(['/projects']);
	expect(cur('/sales/people/abc')).toEqual(['/sales/people']);
	expect(cur('/')).toEqual(['/']);
});
test('settings is the three prefixes and nothing else', () => {
	expect(['/settings/notifications', '/admin/roles/x', '/sales/settings/day'].every(inSettings)).toBe(true);
	expect(['/sales/today', '/projects', '/'].some(inSettings)).toBe(false);
});
test('back from settings', () => {
	expect(backFromSettings('/sales/people', rep)).toBe('/sales/people');
	expect(backFromSettings(null, rep)).toBe('/sales/today');
	expect(backFromSettings(null, artist)).toBe('/');
});
```

- [ ] **Step 2: Run** `npx vitest run src/lib/shell/items.test.ts`; see it fail (module missing).
- [ ] **Step 3: Implement** `items.ts` by calling `landing`, `mainLinks`' rules, `salesLinks`, `seesTeamNumbers`, `adminAccess` / `adminTabs` and the sections list; no right is spelled out a second time where an existing function already decides it.
- [ ] **Step 4: Run** the test file; pass. Commit `feat(web): the sidebar's rules, from the menus' own rules`.

### Task 3: the pieces

**Files:**
- Create: `web/src/lib/shell/Sidebar.svelte`, `SidebarItem.svelte`, `SidebarFoot.svelte`, `BottomBar.svelte`, `MoreSheet.svelte`, `fold.svelte.ts`, `fold.test.ts`, `last-outside.svelte.ts`
- Modify: `web/src/lib/sales/calls/PhonePill.svelte`, `web/src/lib/assistant/AskButton.svelte`, `web/src/lib/notify/NoticeBell.svelte` (each gains a `row` form: icon, its name, its count, full width; behaviour unchanged), `web/src/lib/ui/icons.ts` (one path per item)
- Test: `web/src/lib/shell/fold.test.ts`, `web/src/lib/shell/sidebar.test.ts`

**Interfaces:**
- Consumes: Task 2's groups.
- Produces: `<Sidebar groups mode={'main' | 'settings'} brand person role account folded onfold backHref />`; `<BottomBar items />`; `<MoreSheet groups settings account bind:open />`; `fold`: `{ folded: boolean, auto: boolean, toggle(), watch(width: number) }` stored under `localStorage['xp.sidebar.folded']` (`'1'` | `'0'`), with `auto` true under 1200 px (a person's own choice wins while the window stays at or above 1200).

Behaviour that the tests fix:
- The sidebar is `<nav aria-label="Main">` (or `"Settings"`); the open item has `aria-current="page"`; each item is a link; folded, each link keeps its accessible name and gets a tooltip with it.
- The fold button's name is "Fold the sidebar" / "Open the sidebar"; after pressing it, focus is still on it.
- In settings mode the first entry is the link "Back to app".
- The foot holds, in order: the phone row (only when `usesSales`), Ask (only when the helper is available), Notifications, Settings, the account button named "{name}, {role}" opening today's account entries plus Help; the Admin's health mark shows on Settings.

- [ ] **Step 1: Failing tests**: `fold.test.ts` (`watch(1100)` folds; `watch(1400)` after an auto fold opens; a manual fold at 1400 stays folded after `watch(1300)`; the stored value survives a new instance); `sidebar.test.ts` renders `Sidebar` with the Admin's groups and asserts the landmark name, one `aria-current`, the fold button's two names and the foot's order by accessible name.
- [ ] **Step 2: Run** them and see them fail.
- [ ] **Step 3: Build** the components with the shared kit only (`Menu`, `Tooltip`, `Icon`, the `.btn` styles); sizes from Global Constraints; no new colour or type token.
- [ ] **Step 4: Run** `npm run check` and the two test files; pass. Commit `feat(web): sidebar, bottom bar and More sheet`.

### Task 4: the layout chooses the shell

**Files:**
- Modify: `web/src/routes/(app)/+layout.svelte`, `web/src/routes/(app)/sales/+layout.svelte`, `web/src/routes/(app)/admin/+layout.svelte`, `web/src/routes/(app)/sales/settings/+layout.svelte`, `web/src/routes/(app)/admin/health/+page.svelte`
- Create: `web/src/routes/(app)/admin/ai-helper/+page.svelte`, `+page.server.ts` (the load `health` uses for the helper block, same right)
- Test: covered by Task 6

**Interfaces:**
- Consumes: `data.me.shell`, Task 2 and Task 3.
- Produces: `html[data-shell="sidebar" | "classic"]` (set in the layout, read by CSS only); a `sidebar` boolean in the layout's context for the three inner layouts.

Rules:
- `classic`, a client, or a page that returns `topBar` (the review room): today's markup, byte for byte in its structure. The classic branch is not edited beyond being wrapped in the `{#if}`.
- `sidebar`, 768 px and wider: `Sidebar` at the left, full height, sticky; `main#main.content` beside it, max 1120 px, 32 px from the sidebar, 24 px on a phone. The preview banner stays above both.
- `sidebar`, under 768 px: a top strip with `data-testid="top-bar"` (brand, the phone pill, the bell), the page, then `BottomBar`; `MoreSheet` over the page.
- Mode: `inSettings(page.url.pathname)` → settings groups and `backHref` from `last-outside`; else the main groups.
- The sales and admin layouts skip their tab row, and the sales settings layout skips its left menu, when `sidebar` is true; their `{@render children()}` and spacing below stay.
- Health hides the AI helper block when `sidebar` is true; `/admin/ai-helper` shows it in both shells.
- An open side panel (`html[data-panel]`): the page keeps today's right margin rule; with the sidebar open under 1280 px the sidebar folds while the panel is open and returns after.
- Walk-throughs: on 11 Dec 2026 no `data-guide` anchor sat on the top menu or a tab row (they are on project tabs and buttons inside pages), and no walk-through or Help text named the menu. Check again with `grep -rn "data-guide" web/src` before this task is called done, and run `npx vitest run src/lib/guides`.

- [ ] **Step 1:** write `web/tests/e2e/shell.spec.ts` first (Task 6, step 1) and see every test in it fail.
- [ ] **Step 2:** implement the layout branches.
- [ ] **Step 3:** `npm run check`; `npx playwright test shell.spec.ts` with `E2E_SHELL=everyone`; the classic check below.
- [ ] **Step 4:** commit `feat(web): the signed-in layout draws the shell the API names`.

### Task 5: the switch in Admin > Health

**Files:**
- Create: `web/src/lib/admin/ShellSetting.svelte`, `web/src/lib/admin/shell-setting.ts`, `shell-setting.test.ts`
- Modify: `web/src/routes/(app)/admin/health/+page.svelte` and its load

Exact words: heading "New navigation". Three choices as one radio group: "Off" / "Admins only" / "Everyone". Under it: "A left sidebar in place of the top menu. Admins only lets you try it before anyone else sees it. You can switch it off again at any time; nothing else changes." Saved in place with the toast "Navigation saved"; the page reloads the session's `me` so the Admin sees the result at once.

- [ ] **Step 1:** failing unit test: `modeLabel('admins') === 'Admins only'`; `nextShellFor(mode, hasSettingsManage)` equals the API's rule for the nine combinations.
- [ ] **Step 2:** implement; **Step 3:** `npx vitest run src/lib/admin/shell-setting.test.ts`, `npm run check`; **Step 4:** commit.

### Task 6: the browser tests

**Files:**
- Create: `web/tests/e2e/nav.ts` (the helper), `web/tests/e2e/shell.spec.ts`
- Modify: `web/playwright.config.ts` and `playwright.prod.config.ts` (pass `SHELL_DEFAULT: process.env.E2E_SHELL ?? 'off'` to the API), and the specs that walk the menu: `admin.spec.ts`, `admin-health.spec.ts`, `media-brief-delivery.spec.ts`, `media-upload.spec.ts`, `media-versions.spec.ts`, `my-work.spec.ts`, `privacy.spec.ts`, `sales-qa.spec.ts`, `sales-shell.spec.ts`, `sales-team.spec.ts`, `sales-wrap-up.spec.ts`, `saves.spec.ts`, `schedule-read.spec.ts`, `client-home.spec.ts`, `history-export.spec.ts`, `ui-kit-redesign.spec.ts`

**Interfaces (produces):** `goTo(page, 'People', { area: 'Sales' })`: in the classic shell it clicks the link in `navigation "Main"`, `"Sales"` or `"Admin"` as today; in the sidebar shell it clicks the item in `navigation "Main"`, opening Settings first for a settings item and More first on a phone. `shellOf(page): Promise<'classic' | 'sidebar'>` reads `html[data-shell]`. Only the way a place is reached moves into the helper; no assertion in an existing spec changes. A spec that asserts the menu itself (for example `admin.spec.ts:277`, "no Main navigation for …") keeps its classic assertion under `test.skip(shell === 'sidebar')` and gets its sidebar twin in `shell.spec.ts`.

- [ ] **Step 1: Write `shell.spec.ts`** (runs only with `E2E_SHELL=everyone`; `test.skip` otherwise)

```ts
test('each person sees their own sidebar', async ({ page, request }) => {
	// rep: navigation "Main" has exactly Today, Inbox, People, Companies, My numbers; no heading; brand "Xperienz Sales"
	// staff Artist: Home, Projects, Schedule, My work
	// Admin: headings Studio, Sales, Sales team; no link named "Admin" anywhere
	// client: no navigation "Main"; html[data-shell] is "classic"
});
test('Settings swaps the menu and Back to app returns', async ({ page }) => {
	// from /sales/people: Settings → navigation "Settings" visible, navigation "Main" gone, URL /settings/notifications
	// Sales lead sees groups You and Sales only; "Back to app" → /sales/people
	// a direct load of /admin/roles as Admin: "Back to app" → /
});
test('no page draws a second menu row', async ({ page }) => {
	// as Admin on /sales/people, /admin/people, /sales/settings/day: navigation "Sales" and "Admin" have count 0,
	// and the sales settings' own menu has count 0
});
test('folding keeps names and focus', async ({ page }) => {
	// press "Fold the sidebar": width 64; the link "People" is still found by role and name; focus is on "Open the sidebar"
	// reload: still folded
});
test('under 1200 px it folds by itself; under 768 px it is a bottom bar', async ({ page }) => {
	// 1100x800: sidebar width 64.  390x844: no sidebar; bottom bar has the rep's Today, Inbox, People and More;
	// More lists every group, Settings items, Help and Sign out; choosing Companies closes it and lands on /sales/companies
});
test('the review room and a client keep the top bar', async ({ page }) => {
	// a review page: data-testid "top-bar" present, navigation "Main" count 0
});
test('a call survives moving around', async ({ page, request }) => {
	// calling on, fake softphone: start a call on Today; go to People, Settings, Back to app:
	// the call is still shown as in progress each time; at 390 px open and close More: still in progress
});
test('a preview shows that person\'s shell and can be left', async ({ page }) => {
	// mode admins: the Admin (sidebar) previews rep A → html[data-shell] "classic" and the banner's Leave works;
	// mode everyone: the preview has the rep's five items; "Leave the preview" is in the account menu and in More at 390 px
});
test('every page of every role is clean at four widths', async ({ page }) => {
	// for 390, 1280, 1366, 1600: the routes of the UX walk (ux-review/ux-pass-10-dec/scripts/zz-ux-crawl.spec.ts):
	// no sideways scroll, axe has no violations, no console error, no failed request
});
```

- [ ] **Step 2:** run it with `E2E_SHELL=everyone` and see it fail; then Task 4 makes it pass.
- [ ] **Step 3:** write `nav.ts`; move each listed spec's menu clicks into `goTo`. Run those specs with `E2E_SHELL` unset: same results as on main before this branch (record both counts in the pull request).
- [ ] **Step 4:** run the same specs with `E2E_SHELL=everyone`: all pass, apart from the classic-only assertions skipped as described. List each skip in the pull request.
- [ ] **Step 5:** commit `test(e2e): one way to reach a place in either shell; the sidebar's own spec`.

### Task 7: release 1 goes out, switched off

- [ ] `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] `cargo test -p api --test it shell isolation preview_as`; `cargo test -p db --test it rls security_checklist upgrade_order`.
- [ ] `npm run gen:api` (no diff); `npm run check`; `npx vitest run`.
- [ ] Browser, `E2E_SHELL` unset: the specs of Task 6 plus `sales-*.spec.ts`, `admin.spec.ts`, `ui-kit*.spec.ts`, `planning.spec.ts`, `studio-pages.spec.ts`.
- [ ] Browser, `E2E_SHELL=everyone`: the same set plus `shell.spec.ts`.
- [ ] The screen walk in both shells at 390, 1280, 1366 and 1600 px, saved to `ux-review/sidebar-shell/classic/` and `ux-review/sidebar-shell/sidebar/`. Compare by eye, classic against the walk of 10 Dec (must be the same) and sidebar against the mock, for: Home, Projects, a project, Schedule, My work, Today, a lead, People, Team, Numbers, Statuses, The day.
- [ ] `scripts/ci-secret-scan.ps1`: 0 hits.
- [ ] One pull request. Its description says: the switch is Off after the release; what 0091 adds (one empty table); how to turn the sidebar on and off; every spec that changed and how; the screenshots' folder.
- [ ] **Stop. The owner's yes to merge; CI on the pull request and on main read; the owner's yes to deploy.** After the deploy the server session confirms: `/api/me` of an Admin says `"shell":"classic"`, `app.shell_settings` has 0 rows, the site answers.

---

# Release 2: Admins only (no code)

- [ ] **The owner's yes.** An Admin sets New navigation to "Admins only" in Admin > Health on the live site.
- [ ] The two Admins use it for at least one working day. Collect what they report here, in this file, under "Found on live".
- [ ] Anything broken: switch to Off first, then fix on a branch, with a test, as its own pull request under the same two yeses.

# Release 3: everyone

### Task 8: counts for Home, Today and Parked

**Files:** `crates/api/src/routes/me.rs` (or `routes/shell.rs`), `crates/db/src/shell.rs`, `web/src/lib/shell/counts.svelte.ts`, `SidebarItem.svelte`; tests `crates/api/tests/it/shell.rs`, `web/src/lib/shell/counts.test.ts`

**Interfaces (produces):** `GET /api/me/nav-counts` → `{ home?: number, today?: { called: number, target: number }, parked?: number }`, each present only when the person has that item; the numbers are the ones the pages themselves show (Home's "N things need you", Today's "N of M called", Parked's list length), read with the person's own rights. The web asks once per page load and again on the live hints those pages already listen to; a failed read shows no count.

- [ ] Failing API test: for the sales fixture, the lead gets `parked == 1` after one lead is parked and `today.target == 50`; an Artist gets only `home`; a client gets `{}`. Then implement, run, commit.

### Task 9: Help and the switch to Everyone

- [ ] Update the Help pages that describe where things are (search `web/src/routes/(app)/help` for "top", "menu", "Admin", "Sales tab") so each sentence is true in the sidebar; the classic wording is removed, since Help is read by people on the new shell from now on.
- [ ] Checks as in Task 7, both shells. One pull request. **The owner's yes to merge and to deploy.**
- [ ] **The owner's yes**, then an Admin sets New navigation to "Everyone".

# Release 4: remove the classic shell (on the owner's word that the sidebar is settled)

### Task 10

**Files:** `web/src/lib/ui/TopBar.svelte` (keeps the client form and the review room's focused form; its menu form goes), `web/src/lib/nav.ts`, `web/src/lib/sales/nav.ts`, the three inner layouts, `web/tests/e2e/nav.ts` and the classic-only assertions, `ShellSetting.svelte`, `crates/api/src/routes/shell.rs`, `me.rs`, a migration dropping `app.shell_settings`

- [ ] Failing test first: `shell.spec.ts` without `E2E_SHELL` (the sidebar is simply the shell); the unit test "nothing the old menus reach is lost" is rewritten against the API's answers before `mainLinks` is deleted.
- [ ] Remove the classic branch, the switch, its endpoint and `MeResponse.shell`; drop the table in the following release, as the expand-only rule asks.
- [ ] Checks as in Task 7, one shell. Pull request. **The owner's yes to merge and to deploy.**

---

## Found on live

(Empty until release 2.)

## Not in this plan

The single Find box, a notifications panel, the rep's calling layout, column headings and page widths, the wording fixes from the UI review, moving Settings to its own addresses, and one company record (`docs/superpowers/plans/2026-12-11-one-company.md`, which takes the next migration numbers after this plan's).
