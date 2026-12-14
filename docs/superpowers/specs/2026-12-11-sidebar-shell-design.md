# The sidebar: design for the new shell

> **Superseded on 11 Dec 2026** by `2026-12-11-ui-redesign-design.md`: the owner chose one complete release with no switch back to the old layout. Kept for its reasoning.

11 Dec 2026. Status: written for the owner's approval. Nothing is built.
Owner: "This is good, lets implement this with extreme caution" (about the clickable mock,
https://claude.ai/artifact/BodDuL17JvPjNP7jjqAnbP, source `ux-review/sidebar-mock/index.html`).

This is step 1 of the navigation redesign: the shell only. Later steps (page patterns, the rep's
calling layout, the wording fixes, one company record) each get their own design or plan.

## Why

The portal grew as a studio tool; the sales CRM arrived as one tab with nine tabs under it. A rep
signs in to something that looks like the studio's site with their whole job under "Sales". On a
phone the top menu cuts its labels mid-word. Since 10 Dec each person holds one role, so almost
nobody uses both sides: the menu should show a person their own work and nothing else.

Owner's decisions (11 Dec 2026): a left sidebar; Admin and Sales settings become one Settings
view; build it "with extreme caution".

## What exists today

- `web/src/lib/ui/TopBar.svelte`: the one header on every page. Brand, up to five links from
  `$lib/nav` (`mainLinks`), then the phone pill, Ask, the bell and the account menu. The review
  room asks for its "focused" form (Back, the item's name, the version menu) through
  `page.data.topBar`.
- Second rows of tabs: `routes/(app)/sales/+layout.svelte` (up to nine, from `$lib/sales/nav`)
  and `routes/(app)/admin/+layout.svelte` (up to six, from `$lib/admin/access`). Sales settings
  has a third level: its own left menu.
- The account menu holds Settings (my notifications), Help, Admin and Sign out.
- A client has no menu at all. A side panel (`html[data-panel]`) moves the page over.
- 17 `data-guide` anchors are used by the AI helper's walk-throughs, and 18 browser specs find
  their way through the current menu.

## Goals

1. One sidebar holds every place a person can go. No second row of menu tabs anywhere.
2. A person sees only their own groups, decided from their rights, never from a role's name.
3. Settings is one view with its own menu, so two menus never sit side by side.
4. On a phone: a bottom bar with the most used places and More for the rest. No cut labels.
5. It can be switched on for Admins first and switched off again without a release.

## Not in this step

- No address changes. Every page keeps its URL, so no link, bookmark, notification or
  walk-through address breaks. (Settings pages stay at `/admin/…`, `/sales/settings/…` and
  `/settings/notifications`; only the menu around them changes.)
- No change to what any page shows, except that the two tab rows and the sales settings' own
  left menu are no longer drawn in the new shell.
- Find, a notifications panel, the calling layout, column headings, page widths, wording: later.
- Clients and the review room: unchanged. They keep today's top bar.

## What must never happen

- A person sees a menu item for a page they may not open, or loses the way to one they may.
- A call in progress is cut because the shell changed (the phone dock stays mounted as today).
- Someone is left with no way to sign out, reach Help or leave a preview.
- The classic shell changes in any way while the switch is off.

## The design

### Which shell a person gets

A studio-wide setting, changed by an Admin under Admin > Health, beside the AI helper's switch:
"New navigation: Off / Admins only / Everyone". Default Off. The API tells the page through
`/api/me` (`shell: 'classic' | 'sidebar'`); the page never decides by itself. Clients always get
`classic`. A preview "as someone" shows the shell that person would get.

Both shells stay in the code until the owner says the sidebar is settled; the classic one is then
removed in its own small release.

### The sidebar (768 px and wider)

Width 236 px; folded 64 px (icons, each with its name as a tooltip and its count as a dot).
Folded by the person's choice (remembered in this browser) and by itself under 1200 px.

Top: the brand ("Xperienz", or "Xperienz Sales" for someone with only sales items).
Then the items, in groups. A group's heading shows only when the person has more than one group.

| Group | Item | Address | Shown when |
|---|---|---|---|
| Studio | Home | `/` | the person lands on Home today (`landing(me) === 'home'`) |
| | Projects | `/projects` | anyone on the studio side with a studio role |
| | Schedule | `/schedule` | `schedule.view_all` |
| | My work | `/my-work` | as today: `work.status_own`, or work assigned now |
| Sales | Today, Inbox, People, Companies | `/sales/…` | `sales.use` |
| | My numbers | `/sales/numbers` | `sales.use` and not the whole team's numbers |
| Sales team | Team | `/sales/team` | `sales.see_all` |
| | Numbers | `/sales/numbers` | `sales.numbers` or `sales.see_all` |
| | Imports | `/sales/imports` | `sales.import` |
| | Parked | `/sales/parked` | `sales.assign` |

These are the rules `mainLinks`, `salesLinks` and `seesTeamNumbers` hold today, moved into one
function. A staff Artist therefore gets Home, Projects, Schedule and My work; a Freelancer gets My
work and Projects; a rep gets the five sales items with no heading.

Counts in this step are the two that are live today: Inbox (the existing badge) and
Notifications (the bell's unread count). Home, Today and Parked counts need one new read-only
endpoint and come in the next small release, so this step changes no server behaviour beyond the
switch.

Foot, top to bottom: the phone's state for sales people (today's pill, as a row); Ask (today's
button, when the helper is on for them); Notifications (today's bell, same behaviour); Settings;
the person's name and role, which opens today's account menu (Help, Sign out, and "Leave the
preview" during one). The Admin's health mark moves from the initials to the Settings item.

### The Settings view

While the address is under `/settings`, `/admin` or `/sales/settings`, the sidebar is replaced
by the settings menu, with "Back to app" at the top (it returns to the last page outside
Settings, or the person's landing page).

| Group | Items | Shown when |
|---|---|---|
| You | Notifications | everyone |
| Studio | People, Roles, Clients, Calendar | as the admin tabs decide today (`adminAccess`) |
| Sales | Statuses, The day, Team, Calling, WhatsApp, Email and meetings, Team board, Reasons | `sales.settings` (Calling also needs `sales.calling_admin`, as today) |
| System | Health, AI helper, Audit | as today; AI helper is today's block on the Health page, on its own page `/admin/ai-helper` |

The word "Admin" disappears from the menu; the pages it led to are all here.

### On a phone (under 768 px)

A slim top strip (brand, bell) and a bottom bar: the person's first three items and "More". More
opens a full-height sheet with every group, the Settings items, Help and Sign out. The Inbox
count shows on its bar item. The phone pill sits in the top strip, where the calling tests
expect it.

### The page beside the sidebar

The page column keeps its 1,120 px maximum and starts 32 px from the sidebar instead of being
centred. At 1,280 px wide with the sidebar open the page has 996 px; every page is checked at
that width (see Verification). An open side panel takes its room from the right, as today.

### What follows the menu

- Walk-throughs: each `data-guide` anchor that sits on a menu item today is put on the matching
  sidebar item, and every walk-through script that points at "the Sales tab" or "Admin" is
  re-read and corrected.
- Keyboard and screen readers: one `nav` named "Main" (or "Settings"), `aria-current` on the open
  item, the skip link still first, the fold button named for what it does.
- Help pages that describe the menu are updated in the release that turns it on for everyone.

## Roll-out, with extreme caution

1. **Build behind the switch, default Off.** The first release changes nothing anyone sees.
2. **Admins only.** The two Admins use it on live. Nobody else is affected.
3. **Everyone**, on the owner's word, after at least one working day of step 2.
4. **Remove the classic shell**, on the owner's word, in its own release.

Turning it off at any point is one click in Admin > Health; no release is needed.

Each of the four is its own pull request and its own "yes" from the owner before merge and
before deploy.

## Verification

- The existing browser suite runs unchanged with the switch Off and must stay green: it proves
  the classic shell is untouched.
- A second run of the same suite with the switch on Everyone, through one shared test helper
  that finds a place by name in whichever shell is on. Any test that needs a real change is
  listed in the pull request with the reason.
- The screen walk from the UI review (`ux-review/ux-pass-10-dec/scripts/`) for every role, at
  390, 1,280, 1,366 and 1,600 px, in both shells: no sideways scroll, no accessibility
  violations, no browser errors, no failed requests. The 12 most used screens are also compared
  by eye, before and after.
- Unit tests of the menu rules: for each built-in role and three custom ones, the items shown
  equal the pages that person may open (checked against the API's own answers, not a copied
  list).
- A call started on Today survives moving between three pages in the new shell, on laptop and
  phone widths.
- CI green on the pull request and on main, apart from the tests already known to be unreliable
  (`media-review.spec.ts:352`, `sharing.spec.ts:197`, and those listed on 10 and 11 Dec).

## Calls I made (correct any of them)

1. **No address changes in this step.** The mock implied one Settings area; here it is one menu
   over today's addresses. Moving the addresses can follow once the shell has settled.
2. **Only the two live counts now**; Home, Today and Parked counts in the next small release.
3. **The switch is studio-wide with an Admins-only stage**, not a per-person choice.
4. **The sidebar folds by itself under 1,200 px.**
5. **AI helper gets its own page under System**; its content does not change.
6. **Projects appears for everyone on the studio side**, where today people who land on Home
   reach the full list through Home.

## Left to the builder

Component names, the fold animation, the exact icon for each item, how the More sheet is
dismissed, and the name of the shared test helper.
