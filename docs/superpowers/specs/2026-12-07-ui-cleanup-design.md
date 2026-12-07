# UI cleanup: sign-in, one dropdown and date style, boxed lists

Date: 7 Dec 2026. Status: draft for the owner's approval.
Mockups: `ux-review/mock-ui-options.html` (sign-in E, controls A, lists B were chosen).

## Why

- Studio team members get stuck at sign-in. The page leads with the code box; staff who type their work
  email there see "code sent", and nothing arrives (codes are only for clients and freelancers, and the
  page must not reveal who has an account). Google sign-in is a small link at the bottom.
- The app mixes two kinds of each control: 33 browser dropdowns next to 6 of the app's own, and 17
  "yyyy-mm-dd" browser date boxes next to the app's own date picker. In the app's dropdown a long
  option name pushes the arrow out of the box.
- The main lists are long rows split by hairlines, with the same weight for everything. Clients and
  the team find them cluttered.

- A full audit (7 Dec 2026, `ux-review/ui-audit-7-dec.md`, 39 pages at laptop and phone width as
  Lead, Admin, Artist and Client) found more: five looks for buttons, status shown five ways, the
  project's Versions, Files and History hidden as small links at the bottom, too many controls per row,
  uneven headers, forms and empty states.

## Goals

1. Nobody on the team can end up waiting for a code that will never come.
2. One dropdown look and one date picker in the whole app; the arrow never leaves its box.
3. Lists read as clear, separate sections, calm and compact.
4. One way to do each thing: three button looks, one status label, one page header, one empty state.
5. Every row shows its one next action; nothing important is hidden at the bottom of a page.

## Non-goals

- A light theme, a table layout for projects, or the sales CRM.
- Changing what any page does, says or who can see it. Wording changes only where this design names them.
- Media player controls beyond their dropdown look.

## Anti-goals

- Signing in gets slower for clients (one extra click or step for them is a failure).
- A long name is cut with no way to read it.
- A page that was quick gets slow (the app's dropdown is heavier than the browser's).

## Approaches (chosen by the owner, 7 Dec 2026)

| Area | Options drawn | Chosen |
|---|---|---|
| Sign-in | A choose first, B Google on top, C two panels, D smart box, E branded split screen with tabs | **E**, with the client tab open by default |
| Dropdowns and dates | A filled field, B underline, C buttons and pills, D label inside, E chips and week strip | **A** |
| Lists | A cards with colour edge, B boxed sections, C columns, D table, E light theme | **B** |

## Design

### 1. Sign-in (option E)

```
┌──────────────────────────┬──────────────────────────────┐
│ [logo] Xperienz          │ [ Client or freelancer | Xperienz team ] │
│                          │                              │
│                          │  Welcome                     │
│  <tagline>               │  Email or WhatsApp number    │
│  <one line>              │  [______________________]    │
│  (brand panel, orange    │  [ Send me a code ]          │
│   glow on dark)          │                              │
└──────────────────────────┴──────────────────────────────┘
```

- Two tabs: **Client or freelancer** (first, open by default) and **Xperienz team**.
- Client tab: today's form (email or WhatsApp number, "Send me a code"), same rules and messages.
- Team tab: "Sign in with your company Google account" and one white **Sign in with Google** button,
  plus "Use your @<workspace domain> account."
- The brand panel shows the logo, a tagline and one line. It is hidden on phones; there the logo sits
  above the tabs.
- The code page (`/sign-in/code`) uses the same frame (brand panel, no tabs).

### 2. Dropdowns and dates (option A)

- Every dropdown in the app uses the app's own `Select`: grey filled field, arrow always at the right,
  a menu with a tick on the chosen item. The 33 browser `<select>`s are replaced.
- Long values end with "…" and show in full on hover; the arrow never leaves the box. Same in the menu.
- Every date uses the app's own `DatePicker`: the day in words ("Wed 23 Dec 2026") and a calendar
  under the field with Today, +1 week and Clear. The 17 browser date boxes are replaced.
- Long, searchable lists keep the existing `Combobox`.

### 3. Lists (option B)

- `List` becomes a box: a header row with the section name, a count and an optional note on the right
  ("oldest first"), then compact rows inside.
- `ListRow` gets a coloured dot for the kind of item (red: fix, orange: your move, blue: waiting on
  the client, green: on track, none: plain), the name in bold, the detail after it on the same line
  (cut with "…" when long), and its one action at the end of the row.
- Applies to every page using `List` (studio home, projects, project page sections, versions, admin
  lists). The client home, My work and the notifications page move onto `List` / `ListRow` so they
  share the look.

