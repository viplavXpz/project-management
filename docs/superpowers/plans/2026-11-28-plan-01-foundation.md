# Plan 1 — Foundation: identity, permissions, sign-in, admin, app shell

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A running Xperienz portal where staff sign in with Google Workspace and clients/freelancers with one-time codes, Admins manage users and custom roles with all guardrails, and every API read is scoped by `can()` plus forced Postgres row-level security, so later plans build features on a proven-safe base.

**Architecture:** Cargo workspace with a pure `domain` crate (capability catalogue and `can()`), a `db` crate (sqlx, migrations, row-level security), an `auth` crate (OTP, Google OIDC, sessions) and an `api` binary (Axum, OpenAPI via utoipa). A SvelteKit app renders pages server-side and calls the API with the user's session cookie; Caddy serves both on one origin (`/api/*` → API, everything else → web).

**Tech Stack:** Rust stable (2024 edition), Axum 0.8, sqlx 0.8 (Postgres, offline mode), utoipa 5, tokio, tower-http, `openidconnect` crate, `aws-sdk-sesv2`, reqwest; PostgreSQL 18; SvelteKit 2 + Svelte 5 + TypeScript, `openapi-typescript`, Playwright, Vitest; Docker Compose, Caddy 2.

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md` (read §3, §9, §10, §15 before starting).

**Plan sequence (this is Plan 1 of 8):** 1 Foundation · 2 Projects, milestones, tasks, plans, date changes · 3 Uploads, storage, media processing, watermarks · 4 Review (video, image, 3D), comments, rounds, fixes · 5 Schedule and My work · 6 Client home/progress, final delivery, brief uploads · 7 Notifications, live updates, reminders · 8 Production hardening (deploy, monitoring, backups, device tests). Plan 1 only creates the minimal `projects` table needed to prove isolation; Plan 2 extends it.

## Global Constraints

- Repo root: `E:\Xplorazzi\project-management-cgi\xperienz-portal\` (new git repo). The reference folders `cgi-project-management*` are never imported or copied from.
- Every tenant-owned row carries `studio_id uuid not null`; include it in foreign keys and uniqueness scopes (spec §15).
- Code checks capabilities only through `domain::can()`; never compares role names (spec §3).
- Anything the caller cannot access returns **404 Not Found**, never 403 (spec §3).
- Responses are per-audience structs; restricted fields are absent, not null (spec §3).
- The app connects to Postgres as role `xp_app` (not table owner, not superuser); every table has `ENABLE` and `FORCE ROW LEVEL SECURITY` (spec §10).
- Staff sign in only with Google Workspace; the signed `hd` claim must equal `GOOGLE_WORKSPACE_DOMAIN`; identify staff by `sub` (spec §9).
- Clients and freelancers sign in only with one-time codes by email or WhatsApp; 30-day sessions; **no link ever authenticates** (spec §9).
- Studio calculations use `Asia/Kolkata`; API returns instants as RFC 3339 UTC and plain dates as `YYYY-MM-DD`; the browser formats instants in the viewer's local zone (spec §15).
- Invitations expire after 7 days; freelancer access ends at 23:59:59 IST on the end date; the last active Admin cannot be removed or downgraded (spec §3, §9).
- Look: neutral grey dark theme, single accent `#E26F26`; client flows usable at 375 px; WCAG 2.2 AA contrast; visible focus (spec §8).
- External providers are behind traits; local/dev/test use fakes and never send real email or WhatsApp.
- All code AI-written: no `unwrap()`/`expect()` in non-test Rust code paths reachable from requests; `cargo clippy -- -D warnings` must pass.

## Review Focus

1. **A signed-in client opens a forwarded link to a project they are not invited to** → 404 with no project name or existence leak, identical to a non-existent id. Test: Task 6 `client_cannot_see_uninvited_project_same_company`.
2. **An Admin removes a capability from a role while its holders are signed in** → their very next request is denied; no per-session cache of capabilities. Test: Task 9 `capability_removal_applies_on_next_request`.
3. **Freelancer end date at the IST day boundary** → access works at 23:59:59 IST on the end date and is refused at 00:00:00 IST the next day, regardless of server time zone. Test: Task 7 `freelancer_access_ends_at_ist_midnight`.
4. **The same person types their email in different case or with spaces, or their phone as `98765 43210` / `+91-98765-43210`** → resolves to one identity; codes and invitations match. Test: Task 5 `identifier_normalisation_variants_match`.
5. **A staff (Google) email is typed into the client code sign-in** → the response is identical to any other request (no account enumeration) and no code is sent. Test: Task 5 `otp_request_for_staff_email_sends_nothing_same_response`.

---

## File structure

```
xperienz-portal/
  Cargo.toml                         # workspace
  rust-toolchain.toml
  crates/domain/src/{lib.rs, capability.rs, principal.rs, can.rs, ids.rs, clock.rs, identifier.rs}
  crates/db/src/{lib.rs, tx.rs, users.rs, roles.rs, memberships.rs, projects.rs, sessions.rs, otp.rs, invitations.rs, audit.rs, principal_loader.rs}
  crates/db/migrations/0001_foundation.sql
  crates/db/migrations/0002_rls.sql
  crates/auth/src/{lib.rs, otp.rs, session.rs, google.rs, rate_limit.rs}
  crates/providers/src/{lib.rs, email.rs, whatsapp.rs}
  crates/api/src/{main.rs, config.rs, state.rs, error.rs, extract.rs, openapi.rs}
  crates/api/src/routes/{health.rs, auth.rs, me.rs, projects.rs, admin_users.rs, admin_roles.rs, invitations.rs, preview.rs}
  crates/api/tests/{common/mod.rs, *.rs}
  web/                                # SvelteKit app
    src/lib/api/{client.ts, schema.d.ts}
    src/lib/theme/tokens.css
    src/hooks.server.ts
    src/routes/(auth)/sign-in/..., src/routes/(app)/..., src/routes/(app)/admin/...
    tests/e2e/*.spec.ts
  deploy/{docker-compose.dev.yml, docker-compose.yml, Caddyfile, api.Dockerfile, web.Dockerfile}
  docs/superpowers/{specs,plans}/     # moved here in Task 1
  .github/workflows/ci.yml
  .env.example
```

