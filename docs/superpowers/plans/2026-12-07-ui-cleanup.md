# UI cleanup Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One consistent, uncluttered look across the portal: the new sign-in (E), one dropdown and date style (A), boxed lists (B), three button looks, one status label, one page header, one empty state, project tabs.

**Architecture:** A foundation slice changes the shared parts in `web/src/lib/ui` and the theme, adds dual-mode test helpers and moves every browser test onto them (so tests pass before and after a control changes). Four slices then run in parallel, each owning a fixed set of files: sign-in, homes and lists, the project area, and admin/settings/schedule/media. One verification pass at the end.

**Tech Stack:** SvelteKit / Svelte 5 (runes), Bits UI 2.21, TypeScript, vitest, Playwright; Rust/Axum for one small API route.

**Spec:** `docs/superpowers/specs/2026-12-07-ui-cleanup-design.md` (approved 7 Dec 2026). Audit with screenshots: `../ux-review/ui-audit-7-dec.md`, `../ux-review/audit-shots/`. Mockups: `../ux-review/mock-ui-options.html` (sign-in E, controls A, lists B).

## Global Constraints

- Change the look and placement only. No change to what any page does, who can see it, or its wording, except wording the spec names (Health title "System health", sign-in tabs and texts, "Send me a code").
- Three button looks only: `btn` (orange, the one main action of a page or dialog), `btn quiet` (outlined, all other actions), `btn text` (only to go to another page or inside running text). No grey filled buttons; disabled buttons keep their look at reduced opacity.
- Row actions are never orange. One visible action per row; the rest in the row's "⋯" menu (`menu` of `ListRow`, or `OverflowMenu`).
- Every dropdown is `$lib/ui/Select` (or the existing `Combobox` where a list is searched). Every date is `$lib/ui/DatePicker`. Time fields stay `<input type="time" class="input">`.
- Every status word is `$lib/ui/Status`. No text symbols (▲ ■ ← → › × ✓ …) as icons: use `$lib/ui/Icon` with paths from `$lib/ui/icons.ts` (add a path there if missing).
- Every page heading is `$lib/ui/PageHeader` (the review room keeps its own stage layout). Every empty list or page is `$lib/ui/EmptyState`.
- Hover hints on buttons and links use `$lib/ui/Tooltip`; `title=` stays only on cut-off text (it shows the full text).
- Colours, sizes, radii and spacing come from `lib/theme/tokens.css`; no new hex values outside the theme.
- Laptop (1440) and phone (390) both matter; nothing scrolls sideways except the schedule timeline and wide tables.
- Never use `git stash`. Never push or merge to main without the owner. Never print secrets.
- Test policy (owner, 30 Nov): slices write tests first and run their own unit tests and `npm run check`; they update Playwright specs for behaviour they changed but do not run the browser suite. One full run at the end.

## Review Focus

1. **A long value in any dropdown or date field** (a 60-character milestone name): the text ends in "…", the arrow stays inside, the full value shows on hover. Foundation Task 1 adds a ui-kit page case and the tour checks it.
2. **A row whose action moved into "⋯"** must still be reachable by keyboard and on a phone: the menu button is in the tab order and opens with Enter or a tap. Slice B adds an e2e step that copies a message through the menu.
3. **The date picker with `min`/`max`** (freelancer end date, holiday date): days outside are disabled and "Today" is disabled when today is outside. Foundation Task 1 extends the existing DatePicker unit test.
4. **Sign-in with a remembered team tab on a shared computer:** a client who opens the page on that browser sees the team tab but can switch with one click; nothing they type is lost. Slice A tests the tab logic.
5. **A team address typed into the client tab** must never reveal whether an account exists: the hint depends only on the domain list. Slice A tests that an unknown address on the team domain gets the same hint as a known one.

---

## File ownership

