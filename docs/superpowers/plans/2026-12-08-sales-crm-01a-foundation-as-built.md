# Sales CRM — Wave 0 as built (read with the foundation plan's Contracts)

What the foundation actually laid down, where it adds to or settles something in the Contracts. Lanes treat this as part of the frozen contract.

## Access and contexts

- `app.sales_has_cap(text)`: the context user holds the cap through the studio role **or** the sales grant. `app.sales_sees_all()`, `app.sales_visible_owner_ids()` as C1.
- **System context** (new): background jobs and provider callbacks have no user. Run them in `db::sales::with_system(&pool, studio, async |c| …)`. It sets `app.sales_system` (transaction-local) and the sales policies then show the whole studio, like the sales lead. Never use it for a request made by a person.
- `app.sales_studio_id()`: the studio of the context (user or system). Use it in lane policies: `studio_id = (select app.sales_studio_id())`. Wrap every function call in a policy in `(select …)` (a db test checks this).
- `db::sales::access::sales_reps(conn, studio)`: users whose **sales grant** holds `sales.use` (Admin is not a rep). Works in a user or the system context.
- `app.sales_extra_person_ids()` (lane B replaces the body in 0057, `create or replace`, keep it `security definer`, `set search_path = app, pg_temp`).
- Built-in roles: `BuiltinRoles` has `sales_rep`, `sales_lead`. Test helpers: `StudioFixture::sales_grant(user, role)`, `StudioFixture::sales_staff(name, email, role)`.
- The studio Lead role never holds sales caps. Admin holds all eight.

## Statuses

The 21 codes are the old CRM's exact values: `UNKNOWN NC CB FU FP FOK MB DC NR` (working), `MS` (meeting), `CO NI NNF NS IN IRRELEVANT LO UNFIT RE DC_IRRELEVANT COLD` (closed). `app.sales_statuses.builtin` marks these (lane A: never delete, only hide). `sales_people.status` has a foreign key to the studio's status codes.

`domain::sales::status::apply_status` returns `StatusWrite.reset_retry`: true for every status but `NR` (a rep's status change resets tries; the unanswered-call NR keeps counting).

## Shared functions (beyond C4)

- `db::sales::people`: `company`, `phones`, `statuses`, `status_def`, `set_status_by(conn, Option<UserId>, …)` (the tool's own statuses), `hint_person`, column lists `PERSON_COLS`, `COMPANY_COLS`, `PHONE_COLS`, `LIST_COLS` (email and country are cast to text: select through these).
- `db::sales::calls::get`, `Direction`, `RESULTS`; `finish` returns `RowNotFound` when the call is not visible; an `answered` call stays answered.
- `db::sales::settings::put_system` (system context, not audited).
- `db::sales::attachments::{AttachmentKind, object_key, get}`.
- `db::sales::jobs::{claim, finish, ClaimedJob, Outcome, JobCtx}`; `enqueue` works in a user or the system context.
- Live: `hint_user`/`hint_all` write through `app.sales_live_hint`; the web maps topic `sales_x` to the `depends()` key `app:sales_x` (and `app:sales_person:<id>` for a person). Use `depends('app:sales_today')` etc. in loads, or `onLive(['sales_today'], …)`.
- `db::sales::testing`: `world(&TestDb)`, `world_in(&StudioFixture, conn, roles)` (an Admin "asha@xperie.nz", lead, two reps, an artist, two lists), `list`, `company`, `person`, `person_alone`, `phone_for`, `call`, `populate_all`.

## Jobs

`api::sales_jobs::Handler = fn(AppState, JobCtx) -> BoxFuture<Result<(), JobError>>` where `BoxFuture<T>` is defined there (no `futures` crate). Return `JobError::Retry(text)` or `JobError::Dead(text)`. Back-off 30 s, 2 min, 8 min, dead at the fourth failure; 5-minute timeout; panics count as retries. Tests call `api::sales_jobs::run_once(&state, &handlers, n)`.

## API

- `crate::routes::sales::SalesUser(p)`: `404` without `sales.use`; `user.require(Cap::…)` → `404`.
- The wrap-up stub answers `404` for a person the caller cannot see, else `501 {"error":"not_implemented"}`.
- Every lane's API test module file already exists and is declared in `crates/api/tests/it/sales/mod.rs` (frozen). Fill your own files only.
- Route lists: `tests/it/sales/routes_<lane>.rs` (`ROUTES`, `OPEN`). `openapi_lists_all_routes` and the permission matrix read them. The matrix checks: anonymous `401` (unless in `OPEN`), a studio artist and a client `404` on every `/api/sales/*` operation whatever the body, a rep `404` on another rep's person for every `/api/sales/people/{id}*` operation, and never a `5xx` for an Admin with unknown ids.
- Fixture: `POST /api/dev/sales/fixture` (feature `test-endpoints`); tests with it are `#[cfg(feature = "test-endpoints")]` and run with `cargo test -p api --features test-endpoints --test it sales::<module>`.
- `AppState.sales: Arc<SalesDeps>`; each lane's struct needs only `Clone`.

## Crates and modules already declared

- `providers`: `apollo`, `calls`, `gcal`, `gmail`, `google_oauth` (empty files; the owning lane fills them).
- Dependencies present: `aes-gcm`, `base64`, `calamine` 0.30, `csv`, `hmac`, `sha2`, `subtle`, `url`, `reqwest` (json, multipart) in `api`; `base64`, `chrono`, `hmac`, `sha2`, `subtle`, `tracing`, `url` in `providers`; `crates/twenty-copy` (binary, deps for lane G).

## Shared tests that know about sales

The db tests that list every table, every definer function, every audit target type and the Lead role's caps treat `sales_*` names as owned by the sales plans (still held to RLS, pinned search paths and grants). Lane tables are not seeded by `populate_all`; test your own table's RLS in your own module.

## Things a lane cannot finish alone (report them; the coordinator does them in Wave 2)

- **Audit sentences:** a new audit action needs a sentence in `web/src/lib/audit/labels.ts` (shared). `labels.test.ts` fails on a lane branch until Wave 2; list your actions in your report.
- **Contract:** `committed_contract_matches_the_server` fails on a lane branch until the coordinator regenerates.
- **Environment variables:** list them in your report.

## Test databases

Docker is the test database (`powershell -File scripts/test-db.ps1 -Port <your port>`, then export the three URLs it prints). If Docker Desktop is not running, start it (`Start-Process 'C:\Program Files\Docker\Docker\Docker Desktop.exe'`, then wait for `docker ps`); never restart or prune it, never touch other containers. Re-run the script after changing your migration (it rebuilds its own container when the template is stale).