---

### Task 1: Repository, workspace, dev database, CI and health check

**Files:**
- Create: everything under "File structure" that is a config file: `Cargo.toml`, `rust-toolchain.toml`, `crates/*/Cargo.toml`, `crates/api/src/{main.rs,config.rs,state.rs,routes/health.rs}`, `deploy/docker-compose.dev.yml`, `.env.example`, `.gitignore`, `.github/workflows/ci.yml`
- Move: `E:\Xplorazzi\project-management-cgi\docs\superpowers\*` → `xperienz-portal/docs/superpowers/`, and `reports/CGI review platform tech stack.md` → `xperienz-portal/docs/research/tech-stack.md`
- Test: `crates/api/tests/health.rs`

**Interfaces:**
- Produces: `api::build_app(state: AppState) -> axum::Router`; `AppState { db: sqlx::PgPool, config: Arc<Config>, clock: Arc<dyn domain::clock::Clock>, email: Arc<dyn providers::EmailSender>, whatsapp: Arc<dyn providers::WhatsAppSender> }`; `Config::from_env() -> Result<Config, ConfigError>`.
- Produces: `GET /api/health` → `200 {"status":"ok","db":"ok"}`.

- [ ] **Step 1:** `git init` in `xperienz-portal/`; `.gitignore` covers `target/`, `node_modules/`, `.env`, `.env.*` except `.env.example`, `web/.svelte-kit/`, `.superpowers/`.
- [ ] **Step 2:** `deploy/docker-compose.dev.yml` runs `postgres:18` on host port `5544`, db `xperienz`, superuser `postgres` / `postgres_dev`; init script creates login role `xp_app` (password `xp_app_dev`, `NOSUPERUSER NOBYPASSRLS`) and `xp_migrator` (owner of schema `app`). `.env.example` lists every variable `Config` reads: `DATABASE_URL` (xp_app), `MIGRATOR_DATABASE_URL`, `APP_ORIGIN`, `SESSION_COOKIE_NAME=xp_session`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_WORKSPACE_DOMAIN`, `EMAIL_PROVIDER=capture|ses`, `SES_REGION`, `SES_FROM`, `SES_OTP_CONFIGURATION_SET`, `WHATSAPP_PROVIDER=fake|meta`, `WHATSAPP_PHONE_NUMBER_ID`, `WHATSAPP_TOKEN`, `WHATSAPP_OTP_TEMPLATE`, `STUDIO_TIMEZONE=Asia/Kolkata`.
- [ ] **Step 3: Write the failing test** `crates/api/tests/health.rs::health_reports_db_ok` — builds the app against a `#[sqlx::test]` pool, calls `GET /api/health`, asserts status 200 and body `{"status":"ok","db":"ok"}`.
- [ ] **Step 4:** Run `cargo test -p api --test health` → FAIL (no route).
- [ ] **Step 5:** Implement `build_app` with the health route (`SELECT 1` through the pool), JSON error type, `tower_http::trace`.
- [ ] **Step 6:** Run `cargo test -p api --test health` → PASS.
- [ ] **Step 7:** CI workflow: start Postgres 18 service, run migrations as `xp_migrator`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace`, then `npm ci && npm run check && npm run test && npx playwright test` in `web/` (web steps tolerate absence until Task 11).
- [ ] **Step 8: Commit** `chore: scaffold workspace, dev db, CI and health check`.

---

### Task 2: Capability catalogue, principal and `can()`

**Files:**
- Create: `crates/domain/src/{capability.rs, principal.rs, can.rs, ids.rs}`
- Test: `crates/domain/src/can.rs` (unit tests module)

**Interfaces:**
- Produces:
  - `enum Side { Studio, Client }`; `enum ProjectScope { All, Assigned }`
  - `enum Cap` (serde snake-case dotted keys via `#[serde(rename = "...")]` and `Cap::key() -> &'static str`, `Cap::from_key(&str) -> Option<Cap>`), with `Cap::meta() -> CapMeta { group: &'static str, label: &'static str, sides: Sides, mutating: bool, studio_global: bool }`
  - `enum Sides { StudioOnly, ClientOnly, Both }`
  - `struct CapSet(BTreeSet<Cap>)`
  - `struct RoleGrant { role_id: RoleId, caps: CapSet, scope: ProjectScope }`
  - `struct Principal { user_id: UserId, studio_id: StudioId, side: Side, studio_role: Option<RoleGrant>, memberships: HashMap<ProjectId, RoleGrant>, preview_of: Option<UserId> }`
  - `fn can(p: &Principal, cap: Cap, project: Option<ProjectId>) -> bool`
  - `fn client_offerable_caps() -> Vec<Cap>` and `fn studio_offerable_caps() -> Vec<Cap>`
- ID newtypes in `ids.rs`: `StudioId, UserId, RoleId, ProjectId, ClientCompanyId, InvitationId` wrapping `uuid::Uuid` (v7).

The full catalogue for the product (later plans use these keys; define all now):

