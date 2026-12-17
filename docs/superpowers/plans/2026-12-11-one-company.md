# One Company Record, and Freelancer to Staff: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A company is one record from prospect to client, with its sales facts readable by Admins and sales only; and an Admin can turn a freelancer into a staff member who can then sign in.

**Architecture:** A new table `app.companies` takes the ids of today's `app.client_companies` and `app.sales_companies`; the sales-only facts move to `app.company_sales`, keyed by the same id, under the sales row rules. Writes go through SECURITY DEFINER functions that hold the rule. The old tables stay for one release (one mirrored, one refusing writes) and are dropped in the next. Freelancer to staff is one transaction: clear the freelancer flags, give the role, and issue a pending studio invitation so Google can be linked at the first staff sign-in.

**Tech Stack:** Rust (Axum, sqlx), Postgres 18 with forced row-level security, SvelteKit / Svelte 5, Playwright, vitest.

**Spec:** `docs/superpowers/specs/2026-12-11-one-company-design.md` (approved by the owner, 11 Dec 2026). Part A below has no spec; its rules are in this plan.

**When:** after the sidebar work (navigation redesign of 11 Dec 2026). Part A does not depend on it and may go first. Part B's screens are placed by it: Companies in the sales group of the sidebar, Clients under Settings > Studio.

## Refresh, 15 Dec 2026 (read first; it overrides the tasks below where they disagree)

The owner asked to "refresh, then build" on 15 Dec. Since 11 Dec, main gained the UI redesign
(sidebar, Settings at `/settings/...`), the sales tables (People, Companies and Today as tables)
and the CRM feedback release (next action, edit your own entries). Live runs `afefe3a`. Branch
`claude/one-company`, worktree `.claude/worktrees/one-company`, cut from `afefe3a`.

1. **Migration numbers:** take `0097_one_company.sql` (Part B) and, for the later clean-up,
   `0098`. Record each in `crates/db/tests/it/upgrade_order.rs` `MAIN_RELEASES`.
2. **Leads spread across reps** (spec section "15 Dec"): `app.company_sales` has no `owner_id`;
   every "sales owner" rule becomes "a rep with a person at the company, or `sales.see_all`".
   - The trigger `app.sales_people_company_owner` is dropped.
   - `app.company_sales_set` loses `p_owner`.
   - `app.company_merge` loses `p_keep_sales_of` and `both_owned`.
   - The privacy test's rows change: rep B with no person at P reads nothing of P; rep B with one
     person at client C reads C's sales part.
   - The "who owns it" columns of `CompanyItem` become `rep_count` (how many reps have people
     there, sales readers only).
