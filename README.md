# Xperienz studio portal

Where clients review CGI work, the studio plans who does what, and everyone sees how far a
project is. This repository holds **Plan 1** (the foundation: sign-in, people, roles and
permissions, the admin screens and the deployment) and **Plan 2** (projects, milestones, tasks,
sending a plan to the client, agreed dates that only move with the client's approval, and
computed stage and health). The review, schedule and notification features come next.

- Design: [`docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`](docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md)
- Plan 1: [`docs/superpowers/plans/2026-11-28-plan-01-foundation.md`](docs/superpowers/plans/2026-11-28-plan-01-foundation.md)
- Plan 2: [`docs/superpowers/plans/2026-11-29-plan-02-projects-and-plans.md`](docs/superpowers/plans/2026-11-29-plan-02-projects-and-plans.md) and its [build record](docs/superpowers/plans/2026-11-29-plan-02-record.md)
- Stack research: [`docs/research/tech-stack.md`](docs/research/tech-stack.md)

## What is in it

| Part | Where | What |
|---|---|---|
| API | `crates/api` | Rust + Axum. Sign-in, sessions, invitations, roles, preview-as, projects, plans and date changes, OpenAPI contract |
| Permissions and planning rules | `crates/domain` | The capability catalogue, the single `can()` every request goes through, and the pure planning rules (health, stage, what an edit does to a plan) |
| Database | `crates/db` | PostgreSQL schema, forced row-level security, the only place that touches data |
| Providers | `crates/providers` | Email (Amazon SES) and WhatsApp (Meta Cloud API), each behind a trait with a fake |
| Web | `web` | SvelteKit (server-rendered): sign-in, projects home (list and board), the plan editor, the client's project page, admin people, roles, clients and calendar |
| Deploy | `deploy` | Dockerfiles, Compose, Caddy (TLS), database role setup |

How access works, in one paragraph: every request carries a server-side session; the API loads the
person's capabilities **fresh on each request** and asks `can(person, capability, project)`;
Postgres independently refuses rows outside the person's projects (forced row-level security with a
non-owner login). Anything a person cannot access is answered `404`, never `403`. Clients and
studio staff get different response shapes, so restricted data is absent, not hidden.

## Run it locally

You need Rust (see `rust-toolchain.toml`), Node 24 and PostgreSQL 18.

```powershell
# 1. A project-local Postgres on port 5544 (Windows). On first run it creates the roles and database.
powershell -File scripts/dev-db.ps1

# 2. Settings: copy and edit. `DATABASE_URL` must stay the migrator URL (tests create databases).
copy .env.example .env

# 3. Apply the schema, then start the API (http://127.0.0.1:8080)
cargo run -p api --bin migrate
cargo run -p api

# 4. Start the web app (http://localhost:5173; /api is proxied to the API)
cd web; npm install; npm run dev
```

Media (uploads, previews) needs the local object storage and, to process files, the media
worker:

```powershell
# Garage on localhost:3900 with the bucket xperienz-dev (Docker); .env.example points at it.
powershell -File scripts/dev-storage.ps1
# The worker in its tool image (ffmpeg, libvips, OpenImageIO, glTF tools): the general pool
# (stills, models, finals, briefs) and the video pool.
docker compose -f deploy/docker-compose.dev.yml --profile worker up -d worker-dev worker-dev-video
```

`cargo run -p worker --bin xp-worker` works too (with `WORKER_DATABASE_URL`, `WORKER_POOL` and
`SCRATCH_DIR` from `.env.example`), but only processes files when ffmpeg, vips, oiiotool,
gltf-transform, gltf-validator, glb-clean and ktx are on the `PATH`; the container has them.
Worker tests that need the tools run in the test image:
`docker compose -f deploy/docker-compose.dev.yml --profile worker run --rm --no-deps worker-test`.

With Docker instead of the Windows script: `docker compose -f deploy/docker-compose.dev.yml up`
starts Postgres on port 5544 with the same roles.

**Migration order on an existing database.** `0018_gate_fixes` was written on `main` while
`0016_jobs` and `0017_media` were still on the Plan 3 branch, so a database migrated from `main`
before Plan 3 merged has 0018 applied but not 0016/0017. That is expected: `migrate` (sqlx)
applies every version not recorded yet, lower ones included, so the next run adds 0016, 0017
and the newer ones. 0016 stops with `role xp_worker is missing` until the worker role exists
(`deploy/roles/add-worker-role.sql`); create it first. Never renumber or edit an applied
migration: a changed checksum stops `migrate`.