| Key | Group | Sides | Mutating | Studio-global |
|---|---|---|---|---|
| `project.view` | Projects | Both | no | no |
| `project.create` | Projects | StudioOnly | yes | yes |
| `project.edit` | Projects | StudioOnly | yes | no |
| `project.archive` | Projects | StudioOnly | yes | no |
| `milestone.edit` | Planning | StudioOnly | yes | no |
| `milestone.view_internal_work` | Planning | StudioOnly | no | no |
| `task.edit` | Planning | StudioOnly | yes | no |
| `task.assign` | Planning | StudioOnly | yes | no |
| `plan.send` | Planning | StudioOnly | yes | no |
| `plan.confirm` | Planning | ClientOnly | yes | no |
| `date_change.request` | Planning | StudioOnly | yes | no |
| `date_change.decide` | Planning | ClientOnly | yes | no |
| `delay_flag.view` | Planning | StudioOnly | no | no |
| `studio_note.post` | Planning | StudioOnly | yes | no |
| `schedule.view_all` | Schedule | StudioOnly | no | yes |
| `schedule.edit` | Schedule | StudioOnly | yes | yes |
| `version.view_internal` | Review | StudioOnly | no | no |
| `version.view_shared` | Review | Both | no | no |
| `version.upload` | Review | StudioOnly | yes | no |
| `version.share` | Review | StudioOnly | yes | no |
| `version.approve` | Review | ClientOnly | yes | no |
| `comment.create` | Review | Both | yes | no |
| `comment.assign` | Review | StudioOnly | yes | no |
| `comment.resolve_own` | Review | StudioOnly | yes | no |
| `comment.resolve_any` | Review | StudioOnly | yes | no |
| `feedback.send` | Review | ClientOnly | yes | no |
| `round.mark_not_counted` | Review | StudioOnly | yes | no |
| `extra_round.request` | Review | ClientOnly | yes | no |
| `extra_round.decide` | Review | StudioOnly | yes | no |
| `watermark.manage` | Review | StudioOnly | yes | no |
| `files.view_internal` | Files | StudioOnly | no | no |
| `brief.upload` | Files | Both | yes | no |
| `final.upload` | Files | StudioOnly | yes | no |
| `final.download` | Files | Both | no | no |
| `people.view_artist_names` | People | StudioOnly | no | no |
| `people.view_client_contacts` | People | StudioOnly | no | no |
| `client.invite` | People | Both | yes | no |
| `users.manage` | Admin | StudioOnly | yes | yes |
| `roles.manage` | Admin | StudioOnly | yes | yes |
| `settings.manage` | Admin | StudioOnly | yes | yes |
| `audit.view` | Admin | StudioOnly | no | yes |
| `preview_as.use` | Admin | StudioOnly | no | yes |

`can()` rules (write these as the algorithm; tests pin them):
1. If `p.preview_of.is_some()` and `cap.meta().mutating` → `false`.
2. Studio side: requires `studio_role` containing `cap`. If `project` is `None`: return `cap.meta().studio_global`. If `Some(id)`: scope `All` → `true`; scope `Assigned` → `memberships.contains_key(id)`.
3. Client side: `studio_role` is ignored (must be `None`); requires `project = Some(id)`, a membership for `id`, and its caps containing `cap`; studio-only caps are always `false` even if present in data.

- [ ] **Step 1: Write the failing tests** in `can.rs`:
  - `admin_scope_all_can_view_any_project`: Admin principal (scope All, all StudioOnly+Both caps) → `can(.., Cap::ProjectView, Some(random))` is true.
  - `artist_sees_only_assigned_project`: scope Assigned with membership in A → true for A, false for B.
  - `client_needs_membership_for_each_project`: client with membership in A (caps `project.view`) → false for B with the same company.
  - `client_never_gets_studio_only_cap_even_if_stored`: client membership caps include `Cap::VersionViewInternal` → `can` returns false.
  - `preview_denies_mutating`: Admin principal with `preview_of = Some(..)` → `Cap::ProjectView` true, `Cap::ProjectCreate` false.
  - `studio_global_caps_need_no_project`: Lead with `schedule.view_all` → true for `None`; `project.edit` with `None` → false.
  - `client_offerable_excludes_locked`: `client_offerable_caps()` contains none of `version.view_internal`, `files.view_internal`, `milestone.view_internal_work`, `people.view_artist_names`, `schedule.view_all`, `project.create`.
  - `every_cap_key_round_trips`: for every `Cap`, `Cap::from_key(c.key()) == Some(c)`.
- [ ] **Step 2:** `cargo test -p domain` → FAIL.
- [ ] **Step 3:** Implement the types and `can` per the rules above (use `strum::EnumIter` for iteration).
- [ ] **Step 4:** `cargo test -p domain` → PASS.
- [ ] **Step 5: Commit** `feat(domain): capability catalogue and can()`.

---

### Task 3: Clock and identifier normalisation

**Files:**
- Create: `crates/domain/src/{clock.rs, identifier.rs}`
- Test: unit tests in each file

**Interfaces:**
- Produces: `trait Clock: Send + Sync { fn now(&self) -> chrono::DateTime<Utc>; }`, `SystemClock`, `FixedClock(DateTime<Utc>)` (settable via `set`), `fn studio_tz() -> chrono_tz::Tz` (= `Asia/Kolkata`), `fn end_of_day_ist(date: NaiveDate) -> DateTime<Utc>` (23:59:59.999999 IST).
- Produces: `enum Identifier { Email(String), Phone(String) }`, `fn normalise_identifier(raw: &str, default_region: &str) -> Result<Identifier, IdentifierError>` — email: trim, lowercase whole address; phone: E.164 via the `phonenumber` crate with default region `"IN"`.

- [ ] **Step 1: Write failing tests:** `end_of_day_ist_is_1829_utc` (`2026-12-15` → `2026-12-15T18:29:59.999999Z`); `email_trim_and_lowercase` (`"  Riya@Kestrel.COM "` → `Email("riya@kestrel.com")`); `indian_phone_formats_match` (`"98765 43210"`, `"+91-98765-43210"`, `"09876543210"` all → `Phone("+919876543210")`); `garbage_rejected` (`"hello"` → `Err`).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5: Commit** `feat(domain): studio clock and identifier normalisation`.

---

### Task 4: Foundation schema and forced row-level security

**Files:**
- Create: `crates/db/migrations/0001_foundation.sql`, `crates/db/migrations/0002_rls.sql`, `crates/db/src/{lib.rs, tx.rs}`
- Test: `crates/db/tests/rls.rs`