| Slice | Owns (only these may be edited by the slice) |
|---|---|
| F Foundation | `web/src/lib/ui/**`, `web/src/lib/theme/**`, `web/tests/e2e/controls.ts` (new), the `selectOption(` and date `.fill(` call sites in every `web/tests/e2e/*.ts` |
| A Sign-in | `web/src/routes/(auth)/**`, `web/src/lib/auth/**`, `crates/api/src/routes/google.rs`, `crates/api/tests/**` (new sign-in options test only), `web/tests/e2e/sign-in*.ts`, `web/tests/e2e/auth*.ts` |
| B Homes and lists | `web/src/lib/client/**`, `web/src/lib/home/**`, `web/src/lib/studio/Things.svelte`, `web/src/lib/studio/StudioHome.svelte`, `web/src/lib/work/**`, `web/src/lib/notify/NoticeBell.svelte`, `web/src/lib/notify/NoticeList.svelte`, `web/src/routes/(app)/+page.svelte`, `web/src/routes/(app)/my-work/**`, `web/src/routes/(app)/notifications/**`, `web/src/routes/(app)/n/**` |
| C Project area | `web/src/lib/project/**`, `web/src/lib/review/**`, `web/src/lib/said/**`, `web/src/lib/studio/**` except the two files of B, `web/src/lib/upload/**`, `web/src/routes/(app)/projects/**` |
| D Admin, settings, schedule, media | `web/src/lib/admin/**`, `web/src/lib/notify/NotifySettings.svelte`, `web/src/lib/schedule/**`, `web/src/lib/media/**`, `web/src/routes/(app)/admin/**`, `web/src/routes/(app)/settings/**`, `web/src/routes/(app)/schedule/**`, `web/src/routes/(app)/help/**`, `web/src/routes/(app)/+error.svelte`, `web/src/routes/+error.svelte`, `web/src/routes/unsubscribe/**`, `web/src/lib/ui/TopBar.svelte` is NOT D's (F owns it) |

A slice that must change a spec file because a control it owns moved (into "⋯", into a tab) edits only those lines. The merge resolves overlaps.

---

### Task 0: Branch, install, design committed (lead)

- [ ] `cd web && npm ci` (restores `mediabunny`, missing on this PC). Expected: exit 0.
- [ ] Commit the spec and this plan on `ui-cleanup`: `git add docs/superpowers && git commit -m "docs: UI cleanup design and plan"`.

### Task F1: Shared parts (foundation, one agent, before all slices)

**Files:**
- Modify: `web/src/lib/ui/Select.svelte`, `ui/DatePicker.svelte`, `ui/Status.svelte`, `ui/icons.ts`, `ui/List.svelte`, `ui/ListRow.svelte`, `ui/PageHeader.svelte`, `ui/EmptyState.svelte`, `ui/TopBar.svelte`, `ui/Brand.svelte`, `theme/tokens.css`, `theme/ui-kit.css`
- Modify: `web/src/routes/(app)/dev/ui-kit/+page.svelte` (add the cases below)
- Test: existing `web/src/lib/ui/*.test.ts` next to the changed logic; new `web/src/lib/ui/status.test.ts`

**Interfaces (Produces):**
- `Status` props unchanged; `StatusKind` gains `'neutral'` (grey, no shape, default text none). Look: a pill, `font: var(--t-label)`, height 22px, padding 0 8px, radius `--radius-round`, background the kind's colour at 14% and text in the kind's colour; `not_started`/`neutral` grey. With `options` it stays a dropdown, drawn as the same pill with a chevron.
- `List`: new optional prop `note?: string` (right of the heading, `--text-2`). Look: a box (`background: var(--surface-1); border: 1px solid var(--border); border-radius: var(--radius-card)`), header row inside (name `--t-strong`, count as a grey pill), rows separated by `--border`, 12px/16px row padding. `hideLabel` keeps the box with no header row. `empty` renders inside the box.
- `ListRow`: new optional prop `tone?: 'red' | 'orange' | 'blue' | 'green'` (an 8px dot before the name; none when unset). The name is never underlined (hover: `--text-strong` + surface-2 row background). `action` always renders as `btn quiet small`, never orange.
- `PageHeader`: `meta` always on its own line under the title; `parent` renders as a breadcrumb line above the title.
- `EmptyState`: unchanged API; inside a `List` box it gets the row padding.
- `Select`: the trigger's value text and every option's label end with "…" when too long (`min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap`), the trigger gets `title={selected?.label}`; the chevron never shrinks.
- `DatePicker`: footer buttons "Today", "+1 week" (today + 7 days, disabled outside `min`/`max`) and "Clear" (when `clearable`). Trigger text ellipsis as Select.
- Buttons: `.btn:disabled, .btn[aria-disabled='true']` keep their own look at `opacity: .5`; no grey fill anywhere. `input[type=time].input` gets the field look.
- `TopBar`: on phones (`max-width: 767px`) the brand shows the logo mark only (no name) instead of disappearing.
- Forms: a `.ui-form` class in `ui-kit.css` — `display: grid; gap: var(--space-4); max-width: 32rem`, fields inside fill it, the form's main button sits at its end at normal size. Slices put every form they own in it (New project, role page, settings, calendar, invite and the dialogs' forms).

