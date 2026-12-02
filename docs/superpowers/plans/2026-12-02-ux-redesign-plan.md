# UX redesign: build plan

Spec: `docs/superpowers/specs/2026-12-02-ux-redesign-design.md` (binding). Detail: the reviewers' reports in the workspace folder `E:/Xplorazzi/project-management-cgi/ux-review/` (`client.md`, `lead.md`, `artist-admin.md`, `system.md`), owner answers in `owner-answers.md` (binding), coordinator decisions in `decisions.md`. The clickable prototype `E:/Xplorazzi/project-management-cgi/ux-prototype.html` (when present) shows the intended look and flow. Conflicts: owner answers, then spec, then this plan, then prototype, then reports.

Integration branch: `ux-redesign` (lane g). Nothing goes to `main` before the owner has reviewed.

## Global rules
- Business rules, permissions, RLS, audit and history stay exactly as they are unless an owner answer changes them. A client must never receive artist names, internal notes, "At risk", studio-only health reasons, or file names.
- Test first. Rust: targeted tests while working, one full run per slice at the end. Web: vitest for logic, Playwright for flows, axe on every changed screen, 390 and 1440 px, no sideways scroll, 44 px targets. Old specs are changed on purpose to the new design; a safeguard assertion (what a client may not see, permissions, confirm before telling the client, no lost typing) is never dropped or loosened: port it.
- Old addresses keep working.
- Keep `data-testid`s that specs use unless the element is gone.
- `npm run gen:api` after API changes; never hand-edit `openapi.json` / `schema.d.ts`.
- `cargo fmt --all --check`, clippy `-D warnings`, `npm run check` clean. `CARGO_INCREMENTAL=0`.
- Migrations: only the number given. Redefine a function from its latest definition across all migrations, and say which ones you redefined.
- Machine: own Postgres through `scripts/test-db.ps1 -Port N` (stop it at the end), own `E2E_PORT_OFFSET`. Never restart Docker Desktop or kill its processes; never touch `xperienz-*` or `twenty-*` containers; no prune; no `git stash`; never read `deploy/.env`; no live providers; no push. Do not touch the desktop app's browser pane. Scratch files go in your own named folder.
- Commit small. Message ends with the Co-Authored-By line of your model.
- Final report: what is done / partial / not done, evidence, what was not verified. Over-claiming is worse than an open item.

## Wave 1 (parallel)

### F: foundation (lane g, Postgres 5585, offset 200)
Tokens, type scale, accent rule (orange only on the main button), white focus, control lines (`system.md` 3.2, 3.3) in `lib/theme`; undefined `var()`s fixed with a test that every `var(--x)` exists. The 14 components of `system.md` 3.5 in `lib/ui` with entries in `/dev/ui-kit` and tests: TopBar, PageHeader, NowBlock, ListRow/List, SidePanel, OverflowMenu, InlineEdit (own mutator queue per row: two fast edits both arrive), Status, Button classes, Field, ActionBar, Toast with Undo, EmptyState, Dialog/Confirm. App layout: new TopBar and menus per `spec 4`, landing pages per role, phone header of one row. Every existing page must still work and look coherent with the new tokens. `docs/ui-components.md`: one short usage example per component for the next wave.