**Interfaces:**
- Produces tables in schema `app` (all with `studio_id`, `created_at timestamptz default now()`):
  - `studios(id, name, timezone default 'Asia/Kolkata')`
  - `users(id, studio_id, side text check in ('studio','client'), display_name, email citext null, phone text null, google_sub text null unique, status text check in ('invited','active','deactivated'), deactivated_at, unique(studio_id,email), unique(studio_id,phone))` with check: studio users have `google_sub` or are freelancers (enforced in app); clients have no `google_sub`.
  - `client_companies(id, studio_id, name)`; `client_users(user_id pk → users, client_company_id)`
  - `roles(id, studio_id, side, name, project_scope text check in ('all','assigned') null, is_builtin bool, builtin_key text null, unique(studio_id,side,name))` — `project_scope` required when side='studio', null when 'client'.
  - `role_capabilities(role_id, studio_id, cap_key text, primary key(role_id,cap_key))`
  - `studio_memberships(user_id pk, studio_id, role_id, is_freelancer bool, access_ends_on date null)`
  - `projects(id, studio_id, client_company_id, code text, name text, unique(studio_id,code))` — minimal; Plan 2 extends.
  - `project_members(project_id, user_id, studio_id, role_id null, status text check in ('invited','active','removed'), primary key(project_id,user_id))` — `role_id` set for client members; null for studio assignees.
  - `invitations(id, studio_id, side, identifier text, role_id, project_id null, invited_by, token_hash bytea unique, expires_at, accepted_at null, revoked_at null)`
  - `sessions(id, studio_id, user_id, token_hash bytea unique, created_at, expires_at, last_seen_at, user_agent text, preview_of uuid null)`
  - `otp_challenges(id, studio_id, identifier text, channel text check in ('email','whatsapp'), code_hash bytea, browser_binding bytea, expires_at, attempts int default 0, consumed_at null)`
  - `otp_send_log(identifier text, ip inet, sent_at)`
  - `audit_events(id bigserial, studio_id, actor_user_id null, preview_of null, action text, target_type, target_id, data jsonb, at timestamptz)` — app role has INSERT and SELECT only (no UPDATE/DELETE).
- Produces SQL function `app.current_user_id() returns uuid STABLE` reading `current_setting('app.user_id', true)` and `app.visible_project_ids() returns setof uuid STABLE SECURITY INVOKER` implementing: studio user with role scope `all` → all projects in their studio; otherwise projects where `project_members.status='active'` for the user.
- Produces RLS: every table `ENABLE` + `FORCE ROW LEVEL SECURITY`; `projects`/`project_members` filtered by `id in (select app.visible_project_ids())` (wrapped in subselect); identity tables filtered by `studio_id = (select studio_id from app.users where id = (select app.current_user_id()))` except auth-bootstrap access to `otp_challenges`, `sessions`, `invitations`, `users` lookup which go through `SECURITY DEFINER` functions owned by `xp_migrator` with `search_path` pinned: `app.auth_find_user_by_identifier(studio uuid, ident text)`, `app.auth_find_session(token_hash bytea)`, `app.auth_find_invitation(token_hash bytea)`.
- Produces Rust: `db::tx::with_user<T>(pool, user_id: UserId, f: impl AsyncFnOnce(&mut PgConnection) -> Result<T>) -> Result<T>` that begins a transaction and runs `SELECT set_config('app.user_id', $1, true)` (transaction-local) before `f`.

- [ ] **Step 1: Write failing tests** (`#[sqlx::test(migrations = "migrations")]`, then connect as `xp_app` via `SET ROLE xp_app` inside the test transaction):
  - `forced_rls_hides_projects_without_context`: with no `app.user_id` set, `select count(*) from app.projects` → 0 even though 2 rows exist.
  - `artist_sees_only_member_projects`: artist (scope assigned) member of P1 → selects return only P1.
  - `client_cannot_see_sibling_project_same_company`: client member of P1, P2 same company → only P1.
  - `admin_scope_all_sees_all`: admin → both.
  - `app_role_cannot_update_audit`: `update app.audit_events` as `xp_app` → permission error.
  - `app_role_is_not_owner`: `select relowner::regrole from pg_class where relname='projects'` ≠ `xp_app`.
- [ ] **Step 2:** `cargo test -p db --test rls` → FAIL.
- [ ] **Step 3:** Write the migrations and `with_user`.
- [ ] **Step 4:** `cargo test -p db --test rls` → PASS.
- [ ] **Step 5: Commit** `feat(db): foundation schema with forced RLS`.

---

### Task 5: Built-in roles seed, principal loader and one-time code sign-in

**Files:**
- Create: `crates/db/src/{roles.rs, users.rs, principal_loader.rs, otp.rs, sessions.rs}`, `crates/auth/src/{otp.rs, session.rs, rate_limit.rs}`, `crates/providers/src/{email.rs, whatsapp.rs}`, `crates/api/src/routes/auth.rs`, `crates/api/src/extract.rs`
- Test: `crates/api/tests/otp_sign_in.rs`