Locally, email and WhatsApp are **fakes** (`EMAIL_PROVIDER=capture`, `WHATSAPP_PROVIDER=fake`):
nothing is ever sent. Signing in with a code is therefore tested through the test-only endpoints
below, not by waiting for an email.

### First run: create the studio and the first Admin

```powershell
$env:MIGRATOR_DATABASE_URL = "postgres://xp_migrator:xp_migrator_dev@127.0.0.1:5544/xperienz"
$env:GOOGLE_WORKSPACE_DOMAIN = "xperie.nz"   # the Admin's email must belong to it
cargo run -p api --bin bootstrap -- --studio-name "Xperienz" --admin-email you@xperie.nz --admin-name "Your Name"
```

It applies the migrations, creates the studio and the six built-in roles, and invites you as the
first Admin; you become active when you first **sign in with Google**. It is safe to run again: it
changes nothing once an Admin exists, except that it issues a fresh invitation if yours expired
before you signed in.

## UI kit

Interactive widgets come from one small kit in `web/src/lib/ui`, built on [Bits UI](https://bits-ui.com) v2
(headless, pinned in `web/package.json`) and styled with `web/src/lib/theme/tokens.css` and `ui-kit.css`.
Each wrapper documents its props in its own file. **Screens must not hand-roll these widgets**: no
`<dialog>`, no custom dropdowns, popovers, tooltips, tabs or calendars. If the kit lacks something, add it
to the kit.

| Need | Use |
| --- | --- |
| Something that must be answered or finished before going on (confirm, short form) | `Dialog` (a yes/no question: `confirmAction()`; recording a client decision: `recordDecision()`) |
| A list of actions behind one button ("More") | `Menu` |
| Choose one value from a short list | a plain native `<select class="field">` (accessible, best on phones); `Select` only when the list needs hints, custom styling or must live inside a popover |
| Find a person or item in a long list by typing | `Combobox` (`multiple` for several) |
| A small panel next to a control or at a point (comment pins on video frames, 3D points) | `Popover` (`anchor={{ x, y }}` for a point) |
| A short hint on an icon button | `Tooltip` (never the only place something is said) |
| Sibling views of one screen | `Tabs` |
| A calendar day / a first and last day (`YYYY-MM-DD`, IST, `istToday`) | `DatePicker` / `DateRangePicker` |

Every wrapper has 44px targets, a visible focus ring, no motion under `prefers-reduced-motion`, correct
roles and labels, and works on a phone. `/dev/ui-kit` (only with `PUBLIC_TEST_HARNESS=1`) shows them all;
`web/tests/e2e/ui-kit.spec.ts` runs axe and keyboard-only checks on each at 1280px and 375px.

## Settings

`.env.example` (local) and `deploy/.env.example` (production) list every setting with comments.
The important ones:

| Setting | Meaning |
|---|---|
| `APP_DATABASE_URL` | Runtime login (`xp_app`, not an owner: row-level security applies) |
| `MIGRATOR_DATABASE_URL` | Schema owner (`xp_migrator`): migrations and bootstrap only |
| `DATABASE_URL` | Local only: used by the test harness, must be the migrator URL |
| `APP_ORIGIN` | The public address (`https://…` in production). Cookies are `Secure` exactly when it is https |
| `OTP_HMAC_SECRET` | ≥ 32 random bytes; keys sign-in code hashes and the OAuth state cookie |
| `GOOGLE_*` | Staff sign in with Google Workspace; register `<APP_ORIGIN>/api/auth/google/callback`. `GOOGLE_WORKSPACE_DOMAIN` may list several domains, comma-separated |
| `EMAIL_PROVIDER`, `SES_*` | `capture` (local) or `ses` |
| `WHATSAPP_PROVIDER`, `WHATSAPP_*` | `fake` (local) or `meta` |
| `TRUST_PROXY` | `true` only behind Caddy, so rate limits use the real client address |

## Tests

```powershell
cargo test --workspace                       # API, permissions, database isolation, bootstrap
cargo test -p api --test it roles_admin::     # one test file (all integration tests of a crate are one binary)
cargo clippy --all-targets -- -D warnings
cd web
npm run check                                # types
npx playwright install chromium              # once
npx playwright test                          # browser tests (starts the API and the web app)
```

Integration tests live in `crates/<crate>/tests/it/`; list a new file in that folder's `main.rs`. Runs that
share the dev Postgres at the same moment can clash on test-database names (`pg_database_datname_index`):
rerun once the other run finishes.

Fast, isolated test databases: `powershell -File scripts/test-db.ps1 -Port 5550` starts a throwaway Postgres in
Docker (durability off) and prints `DATABASE_URL`, `APP_DATABASE_URL` and `MIGRATOR_DATABASE_URL`; export them
in the shell before `cargo test`. Use one port per parallel run (5550, 5551, …) so runs never clash; `-Stop`
removes it. Prefer `cargo test -p api --test it <module>::`; avoid `cargo test -p db` on its own (it resolves
different features and recompiles many crates). The script also migrates the container's `template1`, so every
test database starts already migrated (about 0.3 s saved per test); re-run it after adding a migration.

`bacon` (`cargo install --locked bacon`, once) rebuilds the tests on every save (`bacon.toml`): leave it running
and a `cargo test …` starts at once instead of waiting 20–60 s for the build. `bacon clippy` runs clippy instead.

The browser tests run the real API built with the `test-endpoints` feature, which adds
`/api/test/seed`, `/api/test/sign-in-as` and `/api/test/last-email`. **That feature is never part
of a normal or release build.** They run on 3 workers in parallel (`E2E_WORKERS` changes it; up to 4 can
upload media), each with its own API (`:8080`, then `:8091`, `:8092`, …; 8081 is the production smoke tests'),
web server (`:5173 + n`) and database: worker 0 wipes the
`xperienz` development database, worker n the `xperienz_e2e_<n>` database. `E2E_DB_PORT=5550` puts them on a
`scripts/test-db.ps1` container instead of the dev Postgres.

Two checkouts (worktrees) can run their browser suites at the same time when each sets its own
`E2E_PORT_OFFSET` and its own `E2E_DB_PORT`: the offset is added to every port above, including the production
smoke tests' (`8081`, `4173`). Use `0`, `200` or `400`: the Garage bucket's CORS
(`scripts/dev-storage.ps1`, re-run it once after pulling this) allows the web ports 5173–5176 and 4173 at those
three offsets only, so another offset runs the suite but the media uploads fail.

```powershell
$env:E2E_DB_PORT = 5562; $env:E2E_PORT_OFFSET = 200   # a second checkout
npx playwright test
```

### The API contract

The API documents itself at `GET /api/openapi.json`. `npm run gen:api` (in `web/`) regenerates
`web/src/lib/api/schema.d.ts` from it; CI fails if the committed file is out of date.

## Deploy

```powershell
copy deploy\.env.example deploy\.env        # fill it in
docker compose -f deploy/docker-compose.yml --env-file deploy/.env up -d      # pulls the images CI built; never `--build` on the small server
docker compose -f deploy/docker-compose.yml --env-file deploy/.env run --rm bootstrap `
    --studio-name "Xperienz" --admin-email you@your-domain.com
```

Caddy serves `https://<APP_HOST>` (certificate obtained and renewed automatically): `/api/*` goes
to the API, everything else to the web app. Both containers run as non-root users.

Backups, restore, updates, password rotation and the expand-then-contract rule for schema
changes: [`deploy/backup/README.md`](deploy/backup/README.md). **Upgrading a server from a
release without media** needs the steps of its section 6 ("Plan 3 upgrade") first.


## Known limits of this release

These were **not verified** here, and need a real check before the first client is invited:

- The Docker images build and the production stack starts (checked 2026-11-29 on a developer
  machine: Caddy TLS, security headers, migrate and bootstrap, test endpoints absent, the API
  holds no owner credentials). Still run it once on the real server.
- Google Workspace sign-in, Amazon SES and the Meta WhatsApp Cloud API were exercised only against
  fakes and local mock servers, never the live services.
- Real-device behaviour (WhatsApp's in-app browser, iPhone) is untested; see the design document,
  §14 and `docs/operations/launch-checklist.md` section 9.

Before launch work through `docs/operations/launch-checklist.md` (owner tasks, server, backups,
real devices, go/no-go) and `docs/operations/security-checklist.md` (what each security test
guarantees, and the accepted residual risk).

### Launch blockers (must be done before the studio is exposed to the internet)

The final review judged these safe to merge but not safe to expose:

- ~~**Unbounded sign-in records.**~~ Closed by Plan 8 H6 (migration 0030) and the E2E fix round
  (0032): every code request, malformed ones included, counts toward the per-address (per /64
  for IPv6) limit and the per-identifier limits: 3 codes per 15 minutes from one browser, and at
  most 10 per hour for one email or phone number across browsers. A request over them stores and
  sends nothing (the answer is the same `202`); reaching the hourly ceiling for a real person
  sends the Admins one alert a day. The worker purges expired `otp_challenges` after 24 hours,
  `otp_send_log` after 48 hours, ended `sessions` after 30 days and `invite_throttle_log` after
  7 days.
- ~~**No cap on failed guesses per person across codes.**~~ Closed by Plan 8 H6 and the E2E fix
  round (0032). Codes stay 6 digits; wrong codes for one email or phone number are counted
  within 24 hours, per browser and across browsers:
  - from one browser, 20 wrong codes stop that browser ("Too many wrong codes",
    `422 too_many_attempts`), even with a fresh code;
  - across browsers, from 10 wrong codes a browser that never signed in must wait after each
    failure (15 s, doubling, at most 15 minutes: `429 rate_limited`, `limit: signin`, with
    `Retry-After`), and from 30 such browsers are stopped for the day and the Admins get one
    alert ("Many wrong sign-in codes for one person");
  - a browser that signed in successfully before carries a signed known-device cookie
    (`xp_known_device`, 90 days) and skips the cross-browser slowdown, the stop and the
    per-identifier send ceiling, so someone guessing elsewhere cannot lock the person out of
    their own browser. The device has its own limits (20 wrong codes a day, 10 code requests an
    hour), counted by the random id inside the cookie. The cookie ends at sign-out, when an Admin
    clears the sign-in lock or ends the person's sessions, and when their email or phone changes.
  Unknown identifiers are throttled exactly alike, so the answers reveal nothing about who has
  an account. At most about 30 guesses a day reach one person's codes from new browsers. An
  Admin's "Clear sign-in lock" on the person's page forgets the wrong codes and code requests.
  Admins and Leads sign in with Google and are not affected.
- ~~Row-level security covered projects only.~~ Closed by Plan 2 (migrations 0006, 0007 and 0009):
  a client context can no longer read staff users, studio members, other companies, other
  companies' people, invitations, the audit log, or the studio-only planning tables (tasks,
  assignees, delay flags), and can write nothing except confirming a plan and deciding a date
  change. What remains: a client context can still read the *rows* of internal milestones
  (names, statuses, dates) of its own projects directly in SQL, because the client's progress line
  needs their names; the API never sends the dates. Likewise a client context can read, in SQL,
  the opaque ids of studio users on its own projects' decision rows: `recorded_by` of an on-behalf
  record, `actor_id` of a studio entry in the project history, and the decider and sender columns
  of plans and date changes (Plan 3B). The API never sends them to a client, and the studio users
  themselves (names, contacts) are not readable by clients. Re-assessed by Plan 8 H6 and kept (option (a)): a
  client context can read no studio user, membership or studio invitation, so none of these ids
  (nor a project's client contact id, Plan 6) can be turned into a person; the test
  `client_cannot_resolve_recorded_by_to_a_person` holds it. The write guard (a transaction-local
  "change window") stops a mistaken query, not an attacker who can already run arbitrary SQL as
  the app role.

### Good to know

- The running API is deliberately **not given** the schema owner's database password
  (`MIGRATOR_DATABASE_URL`): only the one-shot `migrate` and `bootstrap` commands use it.
- The database owner role must be named `xp_migrator` (the database guards recognise it by name);
  `deploy/initdb-prod/01-roles.sh` creates it.
- The browser-test endpoints refuse to run unless the app's address is `http://localhost…` or
  `http://127.0.0.1…`, and the feature cannot be compiled into a release build.
- `roles.manage` and `users.manage` are effectively Admin powers (someone holding them can grant
  themselves anything): give them only to people you would make an Admin.