3. **New Task C (after B3, before B5): people, not companies, are handed out.**
   - Files: `crates/db/src/sales/people.rs` (`assign_person` stops calling `assign_company`;
     `assign_company` is removed or kept only for the sales lead's "Move everyone at this company"),
     `crates/domain/src/sales/day/topup.rs` and `crates/db/src/sales/day/topup.rs` (the pool gives
     people; among reps who may take a lead, fewest people at that company first),
     `crates/db/src/sales/followups.rs` (the reshuffle moves the one person, preferring a rep with
     no one at that company), `crates/db/src/sales/table/bulk.rs` and the Owner cell (move only
     the chosen people; the "moves the whole company" confirm text goes), imports' assignment,
     `crates/db/src/sales/crm/write.rs` (create a person at an existing company by name).
   - Tests: `topup_spreads_one_companys_people_over_reps` (pool of 4 people at one company, 2
     reps with equal need: each gets 2); `reshuffle_prefers_a_rep_with_nobody_at_that_company`;
     `owner_in_a_cell_moves_only_that_person`; `a_rep_adds_a_person_at_a_company_another_rep_works`
     (allowed; the company and its shared facts become visible to them; the other rep's person
     stays hidden).
   - `app.sales_company_colleagues(company uuid) returns table (name text, job_title text, rep_name
     text)`: for a caller who has a person at that company, the other people there (no ids,
     numbers or emails). Test: `colleagues_of_other_reps_show_as_names_only`.
   - Web: `CompanyPeople.svelte` lists the caller's own people as today, then "Also at this company"
     with name, job title and "with {rep}".
4. **Screens after the redesign (Task B5):** keep the Companies table at `/sales/companies` (the
   sales tables' TanStack table) as the Companies list, adding a Prospect / Client filter. The
   company page becomes `/companies/[id]` with the sections of the spec, and
   `/sales/companies/[id]` redirects there. Clients stay at `/settings/clients` (today's
   `(admin)/clients`), reading `app.companies` with `stage=client`. Sidebar items do not move.
5. **Part A** is unchanged in substance; the Admin > People screen is now at
   `/settings/people`.
6. **Live counts change** after the 14 Dec clean-up: read them on the server before the release
   (read-only), not from this plan.
7. **Tests run at the end** (the owner's rule for speed): write each test with its code; run the
   targeted lists of B7 and Part A once at the end, then one fresh whole-branch review.

## Global Constraints

- Owner's decisions: one record, not two linked ones; sales notes and call history are for Admins and sales only.
- Never read or print `deploy/.env`. Never commit a secret; run `scripts/ci-secret-scan.ps1` before any push. No push, merge or deploy without the owner's word.
- Never start, restart or quit Docker Desktop; never start, stop or remove a container. Never use `git stash`.
- Tests never reach Google, Exotel, Meta or Apollo.
- One cargo run at a time per target directory; never edit Rust files while cargo runs. Targeted test runs only, unless the owner asks for the full suites.
- Migrations are expand-only within a release: code from the release before must keep working for the minutes of a deploy. Numbers below (0091 to 0093) are the next free ones on 11 Dec 2026; take the next free ones at build time and record each release in `crates/db/tests/it/upgrade_order.rs` (`MAIN_RELEASES`).
- Every new table: RLS enabled and forced, an `owner_all` policy for `xp_migrator`, listed in `ALL_TABLES` in `crates/db/tests/it/rls.rs`. Every new SECURITY DEFINER function: `set search_path = app, pg_temp`, `revoke all … from public`, `grant execute … to xp_app`.
- After any API change: `npm run gen:api` in `web/`, with `openapi.json` and `schema.d.ts` committed.
- Test snippets below name helpers in the style of the neighbouring tests (`t.call(Method::GET, path, &t.rep_a, None)`, the fixtures of `crates/api/tests/it/sales/one_role.rs` and `crates/db/tests/it/one_role.rs`). Where a helper does not exist yet, add it to the test support, never to production code. The assertions and their values are the requirement.
- Words on screen: "company" everywhere; "client" means a company with at least one project; a status is shown by name, never by code.
- Live data on 11 Dec 2026 (read-only counts): 4 clients, 11 sales companies, 0 linked, no shared names, 19 sales people, 5 client sign-in people, 6 projects, 1 sales company with no owner.

## Review Focus

1. **A side door to the sales part.** A Lead Artist or Artist reads a prospect, or a client's notes, owner or segment, through search, an export, the AI helper's lookup or a notification's facts. Expected: nothing comes back. Pinned in Task B1 (database) and Task B6 (each reader).
2. **Access through cover for leave.** A rep sees a prospect only because they cover a colleague's person there; when the cover ends, the company and its sales part are gone for them again. Pinned in Task B1.
3. **Two presses at once.** Onboarding a prospect while someone merges that same company, or pressed twice: one client, one project, no orphaned people. Pinned in Task B3.
4. **A prospect named like a client.** An import or the Twenty copy brings "Kestrel Films" when a client of that name exists: a prospect is created and shows under Possible duplicates; nothing fails on the unique name. Pinned in Tasks B1 and B4.
5. **Freelancer with no email, or the wrong Google account.** Making a WhatsApp-only freelancer staff is refused with a plain sentence; a made-staff person signing in with a Google account of another email is refused and the invitation stays pending. Pinned in Task A1.

---

# Part A: a freelancer becomes a staff member (and back)

**Finding (11 Dec 2026):** the app has no way to do this. `PATCH /api/admin/users/{id}` refuses any role that does not fit a freelancer (`role_not_allowed_for_freelancer`, `freelancer_requires_assigned_scope`) and never clears `is_freelancer`. Staff sign in with Google only (`crates/api/src/routes/google.rs`: `may_use_google` needs `!is_freelancer`, and a first sign-in needs a pending studio invitation for that email). On live the role was changed in the database by hand and the person was locked out until an invitation was added by hand.

### Task A1: server

**Files:**
- Modify: `crates/db/src/users.rs` (new functions beside `set_role`)
- Modify: `crates/api/src/routes/admin_users.rs` (two routes)
- Test: `crates/api/tests/it/admin_staff_change.rs` (new; add to `crates/api/tests/it/main.rs`)

**Interfaces:**
- Consumes: `db::users::set_role`, `db::invitations` (the studio-invitation function the Invite dialog's route calls, re-inviting on the same `users` row), `db::users::forget_google`.
- Produces:
  - `db::users::make_staff(conn, actor: UserId, user: UserId, role: RoleId, area: RoleArea, now) -> Result<StaffChange, sqlx::Error>`
  - `db::users::make_freelancer(conn, actor: UserId, user: UserId, role: RoleId, access_ends_on: NaiveDate, now) -> Result<StaffChange, sqlx::Error>`
  - `enum StaffChange { Done, NotFound, NotAFreelancer, AlreadyAFreelancer, EmailRequired, MoveLeadsFirst }`
  - `POST /api/admin/users/{id}/make-staff {role_id}` → 200 `AdminUserView`; 422 `not_a_freelancer`, `email_required`, `unknown_role`, `role_exceeds_actor`; 404.
  - `POST /api/admin/users/{id}/make-freelancer {role_id, access_ends_on}` → 200 `AdminUserView`; 422 `already_a_freelancer`, `role_not_allowed_for_freelancer`, `freelancer_requires_assigned_scope`, `end_date_required`, `move_leads_first`, `own_role`; 404.

Rules, in one transaction each:
- `make_staff`: the person is a freelancer with an email; clear `is_freelancer` and `access_ends_on`; give the role with `set_role` (studio or sales area); issue a pending studio invitation for their email with the normal expiry; end their sessions; audit `user.made_staff` with the role before and after. No message is sent to the person (the Admin tells them); the invitation only lets Google be linked.
- `make_freelancer`: the person is staff, not the actor, and holds no open leads (`db::sales::access::strands_leads` after the change → `MoveLeadsFirst`); the role fits a freelancer (`crate::scope::role_fits_freelancer`, scope Assigned); set `is_freelancer` and the end date (today IST or later); queue `forget_google`; end their sessions; audit `user.made_freelancer`.

- [ ] **Step 1: Write the failing tests** (harness and fixtures as in `crates/api/tests/it/sales/one_role.rs`)

```rust
#[sqlx::test]
async fn a_freelancer_made_staff_can_link_google_and_code_sign_in_stops(pool: PgPool) {
    // freelancer `f` with email f@studio.test and role Freelancer
    let res = t.call(Method::POST, &format!("/api/admin/users/{f}/make-staff"), &t.admin,
                     Some(json!({ "role_id": t.artist_role }))).await;
    assert_eq!(res.status(), 200);
    assert_eq!(res.json()["is_freelancer"], false);
    assert_eq!(res.json()["access_ends_on"], Value::Null);
    assert_eq!(res.json()["role_name"], "Artist");
    // the staff sign-in rule: a pending studio invitation for exactly this email
    let pending = db::users::find_pending_invitations(&t.db, t.studio, "f@studio.test", t.now).await.unwrap();
    assert_eq!(pending.iter().filter(|i| i.side == Side::Studio && i.user_id == f).count(), 1);
    // a code sign-in for a staff member is refused, as for any staff
    assert_eq!(t.request_code("f@studio.test").await.status(), 200); // same answer as an unknown address
    assert!(t.last_email_to("f@studio.test").await.is_none());
    // their old sessions are gone
    assert_eq!(t.call(Method::GET, "/api/me", &f_session, None).await.status(), 401);
}

#[sqlx::test]
async fn a_freelancer_with_no_email_is_refused(pool: PgPool) {
    // freelancer known by WhatsApp number only
    assert_eq!(res.status(), 422);
    assert_eq!(res.json()["error"], "email_required");
}

#[sqlx::test]
async fn made_staff_then_google_with_another_email_is_refused_and_the_invitation_stays(pool: PgPool) {
    // db-level: the lookup google.rs uses finds no invitation for other@x.test
    assert_eq!(db::users::find_pending_invitations(&t.db, t.studio, "other@x.test", t.now).await.unwrap().len(), 0);
    assert_eq!(pending_for("f@studio.test").await.len(), 1);
}

#[sqlx::test]
async fn staff_made_freelancer_loses_google_and_gets_an_end_date(pool: PgPool) {
    // 200; is_freelancer true; access_ends_on == the date sent; a `google_forget` job is queued;
    // 422 end_date_required without a date; 422 move_leads_first for a rep with an open lead;
    // 422 own_role when the Admin targets themself.
}

#[sqlx::test]
async fn someone_who_is_not_a_freelancer_is_refused(pool: PgPool) {
    assert_eq!(res.json()["error"], "not_a_freelancer");
}
```

- [ ] **Step 2: Run them, expect failure**

Run: `cargo test -p api --test it admin_staff_change`
Expected: FAIL (404 on the new routes).

- [ ] **Step 3: Implement `make_staff`, `make_freelancer` and the two routes** as specified above. The caller's rights are checked as `PATCH /api/admin/users/{id}` checks a role change (`users.manage`, the role within the actor's own, `app.sales_may_grant` for a sales role).

- [ ] **Step 4: Run the tests, expect pass; then the neighbours**

Run: `cargo test -p api --test it admin_staff_change roles_admin one_role invitations auth`
Expected: all pass.

- [ ] **Step 5: `npm run gen:api` in `web/`, then commit**

```bash
git add crates/db/src/users.rs crates/api/src/routes/admin_users.rs crates/api/tests/it web/src/lib/api
git commit -m "feat(api): an Admin makes a freelancer a staff member, and a staff member a freelancer"
```

### Task A2: Admin > People

**Files:**
- Create: `web/src/lib/admin/StaffChangeDialog.svelte`, `web/src/lib/admin/staff-change.ts`, `web/src/lib/admin/staff-change.test.ts`
- Modify: the Admin > People row menu (where "Change role" and "Deactivate" are built), `web/src/lib/admin/errors.ts` (the new codes)
- Test: `web/tests/e2e/admin.spec.ts` (one test)

**Interfaces:**
- Consumes: the two routes of Task A1.
- Produces: `staffChangeItems(person, me): MenuEntry[]` ("Make a staff member…" on a freelancer's row, "Make a freelancer…" on a staff row that is not the Admin's own); `staffRoles(roles)` and `freelancerRoles(roles)` for the dialog's Role list.

Exact words:
- Dialog title: "Make {name} a staff member". Body: "They will sign in with Google on the Xperienz team tab, using {email}. Their sign-in by code stops, and they are signed out now." Button: "Make staff member".
- No email: the menu item is there; the dialog says "Add an email for {name} first. Staff sign in with Google." and has only Close.
- After success, a notice that stays until dismissed: "Tell {name} to sign in on the Xperienz team tab with {email}."
- The other way: title "Make {name} a freelancer"; fields Role and "Access ends" (required); body "They will sign in with a code sent to their email or WhatsApp. Their Google sign-in stops, and they are signed out now."

- [ ] **Step 1: Failing unit tests** in `staff-change.test.ts`: a freelancer's row offers only "Make a staff member…"; a staff row offers only "Make a freelancer…"; the Admin's own row offers neither; `freelancerRoles` keeps only roles with scope Assigned.
- [ ] **Step 2: Run** `npx vitest run src/lib/admin/staff-change.test.ts` and see them fail.
- [ ] **Step 3: Implement** the helpers, the dialog (shared `Dialog`, `Field`, `Select`, `DatePicker`) and the menu items.
- [ ] **Step 4: Browser test** in `admin.spec.ts`: seed, sign in as the Admin, open the freelancer's menu, make them an Artist, expect the row's role to read "Artist" and the notice text above with the seeded email.
- [ ] **Step 5: Run** `npm run check`, `npx vitest run`, `npx playwright test admin.spec.ts`; commit.

---

# Part B: one company record

Rulings made while planning (each differs from, or sharpens, the spec; the spec is updated to match):
- **A new table, not a rename.** `app.companies` is created and takes the old ids. Renaming `app.client_companies` would break the previous release's code during a deploy.
- **The deploy window.** For one release `app.client_companies` stays with an after-insert trigger that mirrors a new row into `app.companies` (a New project pressed in those minutes), and `app.sales_companies` refuses writes with `company_moved`. Both are dropped in the next release (Task B8).
- `app.projects.client_company_id` keeps its name; only its foreign key moves.

### Task B1: the tables, the move and the rules (migration 0092)

**Files:**
- Create: `crates/db/migrations/0092_one_company.sql`
- Modify: `crates/db/tests/it/rls.rs` (`ALL_TABLES`, the definer list), `crates/db/tests/it/upgrade_order.rs`
- Test: `crates/db/tests/it/one_company.rs` (new; add to the `it` module list)

**Interfaces (produces):**

Tables
- `app.companies (id uuid pk, studio_id, name text not null check (btrim(name) <> ''), website text, location text, country char(2) check (country ~ '^[A-Z]{2}$'), client_since timestamptz null, created_at, updated_at, unique (id, studio_id))`. Partial unique index `(studio_id, lower(name)) where client_since is not null`. Trigram index on `lower(name)`.
- `app.company_sales (company_id uuid pk, studio_id, owner_id uuid null, segment text, sub_segment text, notes text, twenty_id text, created_at, updated_at)`, foreign keys to `app.companies (id, studio_id)` on delete cascade and `app.users (id, studio_id)`; unique `(studio_id, twenty_id) where twenty_id is not null`.

Row rules
- `app.companies` select for `xp_app`: same studio, and one of: `app.sales_sees_all()`; the row is a client and `app.current_side() = 'studio'`; `id in (select app.my_company_ids())`; `app.company_visible_to_sales(id)`.
- `app.company_sales` select: same studio (`app.sales_studio_id()`), and `app.sales_sees_all()` or `owner_id in (select app.sales_visible_owner_ids())` or `exists (select 1 from app.sales_people p where p.company_id = company_sales.company_id)`.
- No insert, update or delete grant on either table to `xp_app`: writes go through the functions below.

Functions (all SECURITY DEFINER)
- `app.company_visible_to_sales(p_company uuid) returns boolean`: the caller owns its sales part, or sees a person at it.
- `app.company_create(p_name text, p_website text, p_location text, p_country text, p_as_client boolean, p_owner uuid, p_at timestamptz) returns uuid`: studio side with `project.create` may pass `p_as_client = true`; a sales user (`sales.use`) creates a prospect owned by `p_owner` (themself unless they see all). Raises `name_taken` (23505) only for a client name already used by a client.
- `app.company_rename(p_id uuid, p_name text, p_at timestamptz)`, `app.company_details(p_id uuid, p_website text, p_location text, p_country text, p_at timestamptz)`: Admin (`users.manage`), or the sales owner, or `sales.see_all`.
- `app.company_sales_set(p_id uuid, p_owner uuid, p_segment text, p_sub_segment text, p_notes text, p_at timestamptz)`: the sales owner or `sales.see_all`; creates the sales part if there is none.
- `app.company_mark_client(p_id uuid, p_at timestamptz)`: sets `client_since` if null; raises `name_taken` if another client has the name.
- `app.company_projects(p_id uuid) returns table (project_id uuid, name text, delivery_on date, state text)`: for someone with no project rights who owns the company's sales part or sees all sales; `state` is the word the studio home's Running list uses for the project.
- `app.company_merge(p_keep uuid, p_remove uuid, p_keep_sales_of uuid, p_at timestamptz) returns integer`: `users.manage` or `sales.see_all`; both rows locked in id order; moves `sales_people`, staged import rows, `projects` and `client_users`; fills `keep`'s empty details; keeps the sales part of `p_keep_sales_of` (null allowed when at most one has an owner, else `both_owned`); one `company.merged` audit entry; a Status-kind timeline line on each moved person; deletes `p_remove`; returns the people moved.
- `app.company_duplicates() returns table (name_key text, ids uuid[])`: groups of two or more by `lower(btrim(name))` with runs of spaces folded, among rows the caller sees; `sales.see_all` or `users.manage` only.

Replaced so they read the new tables: `app.sales_company_taken`, `app.sales_inbox_claim`, `app.sales_inbox_rows`, `app.sales_numbers_core`, `app.sales_onboard_project`, `app.sales_people_company_owner`, `app.sales_people_search_ids`, `app.privacy_rules`. `app.sales_onboard_project` marks the same company a client instead of inserting one.

The move, in this order: create; copy every `client_companies` row (`client_since = created_at`); for each `sales_companies` row with no link insert a company with the same id and its sales part; for each linked one write details and the sales part onto the client's id and repoint `sales_people.company_id` and the staged import rows; stop with an error naming the ids if a client is linked from two sales companies; move the foreign keys of `projects`, `client_users`, `sales_people` and the staged import rows to `app.companies`; add the mirror trigger on `client_companies` and the refusing trigger on `sales_companies`.

- [ ] **Step 1: Write the failing tests** in `one_company.rs`

```rust
/// Who reads what. Rows: (who, prospect row, client row, prospect's sales part, client's sales part).
#[sqlx::test]
async fn who_reads_a_company_and_its_sales_part(pool: PgPool) {
    // world: prospect P owned by rep A; client C owned by rep A; client D with no sales part.
    let expect = [
        ("admin",        true,  true,  true,  true),
        ("sales_lead",   true,  true,  true,  true),
        ("rep_a",        true,  true,  true,  true),
        ("rep_b",        false, true,  false, false),
        ("lead_artist",  false, true,  false, false),
        ("artist",       false, true,  false, false),
        ("freelancer",   false, true,  false, false),
        ("client_of_c",  false, true,  false, false),
        ("client_of_d",  false, false, false, false),
    ];
    for (who, p, c, ps, cs) in expect { /* select by id as `who`; assert found == expected */ }
}

#[sqlx::test]
async fn cover_for_leave_opens_a_prospect_and_its_end_closes_it(pool: PgPool) {
    // rep B covers rep A's person at P: B reads P and P's sales part; cover removed: both gone.
}

#[sqlx::test]
async fn nobody_writes_the_tables_directly(pool: PgPool) {
    // as rep A and as admin: insert/update/delete on app.companies and app.company_sales → 42501.
}

#[sqlx::test]
async fn the_write_functions_hold_their_rules(pool: PgPool) {
    // rep B: company_rename(P) → 42501; company_sales_set(P) → 42501.
    // artist: company_create(as_client => true) with project.create → a client; company_sales_set → 42501.
    // rep A: company_create("Kestrel Films") while a client "Kestrel Films" exists → a prospect (no error).
    // company_mark_client on that prospect → 23505 name_taken.
}

#[sqlx::test]
async fn a_merge_moves_everything_and_leaves_one_record(pool: PgPool) {
    // keep = client C (2 projects, 1 sign-in person); remove = prospect P (3 people, 1 staged row).
    assert_eq!(merged_people, 3);
    assert_eq!(count("sales_people where company_id = C"), 3);
    assert_eq!(count("companies where id = P"), 0);
    assert_eq!(count("audit_events where action = 'company.merged'"), 1);
    // both have an owner and p_keep_sales_of is null → 23514 both_owned.
}

#[sqlx::test]
async fn the_upgrade_moves_every_shape(pool: PgPool) {
    // previous release's schema with: a client with a project and a sign-in person; an unlinked
    // sales company with 2 people; a linked pair; two prospects both named "Orbit".
    // after 0092: 4 companies; the project's client_company_id unchanged; the linked pair is one
    // row with the client's id, client_since set and the sales company's owner; both "Orbit" exist;
    // people of the linked sales company point at the client's id.
}

#[sqlx::test]
async fn the_upgrade_stops_on_a_client_linked_twice(pool: PgPool) { /* error names both ids */ }

#[sqlx::test]
async fn the_old_tables_behave_for_one_release(pool: PgPool) {
    // insert into app.client_companies as the owner role → the same id appears in app.companies as a client.
    // insert or update on app.sales_companies → error 'company_moved'.
}
```

- [ ] **Step 2: Run** `cargo test -p db --test it one_company` and see them fail (the relation `app.companies` does not exist).
- [ ] **Step 3: Write `0092_one_company.sql`** to the interfaces above.
- [ ] **Step 4: Run** `cargo test -p db --test it one_company rls security_checklist upgrade_order sales` with `PG_DUMP` set; all pass.
- [ ] **Step 5: Commit** `feat(db): one company record with a protected sales part (0092)`.

### Task B2: the database layer reads and writes the new record

**Files:**
- Modify: `crates/db/src/companies.rs`; `crates/db/src/sales/crm/list.rs`, `crm/write.rs`, `people.rs`, `lead/onboard.rs`, `day/cover.rs`, `day/retry.rs`, `day/today.rs`, `day/topup.rs`, `followups.rs`, `calling/inbound.rs`, `imports/review.rs`, `imports/undo.rs`, `imports/write.rs`, `testing.rs`; `crates/db/src/projects.rs`, `studio_home.rs`, `invitations.rs`, `testing.rs`, `testing_client_home.rs`
- Test: the existing tests of each module, plus `crates/db/tests/it/one_company.rs`

**Interfaces (produces), in `db::companies`:**
- `struct Company { id, name, website, location, country, client_since }`, `struct CompanySales { owner_id, segment, sub_segment, notes }`
- `list(conn, Filter { stage: Option<Stage>, q: Option<&str>, owner: Option<UserId>, cursor, limit }) -> Page<CompanyItem>` (`enum Stage { Prospect, Client }`)
- `get(conn, id) -> Option<(Company, Option<CompanySales>)>` (the sales part is `None` when the caller may not read it)
- `create(conn, NewCompany, now) -> Result<Uuid, CreateFail>`, `rename`, `set_details`, `set_sales`, `mark_client`, `merge`, `duplicates`, `projects_for_sales`
- `db::sales::crm::write::create_company` / `patch_company` and `list::companies` become thin callers of these, so imports and the sales routes keep one path.

- [ ] **Step 1:** in `one_company.rs` add `get_hides_the_sales_part_from_a_lead_artist` (`get` as a Lead Artist on client C returns `Some((company, None))`; on prospect P returns `None`) and `list_filters_by_stage` (as the sales lead: `stage = Prospect` → 1, `Client` → 2 in the Task B1 world). Run, see them fail to compile.
- [ ] **Step 2:** implement `db::companies`; switch each listed module from `app.sales_companies` / `app.client_companies` to the new tables. No query names the old tables after this task: `grep -rn "sales_companies\|client_companies" crates/*/src` returns only comments.
- [ ] **Step 3:** run `cargo test -p db --test it one_company sales sales_core client_aware_rls` and the db unit tests; all pass.
- [ ] **Step 4:** commit `refactor(db): companies and their sales part behind db::companies`.

### Task B3: the API

**Files:**
- Modify: `crates/api/src/routes/companies.rs`, `crates/api/src/routes/sales/people.rs` (the four `/api/sales/companies` routes are removed), `crates/api/src/routes/sales/lead.rs` (onboarding), `crates/api/src/routes/projects.rs`
- Test: `crates/api/tests/it/companies.rs` (new), `crates/api/tests/it/sales/onboard.rs`, `sales/people.rs`

**Interfaces (produces):**
- `GET /api/companies?stage=prospect|client&q=&owner_id=&cursor=&limit=` → `{ items: CompanyItem[], next_cursor }`; `CompanyItem { id, name, client_since, location, country, owner_id?, owner_name?, people_count? }` (the last three only for someone who reads the sales part).
- `GET /api/companies/{id}` → `CompanyView { id, name, website, location, country, client_since, sales: CompanySalesView | null, can: { rename, edit_sales, merge } }`; 404 when not visible.
- `POST /api/companies { name, website?, location?, country?, as_client }` → 201; 409 `name_taken`; 422 `invalid_name`.
- `PATCH /api/companies/{id} { name?, website?, location?, country? }`; `PATCH /api/companies/{id}/sales { owner_id?, segment?, sub_segment?, notes? }`.
- `GET /api/companies/{id}/people` (sales contacts; sales readers only), `GET /api/companies/{id}/projects` (studio readers get today's project rows; a sales reader with no project rights gets `{ name, delivery_on, state }` only).
- `GET /api/companies/duplicates` → `{ groups: [{ name, companies: CompanyItem[] }] }`; `POST /api/companies/{id}/merge { remove_id, keep_sales_of? }` → `{ moved_people }`; 422 `both_owned`; 404.
- Onboarding: `POST /api/sales/onboard` keeps its request; `use_client_company_id` now means "merge this prospect into that client". Answer adds `merged: bool`. `client_company_id` in the answer is the company's id.

- [ ] **Step 1: Failing tests** in `companies.rs`

```rust
#[sqlx::test]
async fn a_lead_artist_gets_a_client_without_its_sales_part(pool: PgPool) {
    let v = t.call(Method::GET, &format!("/api/companies/{c}"), &t.lead_artist, None).await;
    assert_eq!(v.status(), 200);
    assert_eq!(v.json()["sales"], Value::Null);
    assert_eq!(t.call(Method::GET, &format!("/api/companies/{p}"), &t.lead_artist, None).await.status(), 404);
    assert_eq!(t.call(Method::GET, &format!("/api/companies/{c}/people"), &t.lead_artist, None).await.status(), 404);
}

#[sqlx::test]
async fn a_rep_gets_three_facts_about_a_project_and_cannot_open_it(pool: PgPool) {
    let rows = t.call(Method::GET, &format!("/api/companies/{c}/projects"), &t.rep_a, None).await.json();
    assert_eq!(rows["projects"][0].as_object().unwrap().keys().collect::<Vec<_>>(), ["delivery_on", "name", "state"]);
    assert_eq!(t.call(Method::GET, &format!("/api/projects/{project}"), &t.rep_a, None).await.status(), 404);
}

#[sqlx::test]
async fn onboarding_keeps_the_id_and_a_same_named_client_offers_the_merge(pool: PgPool) {
    // onboard prospect P → answer.client_company_id == P; companies count unchanged; P.client_since set.
    // prospect "Kestrel Films" while client "Kestrel Films" exists → 409 client_exists with its id;
    // again with use_client_company_id → 200, merged == true, the prospect's id is gone,
    // its 2 people are at the client.
}

#[sqlx::test]
async fn onboarding_and_a_merge_of_the_same_company_at_once_leave_one_client_and_one_project(pool: PgPool) {
    // two tasks, tokio::join!: one onboard(P), one merge(keep C, remove P).
    // afterwards: exactly one of P / C remains as the people's company, and at most one project was made.
}
```

- [ ] **Step 2:** run `cargo test -p api --test it companies` and see 404s.
- [ ] **Step 3:** implement the routes over `db::companies`; remove the four sales company routes; update onboarding and `routes/projects.rs` (a project's client may be any company the creator sees; picking a prospect calls `mark_client` in the same transaction).
- [ ] **Step 4:** run `cargo test -p api --test it companies sales isolation security exports starting_work`; `cargo clippy --workspace --all-targets -- -D warnings`; all clean.
- [ ] **Step 5:** `npm run gen:api`; commit `feat(api): one set of company endpoints; onboarding keeps the record`.

### Task B4: the copy from Twenty and the imports

**Files:**
- Modify: `crates/twenty-copy/src/steps/companies.rs`, `steps/people.rs`, `steps/notes.rs`, `steps/mod.rs`, `verify.rs`
- Test: `crates/twenty-copy/tests/core.rs`, `tests/history.rs`; `crates/api/tests/it/sales/imports.rs`

- [ ] **Step 1:** add to `core.rs`: `a_company_is_found_again_by_its_twenty_id` (run the companies step twice: the count of `app.companies` is the same and `app.company_sales.twenty_id` holds each id once) and `a_twenty_company_named_like_a_client_becomes_a_prospect` (a client "Kestrel Films" exists; the copy brings "Kestrel Films": 2 rows with that name, one with `client_since` null). In `imports.rs`: `an_import_row_naming_a_clients_company_makes_a_prospect`. Run, see them fail.
- [ ] **Step 2:** switch the copy to `app.companies` + `app.company_sales` through the sales system context (it sees all of its studio).
- [ ] **Step 3:** run `cargo test -p twenty-copy` and `cargo test -p api --test it sales::imports`; pass.
- [ ] **Step 4:** commit `refactor(twenty-copy): companies land in the one company record`.

### Task B5: the screens

**Files:**
- Create: `web/src/routes/(app)/companies/+page.svelte`, `+page.server.ts`, `[id]/+page.svelte`, `[id]/+page.server.ts`; `web/src/lib/companies/{CompanyHeader,CompanyProjects,CompanySales,MergeDialog,Duplicates}.svelte`, `web/src/lib/companies/{company,merge}.ts` with tests
- Modify: the sidebar's items (Companies in the sales group; Clients under Settings > Studio, which is this list with `stage=client`), `web/src/lib/sales/lead/OnboardDialog.svelte` and `onboard.ts`, the New project form's Client field, `web/src/lib/sales/people/CompanyPeople.svelte`
- Remove: `web/src/routes/(app)/sales/companies/**`, `web/src/routes/(app)/admin/clients/**` (each replaced by a redirect to the new address)
- Test: `web/tests/e2e/companies.spec.ts` (new), `sales-people.spec.ts`, `planning.spec.ts`, `sales-qa.spec.ts` (journey J4)

**Interfaces (produces):** `sections(view, me): ('people' | 'sales' | 'projects' | 'sign_in')[]` (which sections the page draws); `stageText(company, today): string` ("Prospect", or "Client since Dec 2026"); `mergeChoice(a, b): 'none' | 'ask'` (ask which sales part to keep when both have an owner).

Exact words: page title is the company's name; the stage beside it as a quiet pill. Section headings: "People", "Sales", "Projects", "Who can sign in". A rep's Projects rows read "{name} · {state} · delivery {date}" with no link. Merge dialog title "Merge {remove} into {keep}"; body "{remove}'s people, projects and sign-in people move to {keep}. {remove} is removed. This cannot be undone."; button "Merge". Onboarding with a same-named client: "A client called {name} already exists." with "This is the same company" and "It is a different company".

- [ ] **Step 1: Failing unit tests**: `sections` for an Admin, a rep who owns it, a Lead Artist and a rep who does not own it (`['people','sales','projects','sign_in']`, `['people','sales','projects']`, `['projects']`, `['projects']` for a client they do not own); `stageText`; `mergeChoice`.
- [ ] **Step 2:** run vitest on them, see them fail.
- [ ] **Step 3:** build the list (shared `List`, column headings, a Prospect / Client filter, "Possible duplicates" above the list when there are any) and the page.
- [ ] **Step 4: Browser tests** in `companies.spec.ts`: a Lead Artist opens a client and sees no "Sales" or "People" heading; a rep opens their prospect, onboards it and the address keeps the same id with "Client since" shown; the sales lead merges a duplicate and the removed company's address answers Not found; `/sales/companies/<id>` and `/admin/clients` land on the new addresses. Axe on each page at 1366 and 390 wide: no violations, no sideways scroll.
- [ ] **Step 5:** run `npm run check`, `npx vitest run`, the four specs; commit.

### Task B6: everything else that reads a company

**Files:** `crates/api/src/export/mod.rs`, `crates/api/src/assistant/cards.rs` (and the helper's company lookup), `crates/notify/src/facts.rs`, `crates/api/src/routes/media.rs`, `crates/db/src/studio_home.rs`
**Test:** `crates/api/tests/it/companies_side_doors.rs` (new), `crates/api/tests/it/exports.rs`, `crates/notify/tests/it/sharing.rs`

- [ ] **Step 1: Failing tests** in `companies_side_doors.rs`, each as a Lead Artist and as an Artist, in a world with prospect P (notes "budget 40k", owner rep A) and client C (notes "paid late"):

```rust
// the AI helper's company lookup for "P's name" → no match; for C → name only
// a project export of C's project contains C's name and not "paid late"
// the notification facts for a project of C contain C's name and no owner, segment or notes
// GET /api/companies?q=<P's name> → items == []
```

- [ ] **Step 2:** run them; fix each reader that leaks or still names an old table.
- [ ] **Step 3:** run `cargo test -p api --test it companies_side_doors exports assistant` and `cargo test -p notify`; pass. Commit.

### Task B7: verification and the release

- [ ] `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] `cargo test -p db --test it one_company rls security_checklist upgrade_order sales sales_core client_aware_rls` (with `PG_DUMP`).
- [ ] `cargo test -p api --test it companies companies_side_doors sales isolation security exports admin_staff_change`; `cargo test -p twenty-copy`; `cargo test -p notify`.
- [ ] `npm run gen:api` (no diff), `npm run check`, `npx vitest run`.
- [ ] `npx playwright test companies.spec.ts sales-people.spec.ts planning.spec.ts admin.spec.ts`; `SALES_QA=1 npx playwright test sales-qa` (J1 to J5, both widths), screenshots to `ux-review/one-company/`.
- [ ] `scripts/ci-secret-scan.ps1`: 0 hits.
- [ ] One pull request. Its description states what 0092 does to live data (15 companies become 15 rows, no merge, no id changes, nobody signed out) and the read-only counts to run on the server before and after: `count(*)` of `app.companies` (15), clients (4), prospects (11), `app.company_sales` (11), projects still pointing at an existing company (6), sign-in people (5).
- [ ] No merge and no deploy without the owner's word.

### Task B8: the clean-up release (after B7 is live)

**Files:** `crates/db/migrations/0113_one_company_cleanup.sql` (numbered 0113: 0093 to 0112 were taken by then), `crates/db/tests/it/rls.rs`, `one_company.rs`, `upgrade_order.rs`, `docs/operations/deploy.md`

- [ ] **Step 1:** test `the_old_company_tables_are_gone` (`to_regclass('app.client_companies')` and `to_regclass('app.sales_companies')` are null; `app.projects`' foreign key names `app.companies`). Run, see it fail.
- [ ] **Step 2:** `0113`: first check, inside the migration, that every row of both old tables is in `app.companies` / `app.company_sales` as 0097 carried it and that nothing points at an old table (the owner's condition, 17 Dec: no data loss); a deliberate change since the move passes (a difference when the record's `updated_at` is after the move; a gone id when a `company.merged` event after the move removed it into a company still there); anything else stops it with the row's id and nothing is dropped (tests `the_cleanup_refuses_a_row_the_new_tables_lack_and_drops_nothing`, `the_cleanup_lets_through_changes_made_since_the_move`, `the_cleanup_drops_the_old_tables_when_every_row_moved`). Then drop the two triggers and their functions, then `app.sales_companies`, then `app.client_companies`; remove both from `ALL_TABLES`. A contract release: `deploy/release.sh <sha> --contract`, after the read-only check in `docs/operations/deploy.md`.
- [ ] **Step 3:** run the db tests of B7; commit; its own pull request; no merge or deploy without the owner's word.

---

## Not in this plan

- Linking a sales contact to the client's sign-in person when they are the same human.
- Any change to who owns a company or how leads are assigned.
- The sidebar itself, the calling layout and the wording fixes from the UI review of 10 Dec.