- [ ] **Step 1: Write the failing tests** in `web/src/lib/ui/status.test.ts` for a new pure helper `statusTone(kind: StatusKind): 'red' | 'amber' | 'blue' | 'green' | 'grey'` exported from `ui/icons.ts`:
  `late→red, at_risk→amber, with_client→blue, done→green, in_progress→blue, not_started→grey, neutral→grey`.
  Extend the DatePicker logic test (or add `ui/date-picker.test.ts` for an exported `plusWeek(today: string, min?: string, max?: string): string | null`): `plusWeek('2026-12-07') === '2026-12-14'`, `plusWeek('2026-12-28') === '2027-01-04'`, `plusWeek('2026-12-07', undefined, '2026-12-10') === null`.
- [ ] **Step 2:** `npx vitest run src/lib/ui` → the new tests FAIL (missing exports).
- [ ] **Step 3:** Implement `statusTone`, `plusWeek`, and the look and props above.
- [ ] **Step 4:** Add to `dev/ui-kit`: a Select and a DatePicker whose value is "Concept boards for the Lumen launch film, second pass" inside a 220px-wide box; every Status kind; a `List` with `note`, rows of each `tone`, a row with `action` and `menu`, and an empty `List`.
- [ ] **Step 5:** `npx vitest run` → all pass; `npm run check` → 0 errors.
- [ ] **Step 6:** Commit: `feat(ui): pill status, boxed lists, field ellipsis, date shortcuts, button disabled look`.

### Task F2: Dual-mode test helpers and spec call sites (foundation, after F1)

**Files:** Create `web/tests/e2e/controls.ts`; modify every `web/tests/e2e/*.ts` with `selectOption(` (13 files, 17 places) or a date `.fill('YYYY-MM-DD')` (8 files, 29 places).

**Interfaces (Produces):**
- `pickOption(control: Locator, option: string | RegExp): Promise<void>` — if `control` is a `<select>`, `selectOption({ label })` (string) or the first option matching (RegExp); otherwise click it and click `page.getByRole('option', { name: option })`.
- `pickDate(control: Locator, ymd: string): Promise<void>` — if `control` is `input[type=date]`, `fill(ymd)`; otherwise click it, move the calendar to the month of `ymd` with its previous/next month buttons (read the heading), click the day cell `[data-value="${ymd}"]`.

- [ ] **Step 1:** Write `controls.ts`. Convert every call site to `pickOption(<same locator>, '<visible label of that option>')` / `pickDate(<same locator>, '<same date>')`. Where a test passes an option value ("internal", "__new__"), use that option's visible label (read it from the component).
- [ ] **Step 2:** Run only the converted files against today's native controls: `E2E_DB_PORT=5583 E2E_STORAGE=memory E2E_WORKERS=1 npx playwright test <the converted files>` (start the local Postgres first: see Task V). Expected: same pass count as on main.
- [ ] **Step 3:** Commit: `test(e2e): pickOption and pickDate work with browser and app controls`.

### Task A: Sign-in (option E) (parallel slice, after F)

**Interfaces:**
- API: `GET /api/auth/sign-in-options` (no session) → `200 {"google": bool, "team_domains": string[]}` from `GOOGLE_WORKSPACE_DOMAIN` (comma list, trimmed, lower-case, empty entries dropped); `google` is true when the Google client id is set.
- Web: `web/src/lib/auth/sign-in-tab.ts` exports
  `type SignInTab = 'client' | 'team'`;
  `initialTab(remembered: string | null, error: string | null): SignInTab` — `'team'` when `error === 'not_invited'` or `remembered === 'team'`, else `'client'`;
  `isTeamAddress(value: string, domains: string[]): boolean` — true when the text after the last `@` equals one of `domains` (case-insensitive, trimmed).
  Storage key `xp_signin_tab`, written `'team'` when the Google button is pressed.