**Interfaces:**
- Consumes: `domain::{Cap, CapSet, Principal, can, normalise_identifier, Clock}`, `db::tx::with_user`.
- Produces:
  - `db::roles::seed_builtin_roles(conn, studio_id)` creating Admin (all StudioOnly+Both caps, scope all), Lead (all studio-offerable caps, i.e. StudioOnly + Both, except `users.manage`, `roles.manage`, `settings.manage`, `audit.view`, `preview_as.use`; scope all), Artist (`project.view`, `milestone.view_internal_work`, `version.view_internal`, `version.view_shared`, `version.upload`, `comment.create`, `comment.resolve_own`, `files.view_internal`, `brief.upload`, `final.download`, `people.view_artist_names`; scope assigned), Freelancer (same as Artist; scope assigned), Client lead (`project.view`, `version.view_shared`, `comment.create`, `feedback.send`, `version.approve`, `plan.confirm`, `date_change.decide`, `extra_round.request`, `client.invite`, `brief.upload`, `final.download`), Client reviewer (`project.view`, `version.view_shared`, `comment.create`, `brief.upload`, `final.download`). `builtin_key` values: `admin, lead, artist, freelancer, client_lead, client_reviewer`.
  - `db::principal_loader::load_principal(conn, user_id, clock) -> Result<Option<Principal>>` — returns `None` if user deactivated, or freelancer with `clock.now() > end_of_day_ist(access_ends_on)`. Loads capabilities fresh from `role_capabilities` on every call (no caching).
  - `providers::EmailSender` trait: `async fn send(&self, msg: EmailMessage) -> Result<ProviderMessageId>`; impls `CaptureEmail` (stores messages in an `Arc<Mutex<Vec<EmailMessage>>>` readable by tests) and `SesEmail`. `EmailMessage { to, subject, text, html, configuration_set: Option<String> }`.
  - `providers::WhatsAppSender` trait: `async fn send_template(&self, to_e164: &str, template: &str, params: Vec<String>) -> Result<ProviderMessageId>`; impls `FakeWhatsApp` (recording) and `MetaCloudWhatsApp` (POST `https://graph.facebook.com/v{N}/{phone_number_id}/messages`, authentication template with copy-code button).
  - Routes:
    - `POST /api/auth/code/request {identifier, channel: "email"|"whatsapp"}` → always `202 {"challenge_id": uuid}` and sets cookie `xp_otp_bind` (random 32 bytes, HttpOnly, Secure, SameSite=Lax, 15 min). A code is created and sent **only** if the identifier belongs to an active client or freelancer, or has a pending invitation. For anyone else (unknown, staff, deactivated) the response is identical and nothing is sent.
    - `POST /api/auth/code/verify {challenge_id, code}` → on success `204`, sets session cookie `xp_session` (32 random bytes base64url; DB stores SHA-256; HttpOnly, Secure, SameSite=Lax, Max-Age 30 days, Path=/). On failure `400 {"error":"invalid_code"}` (same body for expired, wrong, consumed, unbound browser).
    - `POST /api/auth/sign-out` → deletes session row, clears cookie, `204`.
  - `api::extract::Authed(Principal)` extractor reading `xp_session`, looking up via `app.auth_find_session`, then `load_principal`; missing/invalid → `401 {"error":"signed_out"}`; also bumps `last_seen_at` at most once per 5 minutes.
- Decided values: code = 6 digits from a CSPRNG; expiry 10 minutes; max 5 verify attempts per challenge (then the challenge is consumed); send limits 3 per identifier per 15 minutes and 10 per IP per hour (exceeding still returns 202 and sends nothing); code stored as HMAC-SHA256 with a server secret; codes never logged; email codes use `SES_OTP_CONFIGURATION_SET`.

- [ ] **Step 1: Write failing tests** in `otp_sign_in.rs` (fake providers, `FixedClock`):
  - `client_signs_in_with_email_code`: request → capture holds one email with a 6-digit code → verify with that code and the bind cookie → 204 + `xp_session` cookie with `Max-Age=2592000`; `GET /api/me` then returns 200.
  - `wrong_code_five_times_burns_challenge`: 5 wrong verifies → each 400; 6th with the right code → 400.
  - `expired_code_rejected`: advance clock 10 min + 1 s → 400.
  - `code_bound_to_requesting_browser`: verify without the `xp_otp_bind` cookie → 400.
  - `otp_request_for_staff_email_sends_nothing_same_response`: staff email → 202 with the same JSON shape; capture empty. *(Review Focus 5)*
  - `unknown_identifier_same_response`: same as above for an unknown email.
  - `send_rate_limit_per_identifier`: 4th request within 15 min → 202, only 3 emails captured.
  - `whatsapp_channel_uses_auth_template`: phone identifier, channel whatsapp → `FakeWhatsApp` recorded `WHATSAPP_OTP_TEMPLATE` with the code as param.
  - `identifier_normalisation_variants_match`: client stored as `+919876543210`; request with `"98765 43210"` → WhatsApp code sent to `+919876543210`; email `"  Riya@Kestrel.COM "` matches `riya@kestrel.com`. *(Review Focus 4)*
  - `sign_out_revokes_session`: after sign-out the old cookie → `/api/me` 401.
- [ ] **Step 2:** `cargo test -p api --test otp_sign_in` → FAIL.
- [ ] **Step 3:** Implement roles seed, principal loader, providers, OTP flow, session extractor, routes.
- [ ] **Step 4:** `cargo test -p api --test otp_sign_in` → PASS.
- [ ] **Step 5: Commit** `feat(auth): one-time code sign-in with sessions`.

---

### Task 6: `/api/me`, minimal project reads and the 404 rule

**Files:**
- Create: `crates/api/src/routes/{me.rs, projects.rs}`, `crates/db/src/projects.rs`, `crates/api/src/error.rs`
- Test: `crates/api/tests/isolation.rs`

**Interfaces:**
- Consumes: `Authed(Principal)`, `can`, `with_user`.
- Produces:
  - `GET /api/me` → `MeResponse { user_id, display_name, side, studio_caps: Vec<String>, project_caps: BTreeMap<ProjectId, Vec<String>>, preview_of: Option<PreviewInfo> }` (capability keys only; no role names needed by the UI).
  - `GET /api/projects` → `Vec<ProjectSummaryStudio>` or `Vec<ProjectSummaryClient>` depending on `side`; Plan 1 fields: studio `{id, code, name, client_company_name}`, client `{id, name}` (client payload has no `code`, company or member names).
  - `GET /api/projects/{id}` → same per-audience shape; `404 {"error":"not_found"}` when `!can(p, Cap::ProjectView, Some(id))` **or** the RLS query returns no row.
  - `ApiError::NotFound` is the only error for inaccessible resources; there is no `Forbidden` variant in the public error enum.

