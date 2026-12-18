# Working on the Xperienz studio portal

Read this before exploring. It exists because agents spent much of their time finding these things
out again, and because the same few omissions kept costing a full test run each.

Rust/Axum + sqlx + Postgres 18 with forced row-level security; SvelteKit / Svelte 5; dark UI only.
Live at studio.xperie.nz, used by real clients and sales reps.

## Where things are

| You want | Look in |
|---|---|
| A route | `crates/api/src/routes/` (sales: `routes/sales/`) |
| SQL and row rules | `crates/db/src/` (sales: `db/src/sales/`), `crates/db/migrations/` |
| Rules with no database | `crates/domain/src/` |
| Gmail, WhatsApp, Gemini and so on, each with a fake | `crates/providers/src/` |
| New-project draft: preview, create, the helper's drafts | `crates/api/src/draft/`, `routes/project_draft.rs`, `web/src/lib/project-draft/` |
| AI helper: chat, tools, cards | `crates/api/src/assistant/`, `routes/assistant/`, `crates/domain/src/assistant/`, `web/src/lib/assistant/` |
| Project page, studio side / client side | `web/src/lib/studio/ProjectPage.svelte` (the plan: `PlanPart`, `PlanRow`; "…": `project-menu.svelte.ts`) / `web/src/lib/client/` |
| A milestone's fields, shared by Create and the project page | `web/src/lib/plan/MilestoneFields.svelte` |
| Sales: lead page, Today, imports, email, calls | `web/src/lib/sales/{people,day,imports,google,calls}/` |
| Page widths, sidebar | `web/src/routes/(app)/+layout.svelte` |
| Kit, tokens, the words we use | `web/src/lib/ui/`, `web/src/lib/theme/tokens.css`, `docs/ui-components.md`, `docs/glossary.md` |
| Why something is the way it is | `docs/superpowers/specs/` |
| Test helpers | `crates/*/tests/it/`, `web/tests/e2e/*-helpers.ts` |

## If you add one of these, also do this

Each of these is checked by a test, and each has failed whole runs.

| You added or changed | Also |
|---|---|
| Anything in an API request, response or route | `npm run gen:api` in `web/`, commit `src/lib/api/openapi.json` and `schema.d.ts`. **The most common failure.** Do it last, after every merge |
| A route | List it in `crates/api/tests/it/openapi.rs` |
| A table | `ALL_TABLES` (or `NO_DIRECT_ACCESS`) and a row in `populate_everything`, `crates/db/tests/it/rls.rs`; enable **and** force RLS; policies and grants for `xp_app`; wrap function calls in policies as `(select app.f())` |
| A `security definer` function | The list in `definer_functions_pin_search_path` (`rls.rs`); pin `search_path`; revoke from public in the same migration |
| An audit action | A sentence in `web/src/lib/audit/labels.ts`; if it has a new subject, `crates/db/tests/it/audit_read.rs` |
| A migration | Use the number you were given; expand-only (the previous release must keep working on it); never edit one that has been released |
| A label, button or field name | Search `web/tests/e2e` for the old words and update them |
| A colour, size or control | Tokens and the kit only; no native select, date or file inputs; only the main button is orange |

Quick check of the web ones, a few seconds:
`npx vitest run src/lib/audit src/lib/theme src/lib/ui src/lib/shell src/lib/client/words.test.ts`

## Rules that don't bend

- The person's own rights decide everything: every query runs as them (`with_user`). What someone
  may not see is answered 404 and is absent, not hidden.
- Nothing reaches a client without someone in the studio pressing the button for it.
- Tests use the fakes. Never call a real provider, spend Apollo credits or read an `.env` file.
- Plain short English on screen. No jargon.

## Working quickly

1. **Batch.** Read all the files you need in one go, several calls in one message. Make all the
   edits for one part before checking any of them. Don't re-read a file you have just edited.
2. **Write the tests with the code, and don't run them one by one.** No run just to see a test fail.
3. **Before a push, once:** `cargo fmt --check`, `cargo clippy -j 4` on the crates you changed (it
   covers `cargo check`), `npm run check`, vitest on what you touched, `scripts/ci-secret-scan.ps1`.
4. **Then only the tests that matter, on GitHub,** in one run:
   `gh workflow run ci.yml --ref <branch> -f e2e_only="sales-imports planning.spec.ts:177" -f rust_only="api sales::imports rounds::"`
   (`rust_only`: the crate, then name filters.) A second such run cancels the first.
5. **Fix everything a run found, then run again.** Never one fix per run.
6. The full suite runs once, on the combined branch (`-f full_e2e=true`). That run, not a chosen one,
   is what says the work is green.
7. While something runs, do other work. Don't sleep and poll.

Known to fail now and then for no reason of yours; re-run once: `media-review.spec.ts:352`, and
sales specs when Today's top-up lands mid-test (answer `/api/sales/today/top-up` with
`{queued: false}`). The Security audit job is red on main.