- [ ] **Step 1: Failing tests.** Rust (in `crates/api/tests/`, the existing auth test module): `sign_in_options_lists_the_team_domains` (config `"Xperie.nz, xplorazzi.com ,"` → `["xperie.nz","xplorazzi.com"]`, `google` reflects the client id). Vitest `sign-in-tab.test.ts`: `initialTab(null,null)==='client'`, `initialTab('team',null)==='team'`, `initialTab(null,'not_invited')==='team'`, `isTeamAddress('Asha@XPERIE.NZ ',['xperie.nz'])===true`, `isTeamAddress('nobody@xperie.nz',['xperie.nz'])===true` (no account lookup), `isTeamAddress('riya@kestrel.com',['xperie.nz'])===false`, `isTeamAddress('+91 98765 43210',['xperie.nz'])===false`.
- [ ] **Step 2:** Run both; they FAIL.
- [ ] **Step 3:** Implement the route (in `google.rs`'s router), `sign-in-tab.ts`, and the layout: `(auth)/+layout.svelte` becomes the split screen (brand panel left with the logo, "Films made with you, step by step." and "Review drafts, follow your project and approve in one place."; hidden under 768px where the logo sits above the content). `(auth)/+layout.server.ts` loads the sign-in options from the API (fallback `{google: true, team_domains: []}` when the API does not answer). `sign-in/+page.svelte`: `Tabs` "Client or freelancer" | "Xperienz team"; client tab = today's form with the button text "Send me a code"; under the field, when `isTeamAddress`, the line "This is a team address. Team members sign in with Google." and a quiet button "Use the team sign-in" that switches the tab; team tab = "Sign in with your company Google account.", the white Google button (Google "G" mark, text "Sign in with Google"), hint "Use your @<first domain> account."; `not_invited` message shown in the team tab. `sign-in/code/+page.svelte` sits in the same frame.
- [ ] **Step 4:** Tests pass; `npm run check` 0 errors; `cargo test -p api --test <auth module>` passes.
- [ ] **Step 5:** Update the sign-in e2e specs for the button text and the tabs (the client tab is open by default, so most need only "Send me a code").
- [ ] **Step 6:** Commit: `feat(sign-in): split screen with client and team tabs`.

### Task B: Homes and lists (parallel slice, after F)

- [ ] **Step 1: Failing test** `web/src/lib/studio/things-actions.test.ts` for a new exported `splitActions<T>(actions: T[]): { shown: T | null; more: T[] }` (first action shown, rest in the menu): `[]→{shown:null,more:[]}`, `[a]→{shown:a,more:[]}`, `[a,b,c]→{shown:a,more:[b,c]}`.
- [ ] **Step 2:** FAIL, then implement in `studio/things.ts` (create if missing).
- [ ] **Step 3:** `Things.svelte`: each row renders like `ListRow` in a boxed `List` — tone by kind (fix/clash/late → red, your move → orange, waiting on client → blue), title and project as plain text (the row opens `hrefOf(t)`), `DayBar` mini stays, the first action visible as `btn quiet small` (never orange), the others in an `OverflowMenu` labelled "More for {sentence}". "Show N more" stays.
- [ ] **Step 4:** `StudioHome.svelte`: "Needs you" and "Waiting on clients" as boxed `List`s (Waiting with `note="oldest first"`); Running rows show `Status` at the end of the row (not in the middle), folded after 5 with "Show all"; the find field and "New project" unchanged. `ClientHome.svelte`: same boxes; the main card button orange only for the first "things for you" row (that page's one main action), the others quiet; project rows use `Status` pills. `StudioProjects.svelte` as lists.
- [ ] **Step 5:** `WorkList.svelte` / `FixRow.svelte`: the 3-way switch becomes `Status` with `options` (`not_started`, `in_progress`, `done`; tasks that cannot be Done keep two options), the row name links to the project, "Open project" link removed, other links ("Versions", "Add final files", "Pass on…", "Open frame") move into the row's "⋯" menu; empty page uses `EmptyState`; "Dates are IST." moves to the header's `meta`.
- [ ] **Step 6:** Notifications: the filter is a `Select` that applies on change (no "Apply" button); "Mark all as read" becomes a quiet button in the `PageHeader` side; `EmptyState`. `NoticeBell`: icons, `EmptyState`.
- [ ] **Step 7:** Replace text symbols, `title=` on buttons, and home-made empty texts in the owned files. Update e2e specs that clicked "Copy message", "Open project", "Apply" or the 3-way switch: through the "⋯" menu / the row / the status dropdown (Review Focus 2: one spec step copies a message through the menu with the keyboard).
- [ ] **Step 8:** `npx vitest run`, `npm run check` → pass. Commit: `feat(lists): boxed sections, one action per row, status pills on homes and My work`.

### Task C: Project area (parallel slice, after F)

- [ ] **Step 1: Failing test** `web/src/lib/project/tabs.test.ts` for `projectTabs(id: string, current: string, side: 'studio' | 'client'): { label: string; href: string; current: boolean }[]` → studio: Overview `/projects/{id}`, Versions `/versions`, Files `/files`, History `/history`, People `/people`; client: Overview, Files, History, People (same order, no Versions unless the client page has it today — check `ClientProject`), `current` true for the matching path (`/projects/{id}/versions/{vid}` counts as Versions).
- [ ] **Step 2:** FAIL, then implement `project/tabs.ts` and `project/ProjectTabs.svelte` (a link row styled like `Tabs`, `aria-current="page"`, scrolls sideways on phones); place it under the `PageHeader` of the project, versions, files, history and people pages; remove the bottom-right "Versions · Files · History" links.
- [ ] **Step 3:** Project page: label the round "+" button with its action's name (read it in `ProjectPage.svelte`); every milestone row shows the same `Status` control; "Nobody: assign" is a quiet small button that does not wrap; the History "⋯" moves into the header (`PageHeader menu`). Versions: every "Add files" quiet. New project: one form column (`max-width: 32rem`), fields full width, `DatePicker` for the delivery date, "Create" as a normal-size orange button.
- [ ] **Step 4:** Convert every `<select>` and date input in the owned files to `Select` / `DatePicker` (PlanTable, MilestonePanel, DelaysPanel, DetailsPanel, PeoplePanel, ProjectPage, AssignDialog, NewDateDialog, AttachUploaded, ShareBar, VersionDetails, CommentPanel, ClientSaid, AgreedFields, AddFiles). Keep each binding and `onchange` behaviour; options from the same values with their visible labels.
- [ ] **Step 5:** Replace text symbols, `title=` on buttons, home-made empty texts (Versions says "No versions yet" once per page when all are empty, otherwise per milestone as a quiet line), `PageHeader` for the review room's heading only if it does not break the stage layout (leave the stage as is).
- [ ] **Step 6:** Update e2e specs that used the bottom links (now tabs) or the "+" button by its old name. `npx vitest run`, `npm run check` → pass. Commit: `feat(project): tabs, one control style, cleaner milestones and forms`.

### Task D: Admin, settings, schedule, media, help (parallel slice, after F)

- [ ] **Step 1: Failing test** `web/src/routes/(app)/admin/admin-tabs.test.ts` (or `lib/admin/tabs.test.ts`) for `adminTabs(caps: string[]): { label: string; href: string }[]` → in this order People, Roles, Clients, Calendar, Health, Audit, each only with the capability that page requires today (read the current layout's rules; Roles with the roles capability).
- [ ] **Step 2:** FAIL, then implement; `admin/+layout.svelte` uses it with link tabs styled like `Tabs`; the roles pages' breadcrumb says "Roles".
- [ ] **Step 3:** Admin: "Built-in" as `Status kind="neutral"`; Audit filters `Select` and `DatePicker`; Calendar holiday date `DatePicker`, "Add holiday" quiet; role page "Project access" `Select`; people role `Select` unchanged (already app); Health title "System health", "Details" as a quiet button; Clients list as `List`.
- [ ] **Step 4:** Settings (`NotifySettings`): email gets a switch shown on and locked with the line "Email is always on: sign-in codes and alerts use it."; section headings `--t-head`; time zone `Select` full width; "Choose topics" quiet button.
- [ ] **Step 5:** Schedule: "Fix" a quiet small button; Zoom `Select`; "List" and the information button both quiet with icons; `PageHeader`; text symbols to icons. Media: video quality, model lighting, EXR view as `Select` (compact width inside the player bar).
- [ ] **Step 6:** Help pages, both error pages and unsubscribe use `PageHeader`; text symbols and `title=` on buttons in owned files replaced.
- [ ] **Step 7:** Update e2e specs that relied on the admin "What each role can do" link (now the Roles tab), "Apply"-less filters in Audit (if any), or the schedule's "Fix" link role. `npx vitest run`, `npm run check` → pass. Commit: `feat(admin): Roles tab, app controls, switches, clean schedule and players`.

### Task V: Merge and verification (lead, after A–D)

- [ ] Merge A, B, C, D into `ui-cleanup` (no fast-forward), resolve spec overlaps.
- [ ] Start the local test Postgres: `"C:/Program Files/PostgreSQL/18/bin/pg_ctl.exe" -D E:/xp-pg5583 -o "-p 5583 -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c max_connections=300 -c listen_addresses=127.0.0.1" -l E:/xp-pg5583/log.txt start` (run detached).
- [ ] `cd web && npx vitest run && npm run check` → all pass, 0 errors.
- [ ] `cargo test -p api` (with the test database env as CI uses, port 5583) → pass.
- [ ] Full browser suite: `E2E_DB_PORT=5583 E2E_STORAGE=memory E2E_WORKERS=3 npx playwright test` → all pass except the 5 that need the media worker (skipped). Fix failures; rerun the failed files.
- [ ] Screenshot tour again (`tests/e2e/zz-audit-tour.spec.ts`, never committed) and compare with `ux-review/audit-shots`; check every audit item S1–S10, P1–P13, C1–C10 and the five Review Focus lines; fix what is off.
- [ ] Secret scan `scripts/ci-secret-scan.ps1` → 0 hits. Stop the local Postgres. Report to the owner with before/after screenshots. No push or merge to main without the owner.