- [ ] **Step 1: Write failing tests:**
  - `client_cannot_see_uninvited_project_same_company`: client member of P1; `GET /api/projects/{P2}` (same company) → 404 with body byte-identical to `GET /api/projects/{random uuid}`. *(Review Focus 1)*
  - `client_list_only_member_projects`: list returns only P1 and items have exactly the keys `id`, `name`.
  - `artist_list_only_assigned`: artist member of P1 only.
  - `invited_but_not_accepted_client_sees_nothing`: membership status `invited` → list empty, P1 → 404.
  - `removed_member_loses_access_immediately`: set status `removed` → next `GET` 404.
  - `signed_out_gets_401_not_404`: no cookie → 401.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5: Commit** `feat(api): me endpoint and scoped project reads`.

---

### Task 7: Google Workspace sign-in for staff and access lifecycle

**Files:**
- Create: `crates/auth/src/google.rs`, extend `crates/api/src/routes/auth.rs`
- Test: `crates/api/tests/google_sign_in.rs`, `crates/api/tests/access_lifecycle.rs`

**Interfaces:**
- Produces:
  - `GET /api/auth/google/start?return_to=/path` → 302 to Google with PKCE, `state`, `nonce`, `hd=<GOOGLE_WORKSPACE_DOMAIN>`; `return_to` must be a same-origin relative path starting with `/` and not `//`, else replaced with `/`.
  - `GET /api/auth/google/callback` → verifies ID token (issuer, audience, nonce, expiry) and **requires `hd` claim == `GOOGLE_WORKSPACE_DOMAIN`**; finds the studio user by `google_sub`; if none, finds a pending studio invitation whose identifier equals the token's verified email, binds `google_sub`, activates the user and consumes the invitation; otherwise redirects to `/sign-in?error=not_invited`. Success sets `xp_session` (same properties as Task 5) and 302 to `return_to`.
  - `auth::google::IdTokenVerifier` trait so tests inject a fake issuer/JWKS.
- Freelancers (studio side, `is_freelancer = true`) sign in with codes (Task 5), never Google.

- [ ] **Step 1: Write failing tests** with a fake verifier:
  - `staff_signs_in_with_matching_hd`: valid token `hd=xperie.nz` for an invited staff email → session created, user `active`, `google_sub` stored.
  - `wrong_hd_rejected`: `hd=gmail.com` or missing → redirect to `/sign-in?error=not_invited`, no session.
  - `email_change_keeps_identity_by_sub`: second sign-in with same `sub`, different email → same user id.
  - `open_redirect_blocked`: `return_to=//evil.example` → final redirect `/`.
  - `freelancer_access_ends_at_ist_midnight` (in `access_lifecycle.rs`): freelancer with `access_ends_on=2026-12-15`; clock `2026-12-15T18:29:59Z` → `/api/me` 200; clock `2026-12-15T18:30:00Z` → 401. *(Review Focus 3)*
  - `deactivated_user_signed_out_everywhere`: deactivate → all their sessions deleted; old cookie → 401.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5: Commit** `feat(auth): Google Workspace sign-in and access lifecycle`.

---

### Task 8: Invitations (studio users and client project members)

**Files:**
- Create: `crates/db/src/invitations.rs`, `crates/api/src/routes/invitations.rs`, `crates/db/src/audit.rs`
- Test: `crates/api/tests/invitations.rs`

**Interfaces:**
- Produces:
  - `db::audit::record(conn, AuditEntry { actor, preview_of, action: &'static str, target_type, target_id, data: serde_json::Value })`.
  - `POST /api/admin/invitations/studio {display_name, email|phone, role_id, is_freelancer, access_ends_on?}` — requires `users.manage`; staff (non-freelancer) must use an email in `GOOGLE_WORKSPACE_DOMAIN`; freelancers need `access_ends_on`.
  - `POST /api/projects/{id}/invitations {display_name, email|phone, role_id}` — requires `client.invite` on that project; `role_id` must be a client-side role; target company is the project's company. A client lead inviting needs the same cap via their membership.
  - Invitation delivery: studio staff get an email "sign in with Google"; clients/freelancers get email or WhatsApp **with a link to `/sign-in` only — the link carries no token that authenticates**. Acceptance happens when the invitee completes sign-in (code or Google) and the pending invitation for that normalised identifier is consumed, creating/activating the `users` row and the `project_members` row with `status='active'`.
  - Expiry 7 days; expired or revoked invitations are ignored at sign-in.
  - `DELETE /api/admin/invitations/{id}` (revoke).
  - Audit actions: `invitation.created`, `invitation.accepted`, `invitation.revoked`.

- [ ] **Step 1: Write failing tests:**
  - `client_invite_then_code_sign_in_activates_membership`: Lead invites `riya@kestrel.com` as Client lead to P1 → Riya requests code, verifies → `/api/projects` lists P1.
  - `invitation_link_never_authenticates`: the delivered message's link → `GET` that URL with no cookie → sign-in page / 401 on `/api/me`.
  - `invite_expires_after_7_days`: advance 7 days + 1 s → code request sends nothing.
  - `client_lead_can_invite_colleague_to_own_project_only`: Riya invites Dev to P1 → 201; to P2 → 404.
  - `cannot_invite_client_with_studio_role`: `role_id` = Lead → 422 `{"error":"role_side_mismatch"}`.
  - `staff_invite_requires_workspace_domain`: `x@gmail.com` non-freelancer → 422.
  - `audit_records_invite_and_accept`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5: Commit** `feat: invitations for staff and client members`.

---

### Task 9: Custom roles administration with guardrails

**Files:**
- Create: `crates/db/src/roles.rs` (extend), `crates/api/src/routes/admin_roles.rs`, `crates/api/src/routes/admin_users.rs`
- Test: `crates/api/tests/roles_admin.rs`