### S1: review rules (lane b, Postgres 5582, migration 0043)
1. **Late comments join the round.** A client send on a version whose latest counted round is still untouched joins that round instead of making a new one. "Untouched" = no comment of that round has been assigned or moved from open, and no new version was started for that milestone. Same powers and checks as a send. Round panel (`GET .../versions/{vid}/round`) tells the client `joins_round: n | null`. History and studio notice say comments were added to round n. Concurrency: decided under the project lock; test the race with a studio person assigning.
2. **Studio "done" on a fix**: assigned artist (or Lead) may set a comment to `done` = made, waiting for the next version (`PUT /api/projects/{id}/comments/{cid}/done {done: bool}`). The client's view is unchanged until the version that addresses it is shared. Sharing a version: the share preflight (`GET .../versions/{vid}/share-check`) returns `unchanged_files`, `done_comments` (pre-ticked to address), `open_comments`.
3. **Pasted feedback**: `POST .../versions/{vid}/logged-comments/bulk {items:[{body, item_id?}]}` (max 50, each body as now; without `item_id` a whole-version comment: pick the least invasive representation and say which). All or nothing.
4. **One recording**: `POST /api/projects/{id}/record {agreed, plan?, date_changes?:[{id, approve}], approve_version?, feedback_version?}` runs the existing record functions in the right order (plan, dates, feedback, approval) in one transaction, with each one's permissions, rules, history and audit. Extra keys refused.
5. **"I'm done"**: a client member tells the client lead(s): `POST .../versions/{vid}/ready`, at most one notice per person per version per 12 hours, in-app plus their channels, category `reviews`; never to the studio.
6. Client reviewers sending other people's comments: the round panel lists per author the unsent counts.

### S2: lists and status (lane d, Postgres 5583, migration 0044 only if needed)
1. `GET /api/home/studio`: `needs_you[]`, `waiting[]`, `running[]` per spec 5 Studio home; each item: kind, project (id, name, client), sentence parts as data (not prose), since, due, overdue_days, action kind and target ids. Items only for what the caller can act on. Kinds: unassigned_feedback, version_ready_to_share, extra_round, plan_not_sent, client_late (with the known dates), client_not_signed_in, double_booking, delivered_archive. One source of truth with the digest; the digest gains the same groups.
2. Health reason as data on the studio project and home (from the digest's existing sentence source). Clients: `late` with the milestone and agreed date only when an agreed date is missed; "at risk" never leaves the API for a client (change the client shapes and their tests).
3. Project page data: `GET /api/projects/{id}/overview` (studio): now items for this project, milestones with dates, status, people, latest version and its review state and open/unassigned/done comment counts, pending date change. One request, constant number of queries.
4. Client project: `GET /api/projects/{id}/progress` gains `your_turn` (first need), `next_from_us` (exists), one timeline row per milestone with its latest shared version and state, and `files_ready`.

### S3: starting work (lane e, Postgres 5584, migration 0045)
1. **New project in one call**: extend `POST /api/projects`: `code` optional (generated, unique per studio, readable), `delivery_date`, `template_id`, `client_person {name, contact}`, company by id or new name. Milestone dates spread backwards from the delivery date over the studio's working days (pure function in domain, property-tested; proportional to template lengths when stored, else equal), not flagged placeholder. One transaction. A date too soon is accepted with a warning code.
2. `PATCH` a project's company while nothing was ever sent to or shared with a client and no client person was invited; otherwise `422 company_fixed`.
3. `PUT /api/projects/{id}/plan/table`: edit several milestones (name, dates, people, order, add, remove) in one transaction with the existing rules.
4. **Invitations and messages name project and thing** (owner answer 3): email and WhatsApp content, link straight to the thing and kept through sign-in; sending a plan to an invited person sends the invitation with the plan in it. Update the WhatsApp template list and `docs` for the owner's Meta submission. Old template names stay valid in config.
5. Sign-in: the request endpoint works out the channel from what was typed (explicit channel still accepted).
6. Assignment messages are held 30 seconds and dropped when undone in that time (with the "no longer yours" notice).
7. Freelancer access end: shown in `/api/me`, in-app and email notice 3 days before, once.

## Wave 2 (after F and the matching S)
- **W1 review room**: `/projects/[id]/versions/[vid]` both sides, every state of spec 5; marks, video, 3D, compare, second review; feedback board merged into it (old address lands there).
- **W2 client**: sign-in, code, home, project, files (brief + finals), people, history, invitations; phone first.
- **W3 studio**: home; "Client said..." sheet; project page; People panel; new project; plan table; final delivery; history.
- **W4 team**: My work, upload flow, versions, schedule.
- **W5 admin**: people/roles, clients, calendar, health, audit, settings, notifications, unsubscribe.

## Wave 3
Merge, full suites, independent critique walking every task of the four reviews and counting clicks again, fixes, screenshots before/after, owner review pack.