### 4. Buttons and links (audit S1–S4)

- Three looks only. **Orange**: the one main action of a page or dialog. **Outlined**: every other
  action. **Text link**: only to go to another page, or inside running text.
- The grey filled buttons ("Mark all as read", "Add holiday") become outlined; the round "+" on the
  project page gets its label.
- **One visible action per row.** Other actions move into the row's "⋯" menu, and the row itself
  opens its item. Home "Waiting on clients": "Client said…" stays, "Copy message" moves to "⋯".
  My work: the 3-way switch becomes a compact status dropdown, "Open project" goes (the row opens it).
- Names inside rows are plain bold text that highlights on hover, not underlined.

### 5. One status label (audit S5)

- A small pill with a colour by meaning, used everywhere a state is shown: red **Late**, amber
  **At risk**, blue **Waiting for you / on the client**, green **On track / Done**, grey
  **Not started / Built-in**. Replaces the coloured squares, triangles and arrows typed as text.
- The `Status` part becomes this pill; the 12 places that use it and the home and client home rows
  move onto it.

### 6. Page header and empty states (audit S6, S7)

- One header on every page: breadcrumb (small, always when the page is inside something), title,
  one line of detail under the title (never beside it), actions at the right.
- Every empty list or page uses `EmptyState`: one sentence and, where it makes sense, the action
  that fills it. A page with several empty sections says it once.
- Health's heading becomes "System health".

### 7. Project page (audit P3–P5)

- Tabs under the project title: **Overview, Versions, Files, History, People**, replacing the small
  links at the bottom right. On phones the tabs scroll sideways.
- Every milestone row shows the same status control.
- The History "⋯" menu moves into the header row.

### 8. Forms and the rest of the controls (audit S8, C1–C2, C6–C7)

- Forms sit in one column of fixed width; fields fill it; the main button sits at the end at full size.
- Time fields (2) keep the browser's time box, styled like the other fields.
- Browser `title=` hints (40) become the app's `Tooltip`, which also works on touch.
- Admin's tab row uses `Tabs`, and **Roles** becomes a tab next to People.
- Notifications: the filter applies at once (no "Apply"); "Mark all as read" moves into the header.
- Settings: email gets a switch too (locked on, with the reason), section headings at the normal size,
  the time zone field at full width.
- Schedule: "Fix" becomes a small outlined button; Zoom uses the app dropdown; "List" and the
  information button match.

### 9. Icons and phones (audit C4, S10)

- About 110 text symbols (arrows, ticks, triangles, crosses) become icons from the icon set.
- Phones keep the logo mark in the studio top bar.

## Calls I made (the owner can change any)

1. **Tagline:** "Films made with you, step by step." with "Review drafts, follow your project and
   approve in one place." Placeholder until the owner gives one.
2. **Tab order:** client tab first, because it is the default.
3. **The device remembers the tab.** After a team member signs in with Google, that browser opens the
   team tab next time. Anyone else still lands on the client tab.
4. **A team address in the client tab** shows at once: "This is a team address. Team members sign in
   with Google." with a button that switches to the team tab. This needs the API to tell the sign-in
   page the workspace domain (it is already public on the Google button's hint). No account is looked
   up, so it reveals nothing.
5. **"That account has no access yet"** (from a failed Google sign-in) shows on the team tab, which
   opens when that error is present.
6. **Time fields** (day start and end on the admin calendar, 2 places) stay the browser's own, styled
   like the other fields. A time picker is not part of this change.
7. **Days off in the calendar** (struck-out holidays, as in the mockup) are left out: most pages do not
   have the studio calendar loaded. A follow-up if wanted.
8. **Media player dropdowns** (video quality, model lighting, EXR view) also switch to `Select`, for
   one look everywhere.

## Testing

- Unit tests for the sign-in tab choice (default, remembered team tab, error opens team tab, team
  address hint) and for the date picker's day handling where it changes.
- Browser tests: 13 test files use `selectOption` on browser dropdowns (17 places) and 8 files type
  dates into date boxes (29 places). They move to the app's controls through two small test helpers
  (`pickOption`, `pickDate`). The full browser suite runs at the end, which needs Docker Desktop
  running on this PC.
- Screenshots of the sign-in page, a form with dropdowns and dates, and each list page at laptop and
  phone width, for the owner to check.

## Left to the builder

- Exact spacing, dot colours from the existing tokens, and how the list header looks with no note.
- The order of converting pages, as long as each commit keeps the tests green.