**Interfaces:**
- Produces:
  - `GET /api/admin/capabilities` → `{ studio: [CapGroup], client: [CapGroup] }` where `CapGroup { group, caps: [{key, label}] }`; the client list is `client_offerable_caps()` only.
  - `GET /api/admin/roles`, `POST /api/admin/roles {side, name, project_scope?, caps[], copy_from?}`, `PATCH /api/admin/roles/{id} {name?, project_scope?, caps?}`, `DELETE /api/admin/roles/{id}` — all require `roles.manage`.
  - `PATCH /api/admin/users/{id} {role_id?, status?, access_ends_on?}` — requires `users.manage`.
  - Guardrails (each a distinct 422 error code): `locked_cap_for_client_role` (any StudioOnly cap on a client role), `builtin_role_not_deletable`, `role_in_use` (delete while assigned), `last_admin` (any change leaving zero active users whose role holds both `users.manage` and `roles.manage`, including editing the Admin role's caps, changing the last Admin's role, deactivating them), `side_mismatch` (assigning a client role to a studio user or vice versa).
  - Built-in roles: name and caps editable except Admin, whose caps are fixed to all studio-offerable caps; built-ins copyable via `copy_from`.
  - Every change writes audit `role.created|role.updated|role.deleted|user.role_changed|user.deactivated` with before/after cap lists.

- [ ] **Step 1: Write failing tests:**
  - `client_role_rejects_locked_caps`: POST client role with `version.view_internal` → 422 `locked_cap_for_client_role`.
  - `client_capabilities_list_hides_locked`: response `client` groups contain none of the locked keys.
  - `cannot_delete_builtin`, `cannot_delete_role_in_use`.
  - `last_admin_cannot_be_downgraded_or_deactivated`.
  - `copy_builtin_then_edit`: copy `client_reviewer` → "Client viewer" without `comment.create` → a member with it gets 404-free reads but `comment.create` false in `/api/me`.
  - `capability_removal_applies_on_next_request`: remove `project.view` from Artist role while artist session open → next `GET /api/projects/{P1}` → 404. *(Review Focus 2)*
  - `role_changes_audited_with_before_after`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5: Commit** `feat(admin): custom roles with guardrails`.

---

### Task 10: Preview as (read-only, audited)

**Files:**
- Create: `crates/api/src/routes/preview.rs`
- Test: `crates/api/tests/preview_as.rs`

**Interfaces:**
- Produces: `POST /api/admin/preview/{user_id}` (requires `preview_as.use`) creates a new session row with `preview_of = target` owned by the Admin and returns it as cookie `xp_session` (original Admin session kept in cookie `xp_session_admin`, restored by `POST /api/admin/preview/exit`). The extractor builds the **target's** principal with `preview_of = Some(admin_id)`, so `can()` denies all mutating caps; additionally a tower middleware rejects every non-GET request in a preview session with 403 `{"error":"preview_read_only"}` (the only 403 in the API; it reveals nothing about resources). Preview sessions expire after 1 hour. Audit: `preview.started`, `preview.ended`, and every GET path visited (`preview.viewed`).
- Previewing is allowed for any user in the studio including clients; previewing another Admin is allowed.

- [ ] **Step 1: Write failing tests:** `preview_sees_exactly_target_projects` (preview a client → list equals the client's list); `preview_blocks_writes` (POST invitation in preview → 403 `preview_read_only`, nothing created); `preview_is_audited`; `exit_restores_admin_session`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5: Commit** `feat(admin): audited read-only preview-as`.

---

### Task 11: OpenAPI contract and SvelteKit shell with sign-in

**Files:**
- Create: `crates/api/src/openapi.rs`, `web/` (SvelteKit project), `web/src/lib/theme/tokens.css`, `web/src/lib/api/client.ts`, `web/src/hooks.server.ts`, `web/src/routes/(auth)/sign-in/+page.svelte`, `web/src/routes/(auth)/sign-in/code/+page.svelte`, `web/src/routes/(app)/+layout.server.ts`, `web/src/routes/(app)/+layout.svelte`, `web/src/routes/(app)/+page.svelte`, `web/src/routes/+error.svelte`
- Test: `web/tests/e2e/sign-in.spec.ts`, `crates/api/tests/openapi.rs`

**Interfaces:**
- Produces: `GET /api/openapi.json` (utoipa, every route from Tasks 1–10 documented with per-audience schemas); `npm run gen:api` runs `openapi-typescript` → `web/src/lib/api/schema.d.ts`; CI fails if regenerating changes the file.
- Produces: `client.ts` exports `api(fetch, path, init)` that forwards the incoming `cookie` header during SSR and sends `credentials: 'include'` in the browser; `hooks.server.ts` loads `/api/me` into `event.locals.me` (null when 401).
- Theme tokens (exact values): `--bg #1A1A1A`, `--surface-1 #1E1E1E`, `--surface-2 #262626`, `--surface-3 #2E2E2E`, `--border #333333`, `--text-strong #F2F2F2`, `--text #D6D6D6`, `--text-2 #A3A3A3`, `--accent #E26F26`, `--accent-hover #F08A4B`, `--on-accent #111111`, `--success #5FD39A`, `--warning #F2B84B`, `--danger #F2555A`, `--client #8FA8FF`; focus ring `2px solid var(--accent)` with 2px offset; `prefers-reduced-motion` disables transitions.
- Pages:
  - `/sign-in`: two paths — "Studio team: Continue with Google" (→ `/api/auth/google/start?return_to=`), and "Clients and freelancers: email or WhatsApp number" → choose channel → `/sign-in/code` with a 6-digit input (`inputmode="numeric"`, `autocomplete="one-time-code"`, paste-friendly) and "Resend code" disabled for 30 s. When the user agent contains `WhatsApp` or `FBAN|FBAV|Instagram`, show a dismissible hint "For the best experience, open in Chrome/Safari".
  - Any `(app)` route without `locals.me` → redirect to `/sign-in?return_to=<path>`; after sign-in return there (same validation as Task 7).
  - `(app)` home lists `/api/projects` (placeholder list; real homes come in Plans 2 and 6).
  - Not-found page used for every API 404.
- Server-side rendering for all pages in this task.

- [ ] **Step 1: Write failing tests:**
  - `openapi.rs::openapi_lists_all_routes`: JSON contains paths `/api/auth/code/request`, `/api/auth/code/verify`, `/api/me`, `/api/projects/{id}`, `/api/admin/roles`, `/api/admin/preview/{user_id}`.
  - `sign-in.spec.ts` (Playwright against API with `EMAIL_PROVIDER=capture` and a test-only endpoint `GET /api/test/last-email?to=` compiled only with feature `test-endpoints`):
    - `client signs in on a 375px phone and lands on return_to`: viewport 375×812, visit `/projects/<P1>` → redirected to sign-in → enter email → read code from test endpoint → type code → lands on `/projects/<P1>`.
    - `studio button starts Google flow`: clicking goes to `/api/auth/google/start`.
    - `keyboard only sign-in`: complete code sign-in with Tab/Enter only; focus ring visible on each control (assert computed `outline-color` equals accent).
    - `whatsapp in-app hint shows for WhatsApp UA`.
- [ ] **Step 2:** Run `cargo test -p api --test openapi` and `npx playwright test sign-in` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run both → PASS.
- [ ] **Step 5: Commit** `feat(web): app shell, theme and sign-in flows`.

---

### Task 12: Admin screens — people, invitations, roles editor, preview banner

**Files:**
- Create: `web/src/routes/(app)/admin/+layout.server.ts`, `admin/people/+page.svelte`, `admin/people/invite/+page.svelte`, `admin/roles/+page.svelte`, `admin/roles/[id]/+page.svelte`, `web/src/lib/components/{PreviewBanner.svelte, CapabilityGroups.svelte}`
- Test: `web/tests/e2e/admin.spec.ts`

**Interfaces:**
- Consumes: Task 8–10 endpoints via generated types.
- Produces:
  - Admin area visible only when `/api/me.studio_caps` contains `users.manage` or `roles.manage`; otherwise the routes render the not-found page.
  - People: table of users (name, side, role, status, last active, freelancer end date) with invite, change role, deactivate (confirm dialog naming the person), and resend/revoke invitation.
  - Roles: list with Studio / Client tabs; editor shows `CapabilityGroups` — groups as fieldsets with plain-language labels and checkboxes, driven by `/api/admin/capabilities` so client roles never render locked caps; "Copy" on built-ins; "Delete" hidden on built-ins; server guardrail errors shown inline in plain language (map each error code to a sentence, e.g. `last_admin` → "At least one Admin must remain.").
  - "Preview as" button on each person; while previewing, a fixed `PreviewBanner` reads "Viewing as {name} — read-only" with "Exit preview".
- Desktop layout ≥1280 px; usable at 768 px.

- [ ] **Step 1: Write failing Playwright tests:** `admin invites a freelancer with end date`; `client role editor never shows locked capabilities` (assert no checkbox with value `version.view_internal`, `files.view_internal`, `people.view_artist_names`, `schedule.view_all`); `last admin error shown in plain language`; `preview banner shows and exit restores`; `non-admin sees not-found at /admin/roles`.
- [ ] **Step 2:** `npx playwright test admin` → FAIL. **Step 3:** Implement. **Step 4:** → PASS.
- [ ] **Step 5: Commit** `feat(web): admin people, roles and preview`.

---

### Task 13: Bootstrap and containers

**Files:**
- Create: `crates/api/src/bin/bootstrap.rs`, `deploy/{api.Dockerfile, web.Dockerfile, docker-compose.yml, Caddyfile}`, `README.md`
- Test: `crates/api/tests/bootstrap.rs`

**Interfaces:**
- Produces: `bootstrap --studio-name Xperienz --admin-email <email>` (run as `xp_migrator`): applies migrations, creates the studio, seeds built-in roles, creates the first Admin as an invited studio user (Google sign-in binds them). Idempotent: running twice changes nothing and exits 0.
- Produces: `docker-compose.yml` with services `caddy`, `web`, `api`, `postgres` (volume), `migrate` (one-shot); Caddy routes `/api/*` → `api:8080`, everything else → `web:3000`, automatic TLS for `APP_ORIGIN` host; security headers: `Strict-Transport-Security`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, CSP `default-src 'self'` plus `connect-src 'self'`.
- README: local dev (`docker compose -f deploy/docker-compose.dev.yml up`, `cargo run -p api`, `npm run dev`), env vars, bootstrap, test commands.

- [ ] **Step 1: Write failing test:** `bootstrap_is_idempotent` — run bootstrap logic twice against a test DB → one studio, six built-in roles, one admin user.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement bootstrap, Dockerfiles (multi-stage; API image runs as non-root), compose, Caddyfile, README. **Step 4:** Run → PASS; `docker compose -f deploy/docker-compose.yml build` succeeds.
- [ ] **Step 5: Commit** `chore(deploy): bootstrap, containers and Caddy`.

---

## Self-review notes

- Spec coverage for Plan 1 scope: §3 roles, capabilities, guardrails, preview, 404 rule, data removal → Tasks 2, 4, 6, 9, 10, 12. §9 sign-in, links never authenticate, access lifecycle → Tasks 5, 7, 8, 11. §10 stack for API/DB/RLS/OpenAPI/web shell → Tasks 1, 4, 11, 13. §15 single studio with `studio_id`, IST, no import → Tasks 3, 4, 13. §8 theme/a11y baseline → Task 11. Everything else in the spec is assigned to Plans 2–8.
- Deliberately deferred: notification preferences and WhatsApp consent history (Plan 7), live-channel re-authorisation on role change (Plan 7 — Plan 1 guarantees per-request rechecks), deployment monitoring/backups (Plan 8).
