# Plan 8: production hardening, audit and launch

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan slice by slice. Steps use checkbox (`- [ ]`) syntax for tracking. The plan is built as **vertical slices**: one agent builds one slice end to end (migration, db, API, worker, web, scripts, docs, tests) on a **long-lived lane** worktree. Slices merge into `plan-08-hardening` in the order of the merge table. The model for each slice is named in its heading: **Sonnet by default, Opus for the security-critical pieces.** **Plan 8 runs in parallel with Plans 6 and 7.** The three plans share only the files listed under "Living next to Plans 6 and 7".

**Goal:** Make the portal safe to put on the internet and keep running. Admins get an **audit viewer** that shows and filters decisions recorded for the client. The studio can **export a project's decision history as PDF or CSV** for disputes. The record endpoints are **rate-limited**, a burst of recordings by one person **alerts the Admins**, and the correction path is written down. **Personal data** can be exported and erased on request, agreement notes included, and stays out of logs. Admins can **delete an archived project's media** by hand. The stack is deployed to **one Linux VPS** behind Caddy (TLS, firewall, automatic security updates, a near-zero-downtime release and a one-command rollback). **GitHub Actions** runs the Rust and web tests, a Playwright subset, a secret scan and the image build, and is **green on GitHub**. A **watchdog** sends alerts to Admins by email and WhatsApp (site down, disk low, backups failing, many decisions recorded quickly). **Backups** become continuous (WAL-G, point-in-time) plus the nightly dump, with a scripted **restore drill** that includes un-hiding a deleted final. The production **B2 bucket's retention and CORS** are checked by a script. A **launch checklist** lists every remaining step, the owner's manual tasks and the real-device tests of spec §14.

**Architecture:**
- **One migration, 0030** (`0030_hardening.sql`). Each slice appends its own section, headed `-- H<n>: …`, which is allowed while no persistent database has applied 0030 (Plan 5 precedent). The fix round uses **0031**. 0030 references nothing created by 0026–0029 (Plans 6 and 7), so the plans can merge in any order.
- **Audit:** `app.audit_events` gains a derived, nullable `project_id`, filled by a `before insert` trigger from the target, so **no existing `db::audit::record` call site changes**. It also gains two indexes. `GET /api/admin/audit` (`audit.view`) is keyset-paginated. The web page `/admin/audit` has a **"Recorded for the client"** filter.
- **Export:** a new capability **`history.export`** (Lead and Admin). **CSV** is served synchronously by the API. **PDF** is a job: the API writes a self-contained HTML file to the bucket, `worker-general` prints it through the existing isolated render service (a new `POST /pdf`, JavaScript off), and the web page polls for the PDF. Every export is audited.
- **Abuse:** one Axum layer, `abuse::record_limit`, guards every route whose path contains `/record` (a test enumerates the OpenAPI paths, so Plan 6 and 7 routes are covered automatically). Its counts come from `app.on_behalf_records`; no new table. Bursts are detected by the watchdog through a definer function.
- **Personal data:** `db::privacy` builds a per-person JSON export and performs **erasure as anonymisation**. Notes chosen by the Admin are redacted through owner-only definer functions, the only writes that the append-only guards allow. Erasures are recorded without personal data, so they are **re-applied after a restore**. Postgres logs no row values.
- **Ops:** a new binary **`watchdog`** (in the API image, its own compose service, its own least-privilege role `xp_ops`) checks health every minute and sends alerts through a trait **`providers::ops_alert::AlertSink`**. Until Plan 7 merges, the sink is direct (the existing SES and Meta senders). After that, it goes through Plan 7's channel layer (contract C7-1).
- **Deploy:** `deploy/vps/provision.sh` (Ubuntu 24.04), image tags from GHCR, and `deploy/release.sh` / `deploy/rollback.sh`. Caddy holds requests while a container restarts (`lb_try_duration`). Postgres runs in a small image with WAL-G.
- **CI:** `.github/workflows/ci.yml` is repaired first (it starts no run on GitHub today), then reshaped: a PR subset under about 15 minutes, the full browser suite nightly and on `main`, pinned action SHAs, a pattern secret scan and `shellcheck`.

**Tech stack additions:**
- **WAL-G**: a pinned release binary with a verified SHA-256, in `deploy/postgres.Dockerfile`. If no WAL-G release supports Postgres 18 at build time, use **pgBackRest** instead and ledger the ruling.
- **`shellcheck`** and **`actionlint`** in CI, as pinned container images.
- No metrics stack: no Prometheus, Grafana or Loki in the first release (D17).

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`:
- §3: the audit log and preview-as are logged, and "anything a user cannot access returns not found".
- §9: notifications channels; sign-in rate limits.
- §10: the stack, deployment, monitoring, the audit log, and backups with WAL-G and point-in-time recovery.
- §14: real-device tests.
- §15: single studio, IST.
- §16: WhatsApp INR billing and messaging limits; the SES bounce limits.

**Binding inputs (read before Task 0):**
- `2026-11-30-future-plans-notes.md` §"Plan 8": every point there is a requirement.
- `2026-12-01-plans-6-8-owner-answers.md` §"Plan 8": one VPS; the domain is undecided and configurable; alerts by email and WhatsApp to Admins; a private GitHub repo with Actions; export as PDF and CSV; keep all media, with Admins able to delete a project's media by hand; no pricing.
- **Coordinator update (1 Dec 2026):** the repo exists. `origin = https://github.com/viplavXpz/project-management.git`, it is private, and `main` is pushed. **The owner allows pushing there.** The existing workflow started **no run** after the push (`gh run list` is empty, Actions enabled). H1 finds out why and gets a green run.
- Plan 5 (`2026-11-30-plan-05-schedule.md`): format, lanes, the lighter gate, and its "Contracts for later plans → Plan 8" (re-measure on production hardware, rate-limit `schedule/change` at 10/s per user, the audit viewer filters `source = schedule`).
- Plan 4 §"Contracts for later plans → Plan 8": the audit viewer shows `on_behalf`; the render service's limits are revisited under production load. Burn-in and priced changes are not in this plan (Q3, and D19).
- `deploy/backup/README.md` (the runbook this plan extends), `README.md` §"Known limits" and its **launch blockers**.

**Plan sequence:** 1 Foundation · 2 Projects and plans · 3 Media · 3B Client decisions · 4 Review · 5 Schedule and My work · 6 Client home (parallel) · 7 Notifications (parallel) · **8 Hardening, audit and launch** (parallel).

---

## How we work (owner-approved; binding for every slice)

- **Vertical slices.** One agent builds one slice end to end on its lane and commits on a slice branch. The orchestrator merges slices into `plan-08-hardening` in the order of the merge table.
- **Model per slice.** **Sonnet by default; Opus for the security-critical slices** (H3 export, H4 abuse limits, H5 personal data and media deletion, H6 security hardening). Each slice heading names its model.
- **Tests first.** For each step, write the failing test, run it and see it fail, implement, then see it pass.
  - Agents run **their own modules only**: `cargo test -p <crate> --test it <module>::`, `cargo test -p domain <module>`, `npx vitest run <path>`, the slice's script self-tests, and `cargo clippy` on the touched crates.
  - Agents **write** Playwright specs but **do not run the browser suite**; G1 runs it once.
  - Never `git stash`. Save work as a WIP commit or a patch file.
- **One verification pass (G1)** after all slices merge: the whole workspace, the full Playwright suite, the compose checks, a stack-level deploy rehearsal and a restore drill.
- **The gate (G2):** 3 reviewers (security, correctness, ops/product) and 1 QA tester, in parallel. Then **one fix round (G3)**: Opus for backend and security findings, Sonnet for web, docs and scripts. Schema fixes go in **0031**.
- **Parallel with Plans 6 and 7.** At most **3 heavy agents across all three plans** at once. Plan 8's lanes and ports never collide with theirs (Task 0).

## What earlier plans bind (do not re-decide)

- **Capabilities:** checked only through `domain::can`. Anything inaccessible is the identical 404. Preview-as writes are `403 preview_read_only`. New refusals are `422 {"error": code}` (or `429 rate_limited`), each with a sentence in `web/src/lib/admin/errors.ts`.
- **Append-only records:** `app.on_behalf_records` and `app.project_history` refuse UPDATE and DELETE for every role but `xp_migrator` (`app.guard_append_only`, 0021). `app.audit_events` grants `xp_app` SELECT and INSERT only. Audit entries are written in the same transaction as the change (`db::audit::record`). Audit `data` never holds secrets, codes or tokens. Since Plan 3B it holds `data.on_behalf = {id, via, agreed_on, note}`.
- **History audiences:** a client never gets `actor`, `on_behalf.recorded_by` or studio ids. Studio users get studio names only with `people.view_artist_names` (`routes::history::StudioNames`).
- **The backstop:** `app.guard_client_decision()` is on plans, date changes, rounds, approvals and approval requests (0021, 0022, 0023).
- **Roles:** the database owner role is named `xp_migrator`. `xp_app` is non-owner with forced RLS. `xp_worker` reads only through definer functions. The running API never holds the owner password.
- **Ops already built** (Plan 1, review fixes, Plans 3 and 4). Plan 8 extends these and does not rebuild them:
  - `deploy/docker-compose.yml` with `${VAR:?}` guards, memory limits, log rotation (10 MB × 5), the isolated render network (gate S-1), health checks (`api healthcheck`, `web-healthcheck.mjs`, `pg_isready`), and the graceful-shutdown budget of 30 + 10 ≤ 45 s.
  - The Caddyfile: TLS for `$APP_HOST`, HSTS, nosniff, a frame-deny CSP on `/api/*`, and logs filtered of cookies, auth headers and OAuth `code`/`state`.
  - `/api/health` (liveness) and `/api/health/ready` (db and storage).
  - `deploy/backup/{backup.sh, restore.sh, README.md}`: a nightly `pg_dump -Fc` to `BACKUP_S3_*` through rclone, `BACKUP_ALERT_URL` as a dead-man's switch, and a guarded restore with a safety dump.
  - `scripts/check-compose.ps1`, `scripts/secret-scan.ps1` (env-value scan), and `scripts/b2-bucket.ps1 -Show|-Apply` (30-day hidden-file lifecycle and the single `xperienz-app` CORS rule).
  - `.github/workflows/ci.yml` (jobs rust, migrations-upgrade, web, worker-media, images, publish).
  - Request logs carry the path only, never the query.
- **Tests:**
  - One integration binary per crate (`crates/{db,api}/tests/it/*.rs`, registered with `mod x;`). db tests run through `with_user` as `xp_app`. API tests use `tests/it/common`.
  - Playwright on the `chrome` channel, with specs importing `{ API, WEB } from './stack'`.
  - vitest for pure TypeScript.
  - `openapi.json` and `schema.d.ts` are only ever regenerated (`npm run gen:api`).

## Decisions made while planning (ledger them as rulings; each says what changes if it is wrong)

Decisions tagged **(Qn)** follow the recommendation of an open question until the owner answers.

- **D1 Audit project column.** 0030 adds `audit_events.project_id uuid null` and a `before insert` trigger, `app.audit_derive_project()` (security definer).
  - It sets `project_id` from `data->>'project_id'`, or `data->>'project'`, when that is a uuid.
  - Otherwise it uses the target, through a fixed map of `target_type` to table: `project` → itself; and `milestone`, `task`, `version`, `file`, `slot`, `date_change_request`, `plan_snapshot`, `round`, `approval`, `approval_request`, `comment`, `delay_flag`, `studio_note`, `on_behalf_record`, `project_member` → their `project_id`.
  - Unknown types stay null (studio-level).
  - The migration backfills existing rows the same way.
  - A source-scan test (`audit_target_types_are_mapped`) greps `crates/**/*.rs` for `target_type: "…"` literals and fails on any type that is in neither the map nor the studio-level list (`user`, `role`, `invitation`, `company`, `calendar`, `template`, `job`, `preview`, `studio`, `privacy_request`, `ops_alert`). This catches new types from Plans 6 and 7 at merge.
  - *If wrong:* the call sites pass the project explicitly, which touches every `AuditEntry`. Not now.
- **D2 Audit viewer scope.**
  - Gating: `audit.view` (studio-global; Admin only by default). The entire log is studio-only, as RLS already requires.
  - Filters: date range (IST days), actor, project, action group (Plans, Dates, Review, Files, People and roles, Preview, Notifications, Privacy, Ops, Schedule), **Recorded for the client** (`data ? 'on_behalf'`), and source (`data->>'source'`, for example `schedule`, `my_work`).
  - Pages of 50 rows by keyset `(at, id)`; at most 1 year per query (`bad_range`).
  - Studio names are always shown: `audit.view` is Admin-class.
  - Each row shows: when (IST), who (or "System"), the preview flag ("Admin X previewing as Y"), the action label, the target with a link where one exists, and, for on-behalf rows, **recorded by, via, agreed on, and the note** (Plan 3B note requirement).
  - Raw `data` is behind a "Details" disclosure, as pretty JSON with `note` fields shown as text.
- **D3 Who exports decision history (Q4).** A new capability, `history.export`:
  - group "Client decisions", label "Export a project's decision history";
  - `StudioOnly`, not mutating, project-scoped;
  - Lead gets it automatically through `AllStudioExcept`; Admin through `AllStudio`;
  - 0030 grants it to **existing** built-in Lead and Admin roles (the Plan 3B D2 lesson);
  - the catalogue grows from 44 to 45 rows.
  - *If wrong (for example, artists too):* add the cap to `ARTIST_CAPS` and the grant.
- **D4 What the export contains.** Every `project_history` row of the project (all pages, up to 5,000; beyond that `422 history_too_large`), oldest first, as the studio reads them. Columns:
  - Date (IST), Time (IST);
  - Decision (the history line from `web/src/lib/project/history.ts`'s wording, ported to Rust as `domain::history_text::line`);
  - Item (plan update N, milestone, version, round);
  - **Decided by**: the client person's name, or "Recorded by the studio";
  - **How**: "In the portal", or "Recorded for the client: agreed on a call" (`via_phrase`);
  - Agreed on;
  - Recorded by (a studio name with `people.view_artist_names`, otherwise "Studio");
  - Recorded at;
  - Note.
  - A **header block** has the project code and name, the client company, "Exported by {name} on {date time IST}", the entry count, and a **SHA-256 fingerprint** of the canonical CSV bytes. That lets a later copy be checked against the audit entry, which stores the fingerprint.
  - It never contains internal milestone dates, comments or artist names beyond the recorder (as permitted).
- **D5 CSV safety.** UTF-8 with a BOM (Excel), RFC 4180 quoting, CRLF line ends. Cells starting with `=`, `+`, `-`, `@`, TAB or CR get a leading `'` (formula injection). The file name is `{code}-decision-history-{YYYYMMDD}.csv`, ASCII only, from the project code.
- **D6 PDF through the render service.**
  - The API (under the caller's RLS context and capability) renders the same rows into a self-contained HTML document:
    - inline CSS, no scripts, no external URLs;
    - every value HTML-escaped by one function, `export::html_escape`;
    - a print layout of A4, repeated table headers, and "Page n of m".
  - It stores the HTML at `exports/{studio}/{export_id}/source.html` and inserts `app.decision_exports` (status `queued`, requester, project, format, fingerprint, `expires_at = now + 24 h`) and a job `decision_export_pdf {export_id}` in the same transaction.
  - `worker-general` then:
    1. fetches the HTML;
    2. copies it to the render scratch;
    3. calls the render service's new `POST /pdf {html_path}` (same token, same path rules; the page opened with `javaScriptEnabled: false` and every network request aborted);
    4. uploads `export.pdf`;
    5. deletes `source.html`;
    6. marks the export ready through `app.worker_export_done(export_id, bytes)`.
  - The web polls `GET /api/exports/{id}` every 2 s for up to 2 minutes and then offers the download: a signed URL, 5 minutes, `Content-Disposition: attachment`.
  - The maintenance job deletes expired export objects and rows after 24 h.
  - *If wrong (for example, a PDF crate in the API instead):* only `export::pdf` changes; the row builder, the HTML and the CSV stay.
- **D7 Record limits (abuse).**
  - Per recorder, across projects: **30 recordings per rolling hour**; beyond that `429 rate_limited` ("You've recorded many client decisions in a short time. Wait a little, or ask an Admin if this is a catch-up of an older project.").
  - Counted from `app.on_behalf_records.recorded_by/recorded_at` (0030 adds an index), in a short read-only transaction **before** the handler runs.
  - The layer matches every `POST` whose path contains `/record` (`record-confirmation`, `record-decision`, `date-changes/record`, `record-feedback`, `record-approval`, and anything later).
  - Preview sessions are refused by the existing guard before counting.
  - A small overshoot under concurrency (two requests passing at count 29) is accepted and documented: the limit is a brake, the alert is the signal.
  - *If wrong (numbers):* two constants, `RECORD_LIMIT_PER_HOUR` and `RECORD_LIMIT_WINDOW`.
- **D8 Other limits.**
  - `POST …/schedule/change`: an in-memory token bucket of 10 per second (burst 20) per user (Plan 5 contract), answering `429 rate_limited`.
  - Exports: 20 per user per hour, CSV and PDF together, counted from audit `history.exported`.
  - Person data exports and erasures: 10 per Admin per hour.
  - One in-process limiter module, `abuse.rs`. The API runs as one process, so in-memory is correct; a restart resets the buckets, which is accepted.
- **D9 Burst alert.** The watchdog calls `app.ops_record_bursts(p_window interval, p_threshold int)` every minute. It returns recorders with **≥ 10 recordings within 15 minutes** not yet alerted for that window, with name, count, first and last instants, and project codes.
  - The alert reads: "Lena recorded 12 client decisions in 15 minutes (LUM, NOV). Check them in the audit log: {link to /admin/audit?recorded=1&actor=…&from=…}".
  - It never includes notes.
  - Dedupe: one alert per recorder per hour (`app.ops_alerts.dedupe_key`).
- **D10 The correction path (documented, no new primitive).** Records are immutable. A wrong recording is corrected by a **new recorded decision** whose note begins "Correction of the record of {date}: …". By kind:
  - a wrongly recorded **date change** → record or ask a new date change back;
  - a wrongly recorded **plan confirmation** → edit the plan and send it again (a new confirmation is needed);
  - a wrongly recorded **round or approval** → **Reopen** the review with a reason (Plan 4), then record or wait for the real answer;
  - a wrongly **recorded note** → nothing edits it, except a privacy redaction (D12), which is for personal data only, never for a dispute.
  - Written in `docs/operations/correcting-recorded-decisions.md`, linked from the audit viewer's on-behalf rows ("Recorded by mistake? How to correct it") and from the launch checklist.
- **D11 Personal-data export.** `GET /api/admin/people/{id}/data-export` (`users.manage`) returns `application/json` as an attachment. Sections:
  - `profile` (name, email, phone, side, status, created);
  - `studio_membership`;
  - `project_memberships` (project code and name, role, dates);
  - `invitations`;
  - `sessions` (count, last seen; never tokens);
  - `comments_authored` (project, version number, created, body);
  - `decisions_in_portal` (their history rows);
  - `notes_mentioning` (on-behalf notes on their projects containing their display name, email or phone, case-insensitive, each with record id, project and date: **candidates for the Admin to review**, D12);
  - `audit_as_actor` (action, at, target type; no `data`);
  - `downloads` (file, at);
  - and the sections registered by later plans (`privacy::SECTIONS`, contract C7-3).
  - Audited as `privacy.exported` with section counts, no content.
- **D12 Erasure is anonymisation (Q2).** `POST /api/admin/people/{id}/erase` (`users.manage`), body `{confirm_name, reason, redact_notes: [on_behalf_id]}`.
  - Refused for self (`cannot_erase_self`), for the last Admin (`last_admin`), and while `confirm_name` ≠ the display name (`confirm_mismatch`).
  - In one transaction:
    1. deactivate (the existing path: sessions end, live access stops);
    2. `display_name` → "Former client member" / "Former studio member";
    3. `email` and `phone` → null, `google_sub` → null;
    4. delete the person's OTP challenges, OTP send log rows (by identifier), invitations addressed to them, and sessions;
    5. through `app.privacy_erase_user(user, at)` (owner-owned definer): `project_history.facts.actor_name` → the anonymous name; audit `data` values equal to their email or phone (keys `email`, `phone`, `identifier`, `to`) → `"[erased]"`;
    6. through `app.privacy_redact_note(record, at, label)` for each chosen record: the note becomes `"[Removed at the person's request on 2 Dec 2026]"` in `on_behalf_records.note`, in every `audit_events.data.on_behalf.note` with that record id, and in any history `facts` copy;
    7. Plan 7's `forget_person` hook (C7-3);
    8. insert `app.privacy_requests` (kind `erasure`, user id, at, by, reason, redacted record ids; **no names or contacts**);
    9. audit `privacy.erased` / `privacy.note_redacted` (ids only).
  - Their comments, decisions and history stay, shown under the anonymous name.
  - **Backups** still hold the old values until they age out (30 days); this is stated in the confirmation dialog and the runbook.
  - `restore.sh` and the drill run `select app.privacy_reapply()` after every restore, which replays every recorded erasure and redaction idempotently.
  - *If wrong (delete instead):* comments and decisions would need cascading deletes, which breaks the history's honesty. That is a product decision (Q2).
- **D13 Redaction is the only hole in append-only, and it is narrow.**
  - `app.privacy_redact_note` and `app.privacy_erase_user` are `security definer`, owned by `xp_migrator`, `set search_path = app, pg_temp`, and executable by `xp_app` only.
  - Each re-checks inside that the caller's context is a studio user holding `users.manage`, through a new definer `app.current_user_has_studio_cap(text)`. A client context or an artist gets `insufficient_privilege`.
  - They change **only** the `note` column (to the fixed redaction text pattern) and the listed JSON paths, nothing else. The append-only trigger passes because `current_user` inside is the owner.
  - Tests prove that every other update is still refused.
- **D14 Logs hold no personal data.**
  - **Postgres:** `log_error_verbosity = terse` (no DETAIL line, so no "Failing row contains (…note…)"), `log_min_error_statement = panic` (no statement text), `log_statement = none`, set through `command:` args in compose. A test runs a failing record insert and asserts the Postgres log of the test container has no note text.
  - **API:** a tracing-capture test (`no_note_or_body_in_logs`) drives a recorded decision with a sentinel note, a refusal, and a 500 forced through a fault-injection test endpoint, and asserts the sentinel never appears in the captured output.
  - **Caddy:** bodies are never logged (already), and URIs carry no notes.
  - **Jobs:** the PDF job payload carries only the export id (D6).
- **D15 Admin deletes an archived project's media (owner answer: retention).**
  - `POST /api/admin/projects/{id}/media/delete` (`settings.manage`), body `{confirm_code}`. Only for **archived** projects (`project_not_archived`).
  - It soft-deletes every file of the project (originals, renditions, finals, briefs) through the existing soft-delete path. The app's own 30-day delay before object deletion, plus B2's 30 days of hidden versions, give about 60 days to recover.
  - `POST …/media/restore` undoes it while no object of the batch has been queued for purge (`too_late_to_restore` after).
  - Both are audited (`project.media_deleted` {files, bytes}, `project.media_restored`) and appear on the project's settings for Admins ("Media deleted on 2 Dec by Asha · Restore until 1 Jan").
  - Everything else of the project (history, comments' text, decisions) stays.
- **D16 Alerts.** `AlertKind`, with its trigger and repeat rule:
  - **SiteDown:** 2 consecutive failed checks 60 s apart of `api:8080/api/health/ready` or `web:3000/healthz`; repeats every 30 min while down.
  - **SiteRecovered:** after SiteDown.
  - **DiskLow:** Docker disk or worker scratch free < 15 % or < 10 GiB; daily while true.
  - **DiskCritical:** < 5 %; hourly.
  - **BackupFailed:** the last nightly dump or base backup reported failure.
  - **BackupMissing:** no successful dump in 26 h, no base backup in 26 h, or WAL archiving failing (`pg_stat_archiver.last_failed_time > last_archived_time`, or no archive in 30 min).
  - **RecordBurst:** D9.
  - **JobsDead:** new dead jobs; once a day.
  - **TlsExpiring:** the certificate served for `APP_HOST` expires in < 14 days; daily.
  - Recipients: **every active studio user holding the built-in Admin role** (`app.ops_alert_recipients()`), plus `ALERT_EMAIL_TO` (comma-separated, used too when the database is down; the last good recipient list is cached in memory).
  - Channels: email always; WhatsApp to recipients with a phone **and** WhatsApp allowed (C7-1; before Plan 7, only numbers listed in `ALERT_WHATSAPP_TO`). WhatsApp uses the template `xp_ops_alert` (two body parameters: title, detail), with email fallback on failure.
  - **Quiet hours and mutes do not apply (Q1).**
  - Alerts never carry agreement notes, comment text or client names: only counts, codes, recorder names (studio) and links.
- **D17 No metrics stack in the first release.** JSON logs with rotation, the watchdog, the optional external uptime check and a healthchecks-style heartbeat cover one VPS. Spec §10's Prometheus/Grafana/Loki/GlitchTip is a proposal, not a decision. *If wrong:* add a `monitoring` compose profile later; nothing here blocks it.
- **D18 Near-zero-downtime deploy.**
  - Caddy's `reverse_proxy` gets `lb_try_duration 30s` and `lb_try_interval 250ms`. A request arriving while `api` or `web` restarts waits for the new container instead of getting a 502; requests that never reached the upstream are retried, so POSTs are safe.
  - `release.sh` replaces `api`, then `web`, one at a time, each after the previous is healthy.
  - In-flight requests finish within the existing stop grace.
  - Migrations run before (`run --rm migrate`) and follow the expand–contract rule, so the old image works on the new schema and **rollback never needs a restore** unless a release note says so.
  - "ish" because WebSocket and streamed responses in flight are cut (Plan 7's live channels reconnect by design).
- **D19 Priced changes and burn-in are not built.** Owner: no pricing in the first release. Plan 8 only makes sure a future priced request table is covered (H6 `every_decision_table_has_the_backstop` enumerates tables with an `on_behalf_id` column). Burn-in watermarks wait for Q3.
- **D20 Backups.**
  - **WAL-G continuous archiving** (`archive_timeout = 300 s`, so at most about 5 minutes lost).
  - A **nightly base backup** (02:15 IST), retaining **30 days** of full backups and their WAL.
  - Encryption with `WALG_LIBSODIUM_KEY` (the owner keeps it; losing it makes the backups unreadable).
  - Stored under `BACKUP_S3_BUCKET/wal-g/`.
  - The nightly **`pg_dump` stays** as an independent logical copy.
  - Both report their outcome to `app.ops_backup_runs` through `app.ops_record_backup(kind, ok, bytes, detail)`, called with `psql` inside the postgres container; the watchdog alerts from it.
  - `BACKUP_ALERT_URL` stays optional.
- **D21 Lanes.** H (port 5581, `E2E_PORT_OFFSET` 1400), I (5582, 1600), J (5583, 1800). Task 0 confirms that Plans 6 and 7 picked different ports and offsets, and moves Plan 8's lanes up if not.

## Global Constraints (in addition to Plans 1–5, which all still hold)

- **Migrations:** 0030 only (each slice appends its section); 0031 after the gate. Nothing in 0030 references objects created by 0026–0029.
- **Per-audience:**
  - Every Plan 8 route is **studio-only** (admin routes need their capability; export routes need `history.export`). A client gets the identical 404.
  - Exports, alerts and logs never carry data the caller could not read in the app.
- **Personal data:** no agreement note, comment body, email or phone in any log line, job payload, alert or audit `data` added by Plan 8. The person export and erasure are the only Plan 8 paths that read contact data.
- **Secrets:** never printed by scripts, never in CI logs, never committed. New `.env` keys:
  - `ACME_EMAIL`, `ACME_CA`;
  - `ALERT_EMAIL_TO`, `ALERT_WHATSAPP_TO`, `WHATSAPP_ALERT_TEMPLATE` (default `xp_ops_alert`);
  - `WATCHDOG_DB_PASSWORD`, `WATCHDOG_HEARTBEAT_URL`, `WATCHDOG_PUBLIC_CHECK`;
  - `WALG_LIBSODIUM_KEY`;
  - `XP_REGISTRY`, `XP_IMAGE_TAG`.
  - Each has a comment in `deploy/.env.example`. The required ones are guarded `${VAR:?}`, and `check-compose.ps1` is extended to match.
- **Domain:** only `APP_HOST` names the public host. Nothing in code, Caddyfile or scripts hard-codes a domain. `example.com` is used only in tests.
- **Wording:**
  - "Recorded for the client" (never "override" or "proxy").
  - "Former client member" / "Former studio member".
  - Alerts are plain sentences in this form: "{what} · {since when} · {what to do or the link}".
- **Pushes:** only to `origin` (`viplavXpz/project-management`), only on slice or plan branches. `main` changes only by the orchestrator's merge after the gate. Never force-push `main`.
- **Test registration** as in Plan 5: `mod` lines; the contract regenerated, never hand-merged.

## Review Focus (what the gate's reviewers must try to break)

1. **Redaction as a way around immutability.** Try to call `app.privacy_redact_note` or `app.privacy_erase_user` as a client context, as an artist, with preview, with a forged record id from another studio or project, with a different replacement text, and to change any other column through them. Try an `UPDATE` of `on_behalf_records`/`project_history`/`audit_events` directly as `xp_app`.
   - Expected: only an Admin-class studio user changes only the note or the listed JSON values, to the fixed text; everything else is refused.
   - Tests: H5 `redaction_is_admin_only_and_note_only`, `append_only_still_refused_for_everything_else`; H6 `audit_is_append_only_for_the_app`.
2. **Exports that leak or lie.** A client, an artist, an Assigned-scope Lead on another project, or a forged export id requests a CSV/PDF/export status. A note containing `</td><script>`, `=HYPERLINK(…)` or a newline. Studio names appear without `people.view_artist_names`.
   - Expected: 404; escaped HTML; neutralised formulas; "Studio" instead of names; the fingerprint matches the CSV.
   - Tests: H3 `export_is_studio_and_capability_only`, `csv_neutralises_formulas_and_quotes`, `pdf_html_escapes_every_value`, `names_follow_view_artist_names`, `fingerprint_matches_csv`.
3. **Rate limit gaps.** A record route not matched (including ones Plans 6 and 7 add); counting across projects; a preview; requests racing; the 429 arriving after a write.
   - Expected: every `/record` POST is limited before any write; preview is 403 first.
   - Tests: H4 `every_record_route_is_limited` (OpenAPI enumeration), `limit_counts_across_projects`, `limited_request_writes_nothing`.
4. **Alerts that never arrive, or a storm.** The database is down (recipients cached, `ALERT_EMAIL_TO`); Plan 7 is not merged (direct sink); WhatsApp fails (email fallback); the same disk-low condition every minute (dedupe); an alert carrying a note.
   - Tests: H7 `alerts_reach_fallback_when_db_down`, `dedupe_one_per_window`, `whatsapp_failure_falls_back_to_email`, `alert_text_has_no_notes`.
5. **Deploy and backup paths that silently fail.** A migrate failure during `release.sh` (the old API must keep serving); rollback to the previous tag; WAL archiving broken without notice; a restore drill pointing at the live project; Postgres or Garage ports published on the VPS; Docker bypassing ufw.
   - Tests: H8 `release_stops_on_failed_migrate` (script self-test with a fake compose), `drill_refuses_live_project_name`; H7 `archiver_failure_alerts`; `check-compose` `only_caddy_publishes_ports`; G1 rehearsal.
6. **Audit viewer truth and cost.** `project_id` derivation for every target type; the "Recorded for the client" filter; keyset pagination stable under inserts; a year of rows in budget; an artist or client gets 404.
   - Tests: H2 `audit_target_types_are_mapped`, `derive_project_for_each_target`, `recorded_filter_matches_on_behalf_rows`, `audit_is_admin_only`, `pagination_is_stable`, `year_query_within_budget`.
7. **Personal data in logs and payloads.** Postgres DETAIL lines, API error logs, job payloads, Caddy logs, the watchdog's own logs.
   - Tests: H5 `no_note_or_body_in_logs`, `postgres_logs_no_row_values`; H3 `pdf_job_payload_is_id_only`.

---

## File structure

```
crates/db/migrations/0030_hardening.sql             # H2 audit project_id + indexes · H3 decision_exports + history.export grant
                                                    # · H4 on_behalf recorder index + ops_record_bursts · H5 privacy tables/functions
                                                    # · H6 auth purge support · H7 xp_ops role grants, ops tables/functions · H8 ops_backup_runs
crates/domain/src/{capability.rs (one row), can.rs (count)}          # H3
crates/domain/src/history_text.rs                   # H3 history line wording (port of web history.ts)
crates/db/src/audit_read.rs                         # H2 query + filters
crates/db/src/exports.rs                            # H3 decision_exports rows
crates/db/src/privacy.rs                            # H5 export sections, erase, redact, SECTIONS registry
crates/db/src/ops.rs                                # H7 recipients, alerts, bursts (H4 fn), backups (H8), samples
crates/db/src/auth_hygiene.rs                       # H6 purges, failure cap
crates/db/tests/it/{audit_read.rs, exports.rs, record_limit.rs, privacy.rs, media_delete.rs, security_checklist.rs,
                    auth_hygiene.rs, ops.rs}
crates/api/src/routes/{audit.rs, exports.rs, privacy.rs, project_media_admin.rs}   # H2, H3, H5, H5
crates/api/src/export/{mod.rs, csv.rs, html.rs}     # H3 rows → CSV / HTML
crates/api/src/abuse.rs                             # H4 record limit layer, token bucket
crates/api/src/security.rs                          # H6 Origin/Sec-Fetch-Site check, no-store default
crates/api/src/bin/watchdog.rs + crates/api/src/watchdog/{mod.rs, checks.rs, sink.rs}  # H7
crates/api/tests/it/{audit.rs, exports.rs, record_limit.rs, privacy.rs, media_delete.rs, security.rs, auth_hygiene.rs,
                     watchdog.rs, logs.rs}
crates/providers/src/ops_alert.rs                   # H7 AlertSink trait + DirectSink (contract C7-1)
crates/worker/src/pipelines/export_pdf.rs           # H3 · crates/worker/src/maintenance.rs (export expiry, H3; auth purges, H6; disk report, H7)
deploy/render/render.mjs                            # H3 POST /pdf
deploy/postgres.Dockerfile, deploy/postgres/{postgresql.conf.d/hardening.conf, walg-env.sh}   # H5 log settings · H8 WAL-G
deploy/docker-compose.yml, deploy/.env.example, deploy/Caddyfile                               # H7 watchdog · H8 images/WAL-G/Caddy
deploy/initdb-prod/01-roles.sh, deploy/roles/add-ops-role.sql                                  # H7
deploy/vps/{provision.sh, daemon.json, unattended-upgrades.conf, README.md}                    # H8
deploy/{release.sh, rollback.sh}, deploy/tests/{release-selftest.sh, fake-compose.sh}          # H8
deploy/backup/{basebackup.sh, drill.sh, drill-checks.sql, docker-compose.drill.yml}            # H8 (+ backup.sh/restore.sh edits)
deploy/backup/README.md                              # H5 erasure/backups · H8 WAL-G, drills, release
scripts/{check-compose.ps1, secret-scan.ps1, b2-bucket.ps1}                                    # H1 patterns · H7/H8 compose rules · H8 -Check/-Unhide
.github/workflows/ci.yml, .github/workflows/nightly.yml, .secret-scan-allow                    # H1
docs/operations/{launch-checklist.md, correcting-recorded-decisions.md, personal-data.md, alerts.md, deploy.md}   # H4, H5, H7, H8, H9
web/src/lib/audit/{types.ts, labels.ts, labels.test.ts, filters.ts, filters.test.ts, AuditTable.svelte, AuditRow.svelte}  # H2
web/src/routes/(app)/admin/audit/{+page.server.ts, +page.svelte}                                # H2
web/src/lib/export/{poll.ts, poll.test.ts, ExportButtons.svelte}                                # H3
web/src/routes/(app)/projects/[id]/history/{+page.server.ts, +page.svelte}                     # H3 studio "Decision history" page
web/src/lib/admin/{PersonData.svelte, EraseDialog.svelte}, web/src/routes/(app)/admin/people/[id]/data/+page.svelte   # H5
web/src/lib/admin/ProjectMedia.svelte                                                           # H5
web/src/routes/(app)/admin/system/{+page.server.ts, +page.svelte}                              # H7 System health
web/src/lib/admin/{access.ts, errors.ts}, web/src/routes/(app)/admin/+layout.svelte             # shared, append-only
web/src/lib/project/StudioProject.svelte            # H3: one link "Decision history" (shared with Plan 6)
web/tests/e2e/{admin-audit, history-export, privacy, project-media-admin, admin-system}.spec.ts
```

## Slices, models and merge order

| Slice | What (end to end) | Model | Lane | Depends on |
|---|---|---|---|---|
| **H1** | **CI on GitHub Actions:** find why no run started, fix, green run on GitHub; RENDER_SECRET compose-check bug; pinned action SHAs; PR subset (`@ci`) and nightly full suite; pattern secret scan; actionlint and shellcheck; image build and GHCR publish split | **Sonnet** | H | Task 0 |
| **H2** | **Audit viewer:** 0030 `project_id` derivation and indexes; `GET /api/admin/audit`; `/admin/audit` with "Recorded for the client" and source filters; action labels | **Sonnet** | I | Task 0 |
| **H3** | **Decision-history export:** `history.export`; CSV; PDF through the render service; export rows, polling, expiry; studio "Decision history" page | **Opus** | H | H1 merged |
| **H4** | **Abuse limits:** the record limit layer, the schedule token bucket, export and privacy limits; `ops_record_bursts`; the correction-path document and links | **Opus** | I | H2 merged |
| **H5** | **Personal data and media retention:** person export, erasure, note redaction, re-apply after restore; Postgres and API log hygiene; Admin deletes and restores an archived project's media | **Opus** | J | Task 0 |
| **H6** | **Security hardening:** the checklist as tests (backstop on every decision table, append-only, residual re-assessment); the README launch blockers (OTP limiter on all outcomes, purges, daily failure cap); Origin/Sec-Fetch-Site; `no-store`; `__Host-` cookie; Google domain/iat; NUL → 422 | **Opus** | J | H5 merged |
| **H7** | **Monitoring and alerts:** `watchdog` binary and service, `xp_ops` role, ops tables, `AlertSink` + `DirectSink`, all D16 checks, heartbeat and external uptime option, Admin "System" page | **Sonnet** | H | H3, H4 merged |
| **H8** | **VPS deploy and backups:** provision script, Caddy ACME/lb_try, image tags, release and rollback, WAL-G image and base backups, PITR restore, drill with un-hiding a final, `b2-bucket.ps1 -Check/-Unhide`, backup outcomes to ops | **Sonnet** | I | H7 merged |
| **H9** | **Launch checklist and runbooks:** `docs/operations/*`, README known limits updated, spec §10 amendment text | **Sonnet** | J | H8 merged |

Merge order into `plan-08-hardening`: **H1 → (H2 ∥ H3 ∥ H5) → H4 → H6 → H7 → H8 → H9 → gate (G1–G4)**.

| Lane | Worktree | Test DB (`scripts/test-db.ps1 -Port`) | `E2E_PORT_OFFSET` | `E2E_DB_PORT` |
|---|---|---|---|---|
| H | `../xp-lane-h` | 5581 | 1400 | 5581 |
| I | `../xp-lane-i` | 5582 | 1600 | 5582 |
| J | `../xp-lane-j` | 5583 | 1800 | 5583 |

Re-run `test-db.ps1` after pulling a 0030 section.

## Timeouts, limits and budgets

| Where | Value | On exceeding |
|---|---|---|
| Record endpoints | 30 per recorder per rolling hour | `429 rate_limited` |
| `schedule/change` | 10/s, burst 20, per user | `429 rate_limited` |
| History exports | 20 per user per hour | `429 rate_limited` |
| Person export / erase | 10 per Admin per hour | `429 rate_limited` |
| Export size | 5,000 history rows | `422 history_too_large` |
| PDF job | render 60 s; whole job 3 min; 2 retries | export `failed`; the page says "Couldn't make the PDF. Try again, or use CSV." |
| Export objects | 24 h | deleted by maintenance |
| Audit query | ≤ 366 days per query; 50 rows per page; `statement_timeout` 5 s | `422 bad_range` |
| Audit budget | a year of 200k rows: first page p95 ≤ 200 ms on the lane DB, with the `recorded` filter | ledger; over budget is a gate finding |
| Burst alert | ≥ 10 recordings in 15 min by one person | alert, one per hour per person |
| Watchdog loop | every 60 s; each check ≤ 5 s | the check counts as failed |
| Disk | low < 15 % or < 10 GiB; critical < 5 % | DiskLow / DiskCritical |
| Backups | dump and base backup ≤ 26 h old; WAL archived ≤ 30 min | BackupMissing |
| TLS | ≥ 14 days left | TlsExpiring |
| OTP code requests (H6) | every outcome counts: 3 per identifier per 15 min, 60 per IP (per /64 for IPv6) per hour | normal `202`, nothing sent |
| OTP failed guesses (H6) | 20 per identifier per 24 h across codes | `422 too_many_attempts` ("Too many wrong codes today. Try again tomorrow or ask the studio.") |
| Purge (H6) | expired `otp_challenges` after 24 h; `otp_send_log` after 48 h; ended `sessions` after 30 days; `invite_throttle_log` after 7 days | — |
| CI PR run | ≤ 20 min wall clock | ledger; trim the `@ci` subset |
| Release (D18) | no 5xx at the edge during `release.sh` under 5 req/s | G1 finding |
| RPO / RTO | ≤ 5 min (WAL) / ≤ 60 min (drill measured) | G1 finding |

---

### Task 0: Preconditions, branch, lanes, coordination (orchestrator; no agent)

**Files:** ledger only: `.superpowers/sdd/plan-08-hardening/{progress.md, agent-brief.md}`.

- [ ] **Step 1:** Confirm `main` holds Plans 1–5 (highest migration `0025_schedule_fixes.sql`). Read the current Plan 6 and Plan 7 plan documents, if written, and record:
  - their lanes, ports and E2E offsets (move Plan 8's lanes if they collide, D21);
  - whether Plan 7 claims the auth purges or the OTP launch blockers (if it does, H6 drops those steps and ledgers it);
  - Plan 7's names for the C7-1/C7-3 hooks;
  - any capability rows Plans 6 and 7 add (for the `CATALOGUE_ROWS` merge rule).
- [ ] **Step 2:** Create `plan-08-hardening` from `main`, and lanes H, I and J (`git worktree add ../xp-lane-h -b p8-lane-h plan-08-hardening`, and the same for I and J). Copy `deploy/.env` and `.env` into each.
  - Write `agent-brief.md`: Plan 5's brief, plus Plan 8's lanes, ports, migration numbers, the "How we work" rules, the shared-file rules, the push rules, and the owner's answers to the open questions.
- [ ] **Step 3: Minor-items check.** For each item in "Deferred minors: decided here" (end of plan), check `main` and mark it **open** or **already fixed** in the ledger. Slices skip already-fixed items.
- [ ] **Step 4:** Ask the owner the open questions **before H3/H5/H7 start** (H1 and H2 need no answer). Ledger the answers as binding.

### H1: CI on GitHub Actions (Sonnet, lane H)

**Files:**
- Modify: `.github/workflows/ci.yml`; `scripts/secret-scan.ps1` (`-Patterns` mode); `web/playwright.config.ts` (grep `@ci` when `E2E_SUBSET=ci`); tag about 25 existing tests with `@ci` in their titles (no logic change).
- Create: `.github/workflows/nightly.yml`, `.secret-scan-allow`, `scripts/ci-secret-scan.ps1` (a wrapper), and `.github/actionlint.yaml` (if config is needed).

**Interfaces:**
- `secret-scan.ps1 -Patterns -Paths <…> [-Allow .secret-scan-allow]`:
  - Reports `CONTAINS A SECRET (<pattern name>)  <path>[:line]` and never prints the match.
  - Patterns: `aws_access_key_id` (`AKIA[0-9A-Z]{16}`), `aws_secret` (40-char base64 after `aws_secret_access_key\s*[=:]`), `b2_key_id` (`\b00[0-9a-f]{23}\b`), `b2_app_key` (`\bK00[0-9A-Za-z+/]{28}\b`), `meta_token` (`\bEAA[A-Za-z0-9]{60,}`), `private_key` (`-----BEGIN [A-Z ]*PRIVATE KEY-----`), `healthchecks_url` (`hc-ping\.com/[0-9a-f-]{36}`), `github_token` (`gh[pousr]_[A-Za-z0-9]{36,}`), `slack` (`xox[abp]-`), `generic_assignment` (`(SECRET|PASSWORD|TOKEN)[A-Z_]*\s*=\s*['"]?[A-Za-z0-9+/=_-]{24,}` outside `*.example` and test fixtures).
  - The allow file holds `path:line` or `path` entries, each with a reason.
  - Exit 1 on a hit, 2 when it cannot run.
- Workflow shape:
  - triggers `push` (branches `main`, `plan-*`, `p8-*`), `pull_request`, `workflow_dispatch`;
  - `concurrency: ci-${{ github.ref }}`, cancel in progress except on `main`;
  - `permissions: contents: read` at the top;
  - jobs `lint` (actionlint, shellcheck on `deploy/**/*.sh scripts/*.sh`, the secret scan), `rust`, `migrations-upgrade`, `web` (PR: the `@ci` subset; `main` and nightly: full), `worker-media`, `images`, and `publish` (`main` only, `needs` everything).
- `nightly.yml`: cron at 21:30 UTC (03:00 IST), running the full Playwright suite, the media tests and `cargo audit` (`rustsec/audit-check` pinned SHA, report only) plus `npm audit --omit=dev --audit-level=high` (report only).

- [ ] **Step 1: Find why no run started.** Record each answer in the ledger:
  - `gh repo view viplavXpz/project-management --json visibility,defaultBranchRef`;
  - `gh workflow list -R …` (is `ci` registered?) and `gh api repos/viplavXpz/project-management/actions/workflows`;
  - `gh api repos/…/actions/permissions` and `…/actions/permissions/workflow` (`enabled`, `allowed_actions`: `local_only` or `selected` blocks `dtolnay/*`, `Swatinem/*`, `docker/*`);
  - `gh api repos/…/actions/runs?per_page=5` (zero runs, or runs hidden by a filter);
  - check that the pushed `main` commit contains `.github/workflows/ci.yml` (`git ls-tree origin/main .github/workflows/`);
  - validate the YAML: `docker run --rm -v "$PWD:/repo" -w /repo rhysd/actionlint:1.7.7 -color` (pinned tag; ask the user once before pulling an image if the harness requires), plus a plain YAML parse. Note: aliases (`*postgres`) are supported by GitHub since 2025, but merge keys (`<<:`) are not, and an invalid file is listed with an error rather than producing runs;
  - account-level billing and spending limits on private-repo minutes (`gh api /users/viplavXpz/settings/billing/actions` if allowed; otherwise ask the owner to look at Settings → Billing).
  - Expected: one named cause. Possible causes: the workflow is not registered (parse error), Actions are restricted to local actions, there are no minutes or a spending limit, or the push happened before Actions were enabled.
- [ ] **Step 2: Failing proof.** Add `workflow_dispatch:` and push the slice branch `p8-h1-ci` to `origin`. Then:
  - Run `gh workflow run ci --ref p8-h1-ci`.
  - Expected before the fix: the same failure as Step 1 (or no run).
  - Known real failure to expect once runs start: `images` → "Compose file is valid" lacks `RENDER_SECRET` (compose's `${RENDER_SECRET:?}` refuses).
- [ ] **Step 3: Fix the cause.**
  - A repo setting → ask the owner to change it, or change it with `gh api -X PUT` only after the owner's explicit OK in chat.
  - A YAML issue → fix the file.
  - Then fix the `RENDER_SECRET` placeholder, and replace the inline env list with a call to `scripts/check-compose.ps1`'s placeholders (one source).
- [ ] **Step 4: Reshape the workflow** (the interfaces above).
  - Pin every `uses:` to a full commit SHA, with the version as a comment (deferred O3-8).
  - `publish` needs `vars.REGISTRY` and pushes `${REGISTRY}/xperienz-{api,web,worker,render,postgres}:${sha}` plus `:main`. The render and postgres images are new in the list (O3-9: registry settings split into `vars.REGISTRY` and the secrets `REGISTRY_USERNAME`/`REGISTRY_PASSWORD`; GHCR uses `GITHUB_TOKEN`).
  - The `web` job's Playwright step sets `E2E_SUBSET=ci` on `pull_request` and on non-`main` pushes.
- [ ] **Step 5: Tests for the scan.** Extend `secret-scan.ps1 -SelfTest` with `patterns_find_each_kind_without_printing`, `allow_file_suppresses_listed_path`, `example_files_are_ignored`.
  - Run `pwsh -File scripts/secret-scan.ps1 -SelfTest`: FAIL, then implement, then PASS.
  - Run `pwsh -File scripts/ci-secret-scan.ps1` on the repo. Expected: clean, or only allow-listed fixtures.
- [ ] **Step 6: Green run.** Push `p8-h1-ci`.
  - Expected: every job green on GitHub.
  - Record the run URL and the wall-clock time of the PR shape (≤ 20 min target) in the ledger.
  - Run `nightly.yml` once with `gh workflow run nightly --ref p8-h1-ci` and record the result. Failures in the full suite that are environment-only (media needing Garage) are fixed in the workflow, not skipped.
- [ ] **Step 7: Commit** `ci: repair Actions start, pin actions, PR subset and nightly suite, pattern secret scan, lint`.

### H2: Audit viewer (Sonnet, lane I)

**Files:**
- Create:
  - the H2 section of `0030_hardening.sql`;
  - `crates/db/src/audit_read.rs`;
  - `crates/api/src/routes/audit.rs`;
  - `crates/{db,api}/tests/it/audit_read.rs` / `audit.rs`;
  - `web/src/lib/audit/*`;
  - `web/src/routes/(app)/admin/audit/*`;
  - `web/tests/e2e/admin-audit.spec.ts`.
- Modify (register only): the `lib.rs` and `routes/mod.rs` lines, `openapi.rs`, the test `main.rs` files, and `admin/access.ts` (`audit: studioCaps.includes('audit.view')`, after `jobs` in `firstAdminPage`). Also the admin `+layout.svelte` sub-nav link, the contract, and `errors.ts`.

**Interfaces:**
```sql
-- H2 (0030)
alter table app.audit_events add column project_id uuid null;
create function app.audit_derive_project() returns trigger language plpgsql security definer set search_path = app, pg_temp …;
create trigger audit_events_project before insert on app.audit_events for each row execute function app.audit_derive_project();
-- backfill: update … set project_id = app.audit_project_of(target_type, target_id, data)  (as owner; the table is append-only for xp_app only)
create index audit_events_project_at_idx on app.audit_events (studio_id, project_id, at desc, id desc) where project_id is not null;
create index audit_events_on_behalf_at_idx on app.audit_events (studio_id, at desc, id desc) where data ? 'on_behalf';
create index audit_events_actor_at_idx on app.audit_events (studio_id, actor_user_id, at desc, id desc);
```
```rust
// db/src/audit_read.rs
pub struct AuditFilter { pub from: NaiveDate, pub to: NaiveDate, pub actor: Option<UserId>, pub project: Option<ProjectId>,
    pub groups: Vec<ActionGroup>, pub recorded_only: bool, pub source: Option<String>, pub before: Option<(DateTime<Utc>, i64)> }
pub enum ActionGroup { Plans, Dates, Review, Files, People, Preview, Notifications, Privacy, Ops, Schedule, Other }
pub fn group_of(action: &str) -> ActionGroup;                      // prefix map, one place
pub struct AuditRow { pub id: i64, pub at: DateTime<Utc>, pub actor: Option<(UserId, String)>, pub preview_of: Option<(UserId, String)>,
    pub action: String, pub target_type: String, pub target_id: Option<Uuid>, pub project: Option<(ProjectId, String, String)>,
    pub on_behalf: Option<OnBehalfAudit>, pub data: serde_json::Value }
pub struct OnBehalfAudit { pub record: OnBehalfId, pub via: Channel, pub agreed_on: NaiveDate, pub note: String }
pub async fn page(conn: &mut PgConnection, f: &AuditFilter, limit: i64) -> Result<Vec<AuditRow>, sqlx::Error>;
```
```
GET /api/admin/audit?from&to&actor&project&group=…&recorded=1&source=…&before=<at>,<id>    audit.view
200 { rows: [AuditRowView], next?: "<at>,<id>" }     422 bad_range     404 (no audit.view, client)
```
- On the web, `/admin/audit`:
  - A filter bar: date fields, a person select (studio and client people, deactivated marked), a project select, group chips, a **"Recorded for the client"** toggle, and a source select. The URL holds the filters, so a link from an alert opens pre-filtered.
  - A table, or a card list below 900 px.
  - "Load more" with keyset pagination.
  - Labels from `labels.ts`. An unknown action shows its raw key: Plans 6 and 7 append their labels to the same file.
  - On-behalf rows show "Recorded for the client · on a call · agreed 2 Dec · by Lena" and the note in a quote block, with the link "Recorded by mistake? How to correct it" (to the doc from H4, added by H4).

- [ ] **Step 1: Failing tests.**
  - db `audit_read.rs`:
    - `derive_project_for_each_target` (one entry per mapped type);
    - `unknown_target_is_studio_level`;
    - `backfill_sets_project_for_existing_rows` (insert before the trigger as owner, run the backfill statement);
    - `recorded_filter_matches_on_behalf_rows`;
    - `filters_combine`;
    - `pagination_is_stable` (insert between pages);
    - `client_context_reads_nothing`;
    - `year_query_within_budget` (200k generated rows; assert < 1 s; ledger p95).
  - A source scan, `audit_target_types_are_mapped`.
  - api `audit.rs`:
    - `audit_is_admin_only` (Lead 404, artist 404, client 404, preview of an Admin reads, since preview is read-only);
    - `bad_range`;
    - `on_behalf_fields_present`;
    - `source_filter_schedule`.
  - vitest: `labels.test.ts` (every action key found in the crates has a label, or is explicitly raw), `filters.test.ts` (URL ↔ filter round trip).
- [ ] **Step 2: Run** `cargo test -p db --test it audit_read::`, `cargo test -p api --test it audit::`, `npx vitest run src/lib/audit`. Expected: FAIL.
- [ ] **Step 3: Implement** the migration section, the query (one SQL with optional predicates; `set local statement_timeout = '5s'`; joins to users and projects for names and codes) and the route.
- [ ] **Step 4: Implement** the web page and sub-nav link.
- [ ] **Step 5: Write** `admin-audit.spec.ts` (not run by the agent):
  - `admin_filters_recorded_for_client`;
  - `on_behalf_row_shows_note_and_recorder`;
  - `alert_link_opens_prefiltered`;
  - `lead_gets_not_found`;
  - `phone_cards_no_horizontal_scroll`.
- [ ] **Step 6: Run** the subsets, `npm run check`, clippy. Expected: PASS.
- [ ] **Step 7: Commit** `feat(audit): Admin audit viewer with project, source and recorded-for-the-client filters`.

### H3: Decision-history export, CSV and PDF (Opus, lane H)

**Files:**
- Create:
  - the H3 section of 0030;
  - `crates/domain/src/history_text.rs`;
  - `crates/db/src/exports.rs`;
  - `crates/api/src/export/{mod.rs, csv.rs, html.rs}`;
  - `crates/api/src/routes/exports.rs`;
  - `crates/worker/src/pipelines/export_pdf.rs`;
  - the tests `crates/{db,api}/tests/it/exports.rs`;
  - `web/src/lib/export/*`;
  - `web/src/routes/(app)/projects/[id]/history/*`;
  - `web/tests/e2e/history-export.spec.ts`.
- Modify:
  - `crates/domain/src/{capability.rs, can.rs}` (one row `HistoryExport`; 44 → 45; grep tests for `44`);
  - `deploy/render/render.mjs` (`POST /pdf`);
  - `crates/worker/src/{pipelines/mod.rs, maintenance.rs}` (job kind; expiry);
  - `web/src/lib/project/StudioProject.svelte` (one link, "Decision history →", to `/projects/{id}/history`, shown with `history.export`);
  - the registration lines, contract and `errors.ts`.

**Interfaces:**
```sql
-- H3 (0030)
create table app.decision_exports (id uuid primary key default uuidv7(), studio_id uuid not null references app.studios (id),
  project_id uuid not null, requested_by uuid not null, format text not null check (format in ('pdf')),
  status text not null check (status in ('queued','ready','failed','expired')), rows int not null, fingerprint text not null,
  object_key text null, bytes bigint null, created_at timestamptz not null, expires_at timestamptz not null,
  foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade);
-- RLS: xp_app select/insert own rows (requested_by = current user, studio side); xp_worker through definer fns only:
create function app.worker_export_source(p_id uuid) returns table (studio_id uuid, object_key_source text) …;
create function app.worker_export_done(p_id uuid, p_key text, p_bytes bigint, p_ok boolean) returns void …;
insert into app.role_capabilities … 'history.export' … where builtin_key in ('lead','admin') on conflict do nothing;
```
```rust
// domain/src/history_text.rs
pub fn line(kind: &str, facts: &serde_json::Value) -> String;    // same sentences as web history.ts (a shared table test)
// api/src/export/mod.rs
pub struct ExportRow { pub date_ist: NaiveDate, pub time_ist: String, pub decision: String, pub item: String,
    pub decided_by: String, pub how: String, pub agreed_on: Option<NaiveDate>, pub recorded_by: Option<String>,
    pub recorded_at: Option<String>, pub note: Option<String> }
pub struct ExportHeader { pub code: String, pub name: String, pub company: String, pub exported_by: String,
    pub exported_at_ist: String, pub rows: usize }
pub async fn rows(c: &mut PgConnection, caller: &Principal, project: ProjectId) -> Result<Result<Vec<ExportRow>, &'static str>, sqlx::Error>;
pub fn csv_bytes(h: &ExportHeader, rows: &[ExportRow]) -> Vec<u8>;          // D5; header block as leading comment rows
pub fn fingerprint(csv: &[u8]) -> String;                                  // lowercase hex SHA-256
pub fn html_escape(s: &str) -> String;
pub fn html_document(h: &ExportHeader, rows: &[ExportRow], fingerprint: &str) -> String;   // D6, no <script>, no URLs
```
```
GET  /api/projects/{id}/history/export.csv     history.export   200 text/csv attachment   404   422 history_too_large   429
POST /api/projects/{id}/history/export {format:"pdf"}   history.export   202 {export_id}   404 422 429 403 preview_read_only?
GET  /api/exports/{eid}                      requester only   200 {status, rows, fingerprint, url?}   404
```
- Preview may export. It is a read, so it is allowed and audited with `preview_of`.
- Audit `history.exported` {format, rows, fingerprint, project_id}.
- Render service `POST /pdf {html_path}`:
  - the same token check and path rules as `/render`;
  - opens `file://` content through the internal server with `page.setJavaScriptEnabled(false)` and request interception aborting everything but the document;
  - `page.pdf({format: 'A4', printBackground: true, displayHeaderFooter: true, footerTemplate: page n of m})`;
  - 60 s limit; returns the PDF bytes.

- [ ] **Step 1: Failing tests.**
  - domain: `history_lines_match_web_wording` (a table of kind and facts → sentence, copied from `history.test.ts`).
  - api `exports.rs`:
    - `export_is_studio_and_capability_only` (client, artist, a Lead without the cap through a custom role → 404);
    - `csv_neutralises_formulas_and_quotes`;
    - `csv_has_bom_crlf_and_header`;
    - `names_follow_view_artist_names`;
    - `recorded_rows_say_how_and_note`;
    - `fingerprint_matches_csv`;
    - `history_too_large`;
    - `export_is_audited`;
    - `pdf_request_queues_job_and_html_object`;
    - `pdf_job_payload_is_id_only`;
    - `export_status_is_requester_only`;
    - `pdf_html_escapes_every_value` (sentinel `</td><script>x</script>"'&<` in a note; no `<script` in the output except escaped).
  - db `exports.rs`: `worker_marks_done_and_failed`, `expired_exports_are_swept`, `rls_requester_only`, `builtin_lead_and_admin_gain_history_export`.
  - worker: `export_pdf_happy_path` (render mocked by the existing test double) and `export_pdf_render_failure_marks_failed`.
  - render: the in-image test `pdf_renders_and_runs_no_script` (an HTML whose script would change the title; the PDF text has the original title).
  - vitest `poll.test.ts` (2 s interval, 2 min cap, stops on ready or failed, aborts on leave).
- [ ] **Step 2: Run** `cargo test -p domain history_text`, `cargo test -p api --test it exports::`, `cargo test -p db --test it exports::`, `cargo test -p worker export_pdf`, `npx vitest run src/lib/export`. Expected: FAIL.
- [ ] **Step 3: Implement.** Reuse `db::history::page` (looping pages) and `routes::history::StudioNames` without editing them (Plan 6 contract). Times are formatted in IST by `domain::clock` helpers.
- [ ] **Step 4: Implement the web.** On `/projects/{id}/history` (studio): the full history list (Plan 3B's `History.svelte` in studio mode, unchanged), plus `ExportButtons` ("Download CSV", "Make PDF" → "Preparing PDF…" → "Download PDF"), and a line naming the fingerprint after a download.
- [ ] **Step 5: Write** `history-export.spec.ts` (not run by the agent):
  - `lead_downloads_csv_with_recorded_row`;
  - `pdf_becomes_ready_and_downloads` (`@pipeline`; needs worker and render);
  - `artist_has_no_link_and_gets_404`;
  - `client_gets_404`.
- [ ] **Step 6: Run** the subsets, the in-image render test, `npm run check`, clippy, and `check-compose.ps1` (the render rules are unchanged). Expected: PASS.
- [ ] **Step 7: Commit** `feat(history): decision-history export as CSV and PDF for the studio, fingerprinted and audited`.

### H4: Abuse limits and the correction path (Opus, lane I)

**Files:**
- Create:
  - `crates/api/src/abuse.rs`;
  - the H4 section of 0030 (`create index on_behalf_records_recorder_idx on app.on_behalf_records (studio_id, recorded_by, recorded_at desc)`, and `app.ops_record_bursts`);
  - `crates/db/tests/it/record_limit.rs`;
  - `crates/api/tests/it/record_limit.rs`;
  - `docs/operations/correcting-recorded-decisions.md`.
- Modify:
  - `crates/api/src/lib.rs` (one `.layer(...)` line, inside the session context so the principal is known);
  - `crates/api/src/routes/schedule.rs` (call the bucket at the top of `change`: one line);
  - `crates/api/src/routes/exports.rs` and `privacy.rs` (one line each);
  - `web/src/lib/audit/AuditRow.svelte` (the "How to correct it" link);
  - `errors.ts` (`rate_limited` sentence variants by route).

**Interfaces:**
```rust
// api/src/abuse.rs
pub const RECORD_LIMIT_PER_HOUR: i64 = 30;
pub const RECORD_LIMIT_WINDOW: chrono::Duration = chrono::Duration::hours(1);
pub fn is_record_route(method: &Method, path: &str) -> bool;            // POST and a path segment starting with "record"
pub async fn record_limit(State(s): State<AppState>, req: Request, next: Next) -> Response;   // 429 before the handler
pub struct Buckets { /* Mutex<HashMap<(Scope, UserId), (f64 tokens, Instant)>> */ }
pub enum Scope { ScheduleChange, Export, Privacy }
impl Buckets { pub fn take(&self, scope: Scope, user: UserId, now: Instant) -> bool; }
// db: on_behalf
pub async fn recorded_since(conn: &mut PgConnection, user: UserId, since: DateTime<Utc>) -> Result<i64, sqlx::Error>;
```
```sql
create function app.ops_record_bursts(p_window interval, p_threshold int, p_now timestamptz)
returns table (studio_id uuid, recorded_by uuid, name text, n int, first_at timestamptz, last_at timestamptz, projects text[])
language sql stable security definer set search_path = app, pg_temp …;   -- execute: xp_ops (H7 grants), xp_migrator
```
- Exports and privacy use `Buckets` with refill rates derived from D8 (20/h, 10/h).
- The correction document follows D10, with one worked example per kind and a "what you cannot do" section (no edit or delete of records, notes stay).

- [ ] **Step 1: Failing tests.**
  - api:
    - `every_record_route_is_limited` (enumerate `openapi::ApiDoc` paths with a `record` segment and assert `is_record_route`; also assert the layer answers 429 for each when over the limit);
    - `limit_counts_across_projects`;
    - `limited_request_writes_nothing` (no record, no history, no audit at count 30);
    - `preview_is_refused_before_counting`;
    - `non_record_routes_unaffected`;
    - `schedule_change_bucket` (21 quick calls → the 21st is 429; after 1 s, allowed);
    - `export_and_privacy_limits`.
  - db: `recorded_since_counts_only_mine`, `bursts_threshold_and_window`, `bursts_need_ops_role` (`xp_app` cannot execute).
  - A doc check: `correcting_doc_exists_and_is_linked` (an api test that reads the doc path in `AuditRow.svelte` and checks the file exists).
- [ ] **Step 2: Run** `cargo test -p api --test it record_limit::`, `cargo test -p db --test it record_limit::`. Expected: FAIL.
- [ ] **Step 3: Implement** the layer, buckets, function, index and document.
- [ ] **Step 4: Run** the subsets plus Plan 3B/4/5's `record_decisions::`, `recorded_decisions::`, `rounds::` and `schedule_change::` (regression), and clippy. Expected: PASS.
- [ ] **Step 5: Commit** `feat(abuse): rate limits on recording for the client, schedule changes and exports; burst query; correction path`.

### H5: Personal data and media retention (Opus, lane J)

**Files:**
- Create:
  - the H5 section of 0030 (`app.privacy_requests`, `app.current_user_has_studio_cap`, `app.privacy_erase_user`, `app.privacy_redact_note`, `app.privacy_reapply`, and `app.media_batch` for undo);
  - `crates/db/src/privacy.rs`;
  - `crates/api/src/routes/{privacy.rs, project_media_admin.rs}`;
  - the tests `crates/{db,api}/tests/it/{privacy.rs, media_delete.rs, logs.rs}`;
  - `deploy/postgres/postgresql.conf.d/hardening.conf`;
  - `docs/operations/personal-data.md`;
  - the web files `PersonData.svelte`, `EraseDialog.svelte`, `admin/people/[id]/data/+page.svelte`, `ProjectMedia.svelte`;
  - `web/tests/e2e/{privacy, project-media-admin}.spec.ts`.
- Modify:
  - `deploy/docker-compose.yml` (postgres `command:` with `-c log_error_verbosity=terse -c log_min_error_statement=panic -c log_statement=none`; H8 later moves these into the custom image's conf);
  - `deploy/backup/restore.sh` (`select app.privacy_reapply()` after restore; one line plus a message);
  - the admin people page (a "Personal data" link per person, with `users.manage`);
  - the project settings for Admins (mount `ProjectMedia.svelte` on archived projects: one line in `ProjectSettings.svelte`, shared with Plan 6, merge rule applies);
  - registration lines, contract, `errors.ts`.

**Interfaces:**
```sql
create table app.privacy_requests (id uuid primary key default uuidv7(), studio_id uuid not null references app.studios (id),
  kind text not null check (kind in ('export','erasure','note_redaction')), subject_user uuid null, record_ids uuid[] not null default '{}',
  at timestamptz not null, by_user uuid not null, reason text not null check (char_length(btrim(reason)) between 1 and 300));
-- append-only (guard_append_only); RLS: studio users with users.manage read; insert through the definer fns only
create function app.privacy_redact_note(p_record uuid, p_at timestamptz, p_label text) returns void …;   -- p_label: '2 Dec 2026'
create function app.privacy_erase_user(p_user uuid, p_at timestamptz) returns void …;
create function app.privacy_reapply() returns int …;    -- owner only (restore.sh as postgres); idempotent
```
```rust
// db/src/privacy.rs
pub const REDACTED_NOTE: &str = "[Removed at the person's request on {date}]";
pub type SectionFn = for<'c> fn(&'c mut PgConnection, UserId) -> BoxFuture<'c, Result<(&'static str, Value), sqlx::Error>>;
pub static SECTIONS: &[SectionFn];                    // Plan 7 appends notifications (C7-3)
pub async fn export_person(conn: &mut PgConnection, user: UserId) -> Result<Option<Value>, sqlx::Error>;
pub struct EraseInput { pub user: UserId, pub reason: String, pub redact: Vec<OnBehalfId> }
pub enum EraseOutcome { Erased { redacted: usize }, NotFound, Refused(&'static str) }  // cannot_erase_self | last_admin | confirm_mismatch | not_on_their_projects
pub async fn erase(conn: &mut PgConnection, by: UserId, input: &EraseInput, now: DateTime<Utc>) -> Result<EraseOutcome, sqlx::Error>;
pub async fn delete_project_media(conn: &mut PgConnection, project: ProjectId, by: UserId, now: DateTime<Utc>) -> Result<MediaOutcome, sqlx::Error>;
pub async fn restore_project_media(conn: &mut PgConnection, project: ProjectId, by: UserId, now: DateTime<Utc>) -> Result<MediaOutcome, sqlx::Error>;
```
```
GET  /api/admin/people/{id}/data-export      users.manage   200 application/json attachment
POST /api/admin/people/{id}/erase            users.manage   {confirm_name, reason, redact_notes:[id]}   204 | 404 | 403 preview_read_only | 422 …
POST /api/admin/projects/{id}/media/delete   settings.manage {confirm_code}   200 {files, bytes} | 422 project_not_archived | confirm_mismatch
POST /api/admin/projects/{id}/media/restore  settings.manage   200 {files} | 422 too_late_to_restore | nothing_to_restore
```
- Redacted notes must belong to the person's projects (`not_on_their_projects` otherwise), so an erasure cannot be used to redact notes elsewhere.
- `EraseDialog` lists the `notes_mentioning` candidates with checkboxes, all unticked by default; the Admin decides. It needs the person's name typed, and it says: "Their name and contact details are removed. Their comments and decisions stay, shown as Former client member. Backups keep the old details for up to 30 days."

- [ ] **Step 1: Failing tests.**
  - db `privacy.rs`:
    - `export_has_every_section`;
    - `notes_mentioning_finds_name_email_phone`;
    - `erase_anonymises_and_ends_sessions`;
    - `erase_rewrites_history_actor_name`;
    - `erase_scrubs_contact_values_in_audit_data`;
    - `redaction_is_admin_only_and_note_only` (client, artist, Lead without `users.manage`, forged id from another project → refused; the record's other columns are unchanged);
    - `append_only_still_refused_for_everything_else`;
    - `redaction_updates_audit_and_history_copies`;
    - `reapply_after_restore_is_idempotent` (dump → erase → restore the dump → reapply → erased again);
    - `privacy_requests_hold_no_personal_data`.
  - db `media_delete.rs`:
    - `delete_needs_archived`;
    - `delete_soft_deletes_every_kind`;
    - `restore_before_purge_only`;
    - `gc_purges_after_30_days` (the maintenance clock);
    - `other_project_data_untouched`.
  - api:
    - `privacy_routes_need_users_manage`;
    - `cannot_erase_self_or_last_admin`;
    - `confirm_mismatch`;
    - `erased_person_cannot_sign_in`;
    - `media_routes_need_settings_manage`;
    - `client_gets_404`.
  - api `logs.rs`:
    - `no_note_or_body_in_logs` (tracing capture);
    - `postgres_logs_no_row_values` (a test container started with the compose `-c` flags; a forced check-constraint failure; `docker logs` has no sentinel). Marked `#[ignore]` unless `XP_DOCKER_TESTS=1`; G1 runs it.
- [ ] **Step 2: Run** `cargo test -p db --test it privacy:: media_delete::`, `cargo test -p api --test it privacy:: media_delete:: logs::`. Expected: FAIL.
- [ ] **Step 3: Implement** the migration section, `db::privacy`, the routes, the restore hook and the document (`personal-data.md`):
  - what is held;
  - how to answer an access request (export) and an erasure request;
  - the backup caveat;
  - who may do it;
  - the WhatsApp opt-out tombstone (C7-3).
- [ ] **Step 4: Implement the web.**
- [ ] **Step 5: Write** the specs (not run):
  - `admin_exports_a_persons_data`;
  - `admin_erases_with_chosen_note_redacted`;
  - `history_shows_former_client_member`;
  - `admin_deletes_and_restores_archived_media`;
  - `lead_has_no_privacy_or_media_admin`.
- [ ] **Step 6: Run** the subsets plus `history::`, `recorded_decisions::` (redaction does not break history reads), and clippy. Expected: PASS.
- [ ] **Step 7: Commit** `feat(privacy): person data export and erasure with note redaction, re-applied after restore; no notes in logs; Admin media deletion for archived projects`.

### H6: Security hardening and the checklist as tests (Opus, lane J)

**Files:**
- Create:
  - `crates/db/tests/it/security_checklist.rs`;
  - `crates/db/src/auth_hygiene.rs`;
  - the H6 section of 0030 (purge indexes; `app.otp_failures_today(identifier)` if a column is needed);
  - `crates/api/src/security.rs`;
  - `crates/{db,api}/tests/it/auth_hygiene.rs`;
  - `crates/api/tests/it/security.rs`.
- Modify:
  - `crates/auth/src/rate_limit.rs` (IPv6 /64 key);
  - `crates/api/src/routes/auth.rs` (limiter on every outcome; daily failure cap);
  - `crates/api/src/cookies.rs` (`__Host-xp_session`, reading the old name once for a migration window of 0 days: there are no users before launch);
  - `web/src/hooks.server.ts` (cookie name constant);
  - `crates/auth/src/google.rs` (verified email domain ∈ workspace domains; `iat ≤ now + 5 min`; lenient JWKS: skip unsupported keys);
  - `crates/api/src/extract.rs` (the JSON extractor refuses NUL and C0 controls other than `\n` `\t` in any string with `422 bad_characters`);
  - `crates/api/src/lib.rs` (the `security::layer` line);
  - `crates/worker/src/maintenance.rs` (purge calls);
  - `README.md` §"Known limits" (launch blockers struck through with the closing slice).

**Interfaces:**
```rust
// api/src/security.rs
pub async fn layer(req: Request, next: Next) -> Response;
//   non-GET/HEAD/OPTIONS under /api/: refuse 403 {"error":"cross_site"} unless Sec-Fetch-Site ∈ {same-origin, none}
//   or (no Sec-Fetch-Site and Origin == APP_ORIGIN); exempt /api/auth/google/callback (GET anyway) and /api/test/*
//   every /api/* response without Cache-Control gets `Cache-Control: no-store`
// db/src/auth_hygiene.rs
pub struct PurgeCounts { pub challenges: u64, pub send_log: u64, pub sessions: u64, pub invite_log: u64 }
pub async fn purge(pool: &PgPool, now: DateTime<Utc>) -> Result<PurgeCounts, sqlx::Error>;     // Budgets table retentions
pub const FAILED_GUESSES_PER_DAY: i64 = 20;
pub async fn failures_today(conn: &mut PgConnection, studio: StudioId, identifier: &str, now: DateTime<Utc>) -> Result<i64, sqlx::Error>;
```
- The security checklist file, `docs/operations/security-checklist.md`, is written by H9 from these tests' names.
- **Residual re-assessment** (future notes):
  - A client context can read the opaque `recorded_by` and `actor_id` in SQL.
  - Options:
    - (a) keep and document;
    - (b) move studio ids behind a security-barrier view for client contexts. That needs every client read path changed, which is Plan 6's area.
  - **Ruling: (a)**, re-confirmed by the G2 security reviewer.
  - Test `client_cannot_resolve_recorded_by_to_a_person` (a client context gets no row from `app.users` for that id).

- [ ] **Step 1: Failing tests.**
  - db `security_checklist.rs`:
    - `every_decision_table_has_the_backstop` (every `app` table with a column `on_behalf_id` has a trigger calling `guard_client_decision`; plans, date changes, rounds, approvals and approval requests listed explicitly as well);
    - `on_behalf_and_history_are_append_only` (`xp_app` update and delete → `append_only`);
    - `audit_is_append_only_for_the_app` (no UPDATE/DELETE privilege);
    - `client_cannot_resolve_recorded_by_to_a_person`;
    - `definer_functions_pin_search_path` (every `security definer` function in `app` has `search_path` set);
    - `no_function_executable_by_public` (all `app` functions revoked from PUBLIC);
    - `xp_app_owns_nothing`.
  - db `auth_hygiene.rs`: `purge_respects_retention`, `failures_today_counts_across_codes`.
  - api `auth_hygiene.rs`:
    - `malformed_identifier_is_limited` (the README blocker);
    - `every_outcome_counts_toward_limits`;
    - `ipv6_limited_per_64`;
    - `daily_failure_cap` (21st wrong guess → `too_many_attempts`, even with a fresh code);
    - `cap_message_is_generic` (unknown identifiers answer the same).
  - api `security.rs`:
    - `cross_site_post_refused`;
    - `same_origin_post_allowed`;
    - `bodyless_posts_covered` (`preview/{id}`, resend, sign-out, preview exit);
    - `api_responses_are_no_store`;
    - `session_cookie_is_host_prefixed`;
    - `nul_in_any_json_string_is_422` (a table over 10 routes);
    - `google_email_domain_must_match`;
    - `google_iat_in_future_refused`;
    - `jwks_with_unknown_key_type_still_works`.
- [ ] **Step 2: Run** `cargo test -p db --test it security_checklist:: auth_hygiene::`, `cargo test -p api --test it security:: auth_hygiene:: auth::`, `cargo test -p auth`. Expected: FAIL.
- [ ] **Step 3: Implement.** Then grep the web app for the old cookie name and update every place (`hooks.server.ts`, test helpers in `web/tests/e2e/stack.ts` if they set cookies).
- [ ] **Step 4: Run** the subsets plus `sign_in::`, `otp::`, `google_sign_in::` and `preview::` (regression), `npm run check`, and clippy. Expected: PASS. G1 runs `sign-in.spec.ts`.
- [ ] **Step 5: Commit** `fix(security): launch blockers closed (OTP limits on every outcome, purges, daily failure cap), cross-site guard, no-store, __Host- cookie, Google claim checks, checklist tests`.

### H7: Monitoring and alerts (Sonnet, lane H)

> **As built (cross-plan ruling 4, ledger H7-R1..R9):** alerts go only through Plan 7's `notify::alerts::raise` (template `xp_admin_alert`, capability `alerts.receive`). The `AlertSink`/`DirectSink`/`xp_ops_alert`/`ops_alerts`/`ops_alert_recipients`/`notify_whatsapp_allowed` parts below were not built. The one thing Plan 8 adds is the fallback email `ALERT_FALLBACK_EMAIL` (DB or notifier down). `docs/operations/alerts.md` is the operator's description.

**Files:**
- Create:
  - the H7 section of 0030 (role grants for `xp_ops`; `app.ops_alerts`, `app.ops_samples`; the functions `ops_alert_recipients`, `ops_alert_should_send`, `ops_alert_sent`, `ops_disk_report`, `ops_dead_jobs_since`, `ops_archiver`; execute grants to `xp_ops` and, for `ops_disk_report`, `xp_worker`);
  - `crates/db/src/ops.rs`;
  - `crates/providers/src/ops_alert.rs`;
  - `crates/api/src/bin/watchdog.rs`, `crates/api/src/watchdog/{mod.rs, checks.rs, sink.rs}`;
  - `crates/{db,api}/tests/it/ops.rs` / `watchdog.rs`;
  - `deploy/roles/add-ops-role.sql`;
  - `docs/operations/alerts.md`;
  - `web/src/routes/(app)/admin/system/*`;
  - `web/tests/e2e/admin-system.spec.ts`.
- Modify:
  - `deploy/docker-compose.yml`: the `watchdog` service:
    - image `xperienz-api`, entrypoint `["watchdog"]`, `read_only`, `cap_drop: ALL`, `mem_limit 128m`;
    - `WATCHDOG_DATABASE_URL=postgres://xp_ops:${WATCHDOG_DB_PASSWORD:?}@postgres/xperienz`, the SES/WhatsApp env (shared anchor), `ALERT_*`, `APP_HOST`;
    - on the default network only; `depends_on: postgres` only, so it starts even when `api` cannot.
  - `deploy/initdb-prod/01-roles.sh` (create `xp_ops`), `deploy/.env.example`, `scripts/check-compose.ps1` (watchdog rules: no ports, read-only, not on the render network, connects as `xp_ops`; and `only_caddy_publishes_ports` for all services);
  - `crates/worker/src/maintenance.rs` (report scratch free bytes every tick through `app.ops_disk_report('scratch:'||pool, free, total)`);
  - `crates/providers/src/lib.rs` (one line);
  - `admin/access.ts` (`system: settings.manage`), the admin layout.

**Interfaces (contract C7-1 lives here):**
```rust
// providers/src/ops_alert.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)] #[serde(rename_all = "snake_case")]
pub enum AlertKind { SiteDown, SiteRecovered, DiskLow, DiskCritical, BackupFailed, BackupMissing, RecordBurst, JobsDead, TlsExpiring }
#[derive(Debug, Clone)] pub struct OpsAlert { pub kind: AlertKind, pub dedupe_key: String, pub title: String, pub detail: String,
    pub link: Option<String>, pub at: DateTime<Utc> }                     // title ≤ 60 chars, detail ≤ 300; no personal data
#[derive(Debug, Clone)] pub struct AlertRecipient { pub user_id: Option<Uuid>, pub email: Option<String>,
    pub whatsapp_e164: Option<String>, pub whatsapp_allowed: bool }
#[derive(Debug, Clone, PartialEq, Eq)] pub enum AlertOutcome { WhatsApp, EmailFallback, Email, Failed(String) }
#[async_trait] pub trait AlertSink: Send + Sync { async fn send(&self, to: &AlertRecipient, alert: &OpsAlert) -> AlertOutcome; }
pub struct DirectSink { /* Arc<dyn EmailSender>, Arc<dyn WhatsAppSender>, template: String, language: String */ }
// WhatsApp template `xp_ops_alert`, params [title, detail]; on Err or !allowed → email; email subject "[Xperienz] {title}"
```
```rust
// api/src/watchdog/checks.rs — each returns Vec<OpsAlert> to raise and Vec<String> to clear (recovery)
pub async fn site(http: &reqwest::Client, state: &mut SiteState, now: DateTime<Utc>) -> Vec<OpsAlert>;   // 2 strikes
pub fn disk(samples: &[DiskSample], now: DateTime<Utc>) -> Vec<OpsAlert>;
pub fn backups(runs: &BackupStatus, archiver: &ArchiverStatus, now: DateTime<Utc>) -> Vec<OpsAlert>;
pub fn bursts(rows: &[Burst], app_origin: &str) -> Vec<OpsAlert>;
pub fn dead_jobs(n_new: i64, now: DateTime<Utc>) -> Vec<OpsAlert>;
pub async fn tls(host: &str, now: DateTime<Utc>) -> Vec<OpsAlert>;     // connect caddy:443 with SNI; parse notAfter
```
- The loop runs every 60 s:
  1. refresh recipients (cache them; on DB failure use the cache plus `ALERT_EMAIL_TO`);
  2. run the checks;
  3. for each alert, `ops_alert_should_send(dedupe_key, repeat_after)`; when the database is down, an in-memory dedupe is used;
  4. send to every recipient;
  5. `ops_alert_sent(…)`, which also writes the audit entry `ops_alert.sent` {kind, recipients: n, outcomes}.
  - On start it sends nothing for conditions already alerted (the table survives restarts).
- Heartbeat: when `WATCHDOG_HEARTBEAT_URL` is set, it is pinged every 5 min (a dead-man's switch for the box).
- `/admin/system` shows:
  - the last check per kind (ok or problem, since when);
  - recent alerts with outcomes;
  - the last backups (dump, base, WAL archive age);
  - disk samples;
  - "Send a test alert", which calls `POST /api/admin/system/test-alert` (`settings.manage`). It enqueues a request row that the watchdog sends within a minute, so the API never needs the alert channels' credentials.

- [ ] **Step 1: Failing tests.**
  - providers: `direct_sink_whatsapp_then_email_fallback`, `whatsapp_not_allowed_goes_email`, `email_subject_and_body`.
  - api `watchdog.rs` (pure checks with fake clocks and samples):
    - `site_two_strikes_then_recovered`;
    - `disk_thresholds`;
    - `backup_missing_and_failed`;
    - `archiver_failure_alerts`;
    - `bursts_link_prefilters_audit`;
    - `tls_expiry`;
    - `dedupe_one_per_window`;
    - `alerts_reach_fallback_when_db_down`;
    - `alert_text_has_no_notes` (a sentinel note in the burst source never appears);
    - `test_alert_request_is_sent_once`.
  - db `ops.rs`:
    - `recipients_are_active_builtin_admins`;
    - `ops_role_can_only_execute_ops_functions` (`xp_ops` select on `app.users` → denied);
    - `should_send_respects_repeat`;
    - `worker_can_report_disk_only`.
  - compose: `check-compose.ps1` new rules, `only_caddy_publishes_ports`, plus the self-checks.
- [ ] **Step 2: Run** `cargo test -p providers ops_alert`, `cargo test -p api --test it watchdog::`, `cargo test -p db --test it ops::`, `pwsh -File scripts/check-compose.ps1`. Expected: FAIL.
- [ ] **Step 3: Implement.** The watchdog's tracing never logs recipient addresses: it logs counts and the masked last 4 digits of numbers.
- [ ] **Step 4: Write `docs/operations/alerts.md`:**
  - each alert, what it means and the first thing to do;
  - the optional external uptime check (an UptimeRobot or healthchecks.io HTTP monitor on `https://<APP_HOST>/api/health/ready` every 5 min, emailing the Admins), which covers the VPS itself being down;
  - the heartbeat URL;
  - the WhatsApp template text for Meta approval: `xp_ops_alert`, category Utility, "Xperienz alert: {{1}}. {{2}}".
- [ ] **Step 5: Write** `admin-system.spec.ts` (not run): `admin_sees_checks_and_backups`, `test_alert_button_queues`, `lead_gets_not_found`.
- [ ] **Step 6: Run** the subsets, `npm run check`, clippy, and `check-compose.ps1`. Expected: PASS.
- [ ] **Step 7: Commit** `feat(ops): watchdog with email and WhatsApp alerts to Admins, ops role, System page`.

### H8: VPS deploy, releases, backups and drills (Sonnet, lane I)

**Files:**
- Create:
  - `deploy/vps/{provision.sh, daemon.json, unattended-upgrades.conf, README.md}`;
  - `deploy/{release.sh, rollback.sh}`, `deploy/tests/{release-selftest.sh, fake-compose.sh}`;
  - `deploy/postgres.Dockerfile` and `deploy/postgres/{postgresql.conf.d/hardening.conf (moved from H5's command flags), walg-env.sh}`;
  - `deploy/backup/{basebackup.sh, drill.sh, drill-checks.sql, docker-compose.drill.yml}`;
  - the H8 section of 0030 (`app.ops_backup_runs`, `app.ops_record_backup`, executable by `postgres`/owner only and read by `xp_ops`);
  - `docs/operations/deploy.md`.
- Modify:
  - `deploy/docker-compose.yml`:
    - `image: ${XP_REGISTRY:-}xperienz-<svc>:${XP_IMAGE_TAG:-latest}` for api, web, workers, render and watchdog;
    - postgres built from `postgres.Dockerfile`, with `archive_mode=on`, the `archive_command` and the WAL-G env (`WALG_S3_PREFIX`, `AWS_*` from `BACKUP_S3_*`, `WALG_LIBSODIUM_KEY:?`);
  - `deploy/Caddyfile`:
    - a global `email {$ACME_EMAIL}`;
    - `acme_ca {$ACME_CA:https://acme-v02.api.letsencrypt.org/directory}`;
    - `lb_try_duration 30s` and `lb_try_interval 250ms` on both `reverse_proxy`s;
  - `deploy/backup/{backup.sh, restore.sh}`: report to `ops_record_backup`; `restore.sh --pitr "<timestamp>"` through WAL-G into the live cluster with the same guards (safety dump, `RESTORE` typed, writers stopped);
  - `deploy/backup/README.md`: sections 1–3 rewritten for WAL-G, release/rollback, drills;
  - `scripts/b2-bucket.ps1`: `-Check -Origin <o>` (exit 0 only if the lifecycle is exactly D15/§7's rule and the only CORS rule is `xperienz-app` for that origin with GET, HEAD and PUT; bucket `allPrivate`) and `-Unhide -Key <k>` (`b2_unhide_file`), both with `-SelfTest` cases on a mocked HTTP layer; `-Bucket <name>` and `-Kind backup` to check the backup bucket (lifecycle "keep only the last version", private);
  - `scripts/check-compose.ps1` (postgres archive settings present, `WALG_LIBSODIUM_KEY` guarded, image tags variable);
  - `.github/workflows/ci.yml` (publish the postgres image; shellcheck covers the new scripts).

**Interfaces:**
- `provision.sh` is idempotent, runs as root on Ubuntu 24.04 LTS, and takes the flags `--deploy-user xp --ssh-port 22 --swap 4G`. It:
  - creates the deploy user with the given SSH key (`--authorized-key-file`) and adds it to `docker`;
  - turns off password and root SSH login;
  - sets ufw: default deny incoming, allow SSH, 80/tcp, 443/tcp and 443/udp;
  - turns on `unattended-upgrades` for security updates only, with an automatic reboot **off** by default (`--auto-reboot 03:30` turns it on);
  - sets up `fail2ban` (sshd), `chrony`, and journald `SystemMaxUse=500M`;
  - installs Docker Engine and the compose plugin from Docker's apt repository, with a pinned major version and `daemon.json` (log limits, `live-restore: true`);
  - sets the swap and creates `/opt/xperienz` owned by the deploy user;
  - with `--check`, prints what it would change and exits 0 or 1.
  - **Docker publishes ports around ufw:** only Caddy publishes ports (enforced by `check-compose`), and the README says so.
- `release.sh <tag> [--build]`:
  1. refuse if `deploy/.env` fails `xp config -q`;
  2. `backup.sh --local-only`;
  3. `xp pull` (or `xp build`);
  4. `xp run --rm migrate` (stop on failure; the running containers stay);
  5. `xp up -d --no-deps api`, wait until healthy (≤ 90 s);
  6. the same for `web`, then the workers, render and watchdog;
  7. `curl -fsS https://$APP_HOST/api/health/ready` through Caddy;
  8. append `{utc, tag, previous}` to `deploy/releases.log`.
  - On a failure after step 4, it prints the rollback command.
- `rollback.sh [<tag>]` defaults to the previous tag in `releases.log` and runs the same steps without migrate. It refuses when `releases.log` marks a migration of the newer release as `contract` (expand–contract rule) and points to `restore.sh`.
- `basebackup.sh`: `xp exec -T postgres wal-g backup-push "$PGDATA"`, then `wal-g delete retain FULL 30 --confirm`, then `ops_record_backup('base', …)`.
- `drill.sh [--pitr "<ts>"] [--unhide-final <file-id>]` (compose project `xperienz-drill`, separate ports, never on the live project; refuses `-p xperienz`):
  1. fetch the latest base backup (or a PITR target) into the drill Postgres, start it, and `migrate`;
  2. run `drill-checks.sql` (migration version, row counts of key tables, newest `audit_events.at`, `select app.privacy_reapply()`);
  3. restore the newest `pg_dump` into a second drill database and compare counts;
  4. the **un-hide drill**:
     - a sentinel object: upload `drill/sentinel-<utc>`, hide it through the S3 delete, show that GET fails, unhide with `b2-bucket.ps1 -Unhide` (or the B2 web UI; the script prints both), and show that GET works;
     - with `--unhide-final`: in the drill database, take the final's row from the backup (still not deleted there), and check that its `original` key is listed as a hidden version and that it can be unhidden;
  5. print the timings (the RTO) and tear down.
  - The drill writes nothing to the live database except one `ops_record_backup('drill', …)` row.

- [ ] **Step 1: Failing tests.**
  - `deploy/tests/release-selftest.sh` (bash, with `fake-compose.sh` recording the calls and failing on demand):
    - `release_stops_on_failed_migrate` (api and web never replaced);
    - `release_waits_for_health_in_order`;
    - `rollback_uses_previous_tag`;
    - `rollback_refuses_contract_release`;
    - `release_refuses_bad_env`.
  - `drill.sh --selftest`: `drill_refuses_live_project_name`, `drill_tears_down_on_failure`.
  - `b2-bucket.ps1 -SelfTest`: `check_passes_exact_rules`, `check_fails_on_extra_cors_origin`, `check_fails_on_1_day_retention`, `unhide_calls_b2_unhide_file`, `never_prints_keys`.
  - db: `ops_record_backup_owner_only`, `watchdog_reads_backup_status`.
  - `check-compose.ps1`: the WAL-G and image-tag rules.
  - `provision.sh --check` in an `ubuntu:24.04` container (CI `lint` job: shellcheck only; the container run happens in G1).
- [ ] **Step 2: Run** `bash deploy/tests/release-selftest.sh`, `bash deploy/backup/drill.sh --selftest`, `pwsh -File scripts/b2-bucket.ps1 -SelfTest`, `pwsh -File scripts/check-compose.ps1`, `cargo test -p db --test it ops::`. Expected: FAIL.
- [ ] **Step 3: Implement.**
  - Pin `postgres:18.7` and the WAL-G binary by digest and SHA-256 (deferred O-8/W-14: also pin `caddy`, `rclone/rclone` and the Node base images by digest, with the tag as a comment).
  - Build the postgres image locally and run `wal-g --version` in it.
- [ ] **Step 4: Local rehearsal** (the agent may run Docker for its own slice):
  - start the stack with a throwaway MinIO or Garage bucket as the backup target;
  - `basebackup.sh`, write rows, `drill.sh --pitr` to a time between two writes, and check that only the first is present.
  - Ledger the timings.
- [ ] **Step 5: Write `docs/operations/deploy.md`:**
  - provisioning;
  - DNS once the domain is chosen (an A/AAAA record for `APP_HOST`; Caddy gets the certificate on the first request; rehearse with `ACME_CA` set to Let's Encrypt staging);
  - GHCR pull access (a read-only token);
  - first start and bootstrap;
  - release and rollback;
  - what "zero-downtime-ish" means (D18).
- [ ] **Step 6: Run** all the above. Expected: PASS; shellcheck clean.
- [ ] **Step 7: Commit** `feat(deploy): VPS provisioning, tagged releases and rollback, WAL-G point-in-time backups, restore and un-hide drills, B2 checks`.

### H9: Launch checklist and runbooks (Sonnet, lane J)

**Files:**
- Create: `docs/operations/launch-checklist.md` and `docs/operations/security-checklist.md`.
- Modify: `README.md` (§"Known limits": launch blockers closed; operations links), and `deploy/backup/README.md` (links only).

- [ ] **Step 1:** Write `security-checklist.md`: one line per H6/H5/H4/H3 test name with what it guarantees (the future-notes security review items mapped one to one), plus the residual (H6's ruling (a)).
- [ ] **Step 2:** Write `launch-checklist.md`, ordered, each line a checkbox with who does it (Owner / Builder) and how to verify:
  1. **Owner decisions and accounts** (the "Needs the owner" list below).
  2. **Server:**
     - provision (`provision.sh --check` clean);
     - DNS;
     - `.env` complete (`xp config -q`);
     - `scripts/secret-scan.ps1 -Paths .` clean;
     - first release by tag;
     - bootstrap the first Admin.
  3. **TLS and headers:** an SSL Labs grade A; `curl -I` shows HSTS, CSP and nosniff; `http://` redirects.
  4. **Storage:**
     - `b2-bucket.ps1 -Check -Origin https://<APP_HOST>` passes for media;
     - `-Kind backup -Check` passes for the backup bucket;
     - an upload and playback from a phone on mobile data.
  5. **Backups:**
     - the first base backup and dump are in the bucket;
     - WAL archive age < 5 min on `/admin/system`;
     - **a restore drill with PITR and the un-hide drill**, with timings recorded;
     - the `WALG_LIBSODIUM_KEY` and `.env` copies are in the password manager, and a second person can find them.
  6. **Alerts:**
     - "Send a test alert" reaches every Admin by WhatsApp and email;
     - stop `api` and see SiteDown, then SiteRecovered;
     - the external uptime check is set up (optional), and the heartbeat is set up.
  7. **Sign-in:**
     - Google Workspace sign-in on the real domain (redirect URI registered);
     - an OTP by email (SES out of the sandbox, domain verified with DKIM and SPF, configuration set) and by WhatsApp (the template approved);
     - an invitation by WhatsApp.
  8. **CI:** `main` green; branch protection requires `ci`; `publish` pushed the release tag.
  9. **Real devices (spec §14)**, each with pass/fail and the device and OS:
     - WhatsApp in-app browser on Android and iOS (cookies persist, WebGL2, WebCodecs, `requestVideoFrameCallback`, and the "Open in Chrome/Safari" hint);
     - iOS frame-time rounding and the Safari WebCodecs frame-order fix;
     - seek and frame-step speed at the 0.5 s GOP from B2 over Indian mobile networks (Jio and Airtel 4G, measured);
     - iPhone memory with the studio's largest real GLB;
     - upload resume after closing the browser on iOS and Android;
     - the WhatsApp code copy button and iOS code autofill;
     - latency from India to the chosen B2 region (measured);
     - live-update recovery when a phone switches between Wi-Fi and mobile (after Plan 7).
  10. **Performance on the VPS:**
      - Plan 5's budgets re-measured with a realistic year of data (`schedule-fixture big` on a staging copy, never on production data);
      - render-service limits under a burst of 20 model uploads;
      - record the numbers.
  11. **Go/no-go:** everything above ticked or explicitly waived by the owner in writing.
- [ ] **Step 3:** Commit `docs: launch checklist, security checklist, operations links`.

---

## The gate (lighter gate; one fix round)

### G1: One verification run (Sonnet)

- [ ] On `plan-08-hardening` with every slice merged:
  - `cargo test --workspace --no-fail-fast` (in the background, output to a file; read the tail);
  - `cargo clippy --workspace --all-targets -- -D warnings`, with and without `--features test-endpoints`;
  - `cd web && npm run check && npx vitest run && npx playwright test` (lane H offsets), plus `npx playwright test -c playwright.prod.config.ts`;
  - `XP_DOCKER_TESTS=1 cargo test -p api --test it logs::`;
  - all the script self-tests;
  - `check-compose.ps1`.
  - Record the counts.
- [ ] Push `plan-08-hardening` and confirm a **green GitHub Actions run** (PR shape) and one nightly run. Record the URLs.
- [ ] **Stack rehearsal** on a local Docker host or a throwaway VPS (never the production one), with `ACME_CA` set to staging when public:
  - `provision.sh --check` in `ubuntu:24.04`;
  - a release by tag;
  - a 5 req/s loop during `release.sh` (no 5xx at Caddy, D18);
  - a rollback;
  - stop `api` (SiteDown and SiteRecovered by email to a capture address and the fake WhatsApp);
  - fill a test disk to trigger DiskLow;
  - `drill.sh --pitr` with the un-hide drill;
  - an erasure, then a restore of an older dump, then `privacy_reapply`, and the person is still erased.
- [ ] Apply 0030 to a **copy** of the dev database and check:
  - the audit backfill (project ids set where derivable);
  - `history.export` granted to existing built-in Lead and Admin roles, with custom roles untouched;
  - `xp_ops` grants.

### G2: Three reviewers and one browser QA pass (in parallel; at most 3 heavy agents across Plans 6–8)

- [ ] **Reviewers (Opus, read-only)**, each with the spec, this plan, the Review Focus and the branch diff. Each writes `.superpowers/sdd/review-plan-08/<lens>.md`:
  - **S security:** redaction and append-only (RF 1), export leaks and injection (RF 2), the limit coverage (RF 3), the cross-site guard, cookies, OTP limits, the `xp_ops` role, the render `/pdf` isolation, CI secrets and pinned actions, and the residual ruling.
  - **C correctness:** the audit derivation and pagination (RF 6), export completeness and the fingerprint, erasure atomicity and reapply, media delete and restore timing, the watchdog state machine and dedupe (RF 4), WAL-G retention and PITR (RF 5), and the race overshoot of D7.
  - **O ops/product:** the deploy and rollback scripts, provisioning, the runbooks and launch checklist against reality, alert wording, the "Recorded for the client" filter, the correction document, the export's readability for a dispute, and the owner answers met.
- [ ] **Browser QA (Sonnet):** the audit viewer (filters, on-behalf rows, phone), history export (CSV opened in Excel and LibreOffice, PDF opened), privacy export and erase, media delete and restore, the System page and test alert, and keyboard and screen-reader names on the new pages. It writes `.superpowers/sdd/plan-08-qa/REPORT.md`.

### G3: One fix round

- [ ] Merge the reports, keeping IDs. Fix every Critical and Important finding **test-first**, with schema changes in **0031**. Re-verify only the touched modules, scripts and specs, plus one GitHub run.
- [ ] Minors are deferred with a line in the record. Product questions go to the owner and are not decided silently.

### G4: Record, spec amendment, README (Sonnet)

- [ ] `docs/superpowers/plans/2026-12-01-plan-08-record.md`: what exists; D1–D21 and the rulings; the CI root cause; the measured numbers (audit budget, CI time, RTO and RPO, deploy 5xx count); review and QA results; deferred items; **never verified here** (the real VPS, the real domain, Meta template approval, real devices).
- [ ] Spec §10, marked "Changed (Plan 8)":
  - Deployment: one VPS, Compose, Caddy with held retries, tagged releases.
  - Monitoring: the watchdog and alerts by email and WhatsApp; no metrics stack yet.
  - Audit log: the viewer and `project_id`.
  - Backups: WAL-G plus the nightly dump, and drills.
- [ ] Commit `docs: Plan 8 record, spec amendment and README`. Do not merge into `main`; the orchestrator merges after the owner's go.

---

## Living next to Plans 6 and 7 (shared files and merge rule)

**Merge rule:**
- Shared files are **append-only regions**: each plan adds its own lines, headed by a `// Plan N:` (or `# Plan N:`) comment. The second merge keeps both sides.
- Generated files are regenerated, never merged.
- Counted constants are set to the merged total.
- Any merge is followed by:
  - `npm run gen:api`;
  - `cargo test -p domain can` (catalogue count);
  - `cargo test -p api --test it openapi::`;
  - `pwsh -File scripts/check-compose.ps1`;
  - the H2 source scan `audit_target_types_are_mapped`;
  - the H4 `every_record_route_is_limited`.

| Shared file | Plan 8 adds | Rule |
|---|---|---|
| `crates/domain/src/capability.rs`, `can.rs` | `HistoryExport` row; `CATALOGUE_ROWS` +1 | rows appended; count = total |
| `crates/db/src/lib.rs`, `crates/api/src/{lib.rs, routes/mod.rs, openapi.rs}`, `crates/{db,api}/tests/it/main.rs`, `crates/api/tests/it/openapi.rs` | modules, routers, two layers (`abuse::record_limit`, `security::layer`) | append; layer order: session context → record limit; security outermost after trace |
| `crates/providers/src/lib.rs` | `pub mod ops_alert;` | append |
| `crates/worker/src/{pipelines/mod.rs, maintenance.rs}` | `decision_export_pdf` kind; export expiry; auth purges; disk report | append to the kind list and the tick |
| `web/src/lib/admin/{access.ts, errors.ts}`, `web/src/routes/(app)/admin/+layout.svelte` | `audit`, `system` entries; Plan 8 error block | append |
| `web/src/lib/audit/labels.ts` (Plan 8 owns) | labels for all existing actions | Plans 6 and 7 append their actions' labels |
| `web/src/lib/project/StudioProject.svelte` | one "Decision history" link | Plan 6 likely edits this file: keep both |
| `web/src/lib/project/ProjectSettings.svelte` | mount `ProjectMedia` for Admins on archived projects | keep both |
| `deploy/docker-compose.yml`, `deploy/.env.example`, `deploy/Caddyfile` | watchdog, image tags, postgres image, ACME and lb_try | Plan 7 adds sender env vars to the api env: keep both; `check-compose` must pass |
| `.github/workflows/*.yml` | owned by Plan 8 | Plans 6 and 7 do not edit; new specs join the PR subset by tagging `@ci` |
| `web/src/lib/api/{openapi.json, schema.d.ts}` | regenerated | never hand-merged |
| Migrations | 0030 / 0031 | Plans 6: 0026/0027, Plan 7: 0028/0029; no cross references; sqlx applies lower numbers added later (proven in Plan 5 Task 0) |

**Functions Plan 8 calls from files other plans may edit** (signatures must stay, or the second merge adapts the call sites):
- `db::history::page`;
- `routes::history::{StudioNames, ActorRef, OnBehalfStudio}`;
- `db::users::deactivate`;
- the files soft-delete function used by H5;
- `db::audit::record`;
- `providers::{EmailSender, WhatsAppSender, SesEmail, MetaCloudWhatsApp}`.

## Contracts with Plans 6 and 7

**Plan 7 (notifications):**
- **C7-1 Alerts through Plan 7's senders.**
  - Plan 8 defines `providers::ops_alert::{AlertSink, OpsAlert, AlertRecipient, AlertOutcome, AlertKind}` and ships `DirectSink`.
  - Plan 7 provides, in its own module, an `AlertSink` implementation over its channel layer with these rules:
    - the category `ops_alert` **is not mutable and ignores quiet hours (Q1)**;
    - the **WhatsApp opt-out is always honoured**, with email fallback;
    - WhatsApp failure → email;
    - every send is logged in Plan 7's delivery log with category `ops_alert`.
  - Plan 7 also provides `whatsapp_allowed` per user. Plan 8's `app.ops_alert_recipients()` reads it through a definer function `app.notify_whatsapp_allowed(user)` that Plan 7 creates. Until it exists, the function returns false, and `ALERT_WHATSAPP_TO` decides.
  - **Switch-over:** after both merge, `watchdog` builds Plan 7's sink when its config is present, and `DirectSink` stays as the fallback when the database is down.
  - `xp_ops_alert` joins Plan 7's batch of templates sent to Meta.
- **C7-2 Audit events for notifications.** Plan 7 writes these audit actions (no message bodies, no full phone numbers or emails: user ids and the masked last 4 digits only):
  - `notification_prefs.updated` {user_id, muted: [category]};
  - `whatsapp.opted_out` / `whatsapp.opted_in` {user_id, source: "reply" | "settings" | "admin"};
  - `notification.failed_permanently` {delivery_id, channel, category, user_id} (permanent failures only, not every send);
  - `notification.sent_on_behalf` is **not** needed: the recorded decision's own audit entry is the record.
  - Their `target_type` is `user` or `delivery`; `delivery` is added to H2's studio-level list.
  - Plan 7 appends labels to `web/src/lib/audit/labels.ts`. The viewer's "Notifications" group covers the prefixes `notification`, `notification_prefs` and `whatsapp`.
- **C7-3 Personal data.**
  - Plan 7 provides `db::notify::export_person(conn, user) -> (&'static str, Value)` (preferences, consent history, the last 90 days of deliveries' metadata without bodies) and appends it to `db::privacy::SECTIONS`.
  - It provides `db::notify::forget_person(conn, user, now)`. This deletes preferences and delivery rows, keeps a **WhatsApp opt-out tombstone** (a SHA-256 of the E.164 number, so an opted-out number is never messaged again after erasure), and is called by `privacy::erase` (a stub no-op until Plan 7 merges).
  - Plan 7 never logs message text (which can contain an agreement note: "Note from the studio: …").
- **C7-4 Burst alerts are not client notifications.** RecordBurst goes only to Admins through C7-1. Plan 7's "every recorded decision notifies the client side" is unchanged.
- **C7-5 Purges.** Plan 7 purges its own tables (deliveries, outbox). Plan 8 (H6) purges the auth tables, **unless Task 0 finds that Plan 7 claimed them**.

**Plan 6 (client home):**
- **C6-1** The export (H3) reads `db::history::page` and the studio views in `routes::history` without editing them. If Plan 6 changes their signatures, Plan 6's merge adapts H3's call sites. The client's "See all history" page is Plan 6's; the export is never offered or reachable on client routes (identical 404).
- **C6-2** Erasure rewrites `project_history.facts.actor_name` to "Former client member". Plan 6's recent-decisions list renders `actor_name` as given, with no special case.
- **C6-3** If Plan 6 audits the Lead's "Also send to the client" studio note, it puts `data.sent_to_client: bool` on `studio_note.posted` and appends a label. The note text itself is not copied into audit data (it may name people).
- **C6-4** Plan 6's new routes that record a client decision (if any) contain a path segment starting with `record`, so the H4 limit applies automatically; the enumeration test proves it.

## Deferred minors: decided here

**Taken into Plan 8** (Task 0 Step 3 first marks each one open or fixed):
- README launch blockers: unbounded sign-in records and the malformed path (H6); no daily failure cap (H6).
- Plan 1:
  - Origin/Sec-Fetch-Site on body-less POSTs; `no-store`; `__Host-` cookie (H6);
  - Google verified-email domain = `hd`, `iat`/`nbf`, lenient JWKS (H6);
  - IPv6 per-/64 limit (H6);
  - `otp_challenges`/`invite_throttle_log` purge (H6, C7-5).
- Plan 2: NUL characters and out-of-range dates give 500 instead of 422 (H6, extractor-level NUL; the dates already pass `scope::check_dates`; verify).
- Review fixes (deferred): O3-8 pin actions by SHA (H1); O3-9 REGISTRY split (H1); O3-7 env passwords (H8: `release.sh` refuses `.env` placeholder or short secrets, < 32 hex characters).
- Plan 3: O-8/W-14 image digests and apt pins (H8).
- Plan 4: render-service limits under production load (H9 checklist and G1).
- Plan 5: re-measure the budgets on production hardware (H9 checklist); rate-limit `schedule/change` (H4); the audit viewer `source = schedule` filter (H2).

**Left out of Plan 8 (product polish, no risk at launch; they stay in their ledgers):**
- Plans 3, 4 and 5 wording and UI minors (P-x, QA-x, F-x);
- test-quality notes;
- Plan 2's "edits after confirmation" product questions (already with the owner);
- B2 Object Lock for released finals (revisit when withdrawal and retention rules settle; future notes);
- a per-project colour picker.

**Not Plan 8 by owner answer:** priced extra rounds and change requests (no pricing; D19).

## Open questions for the owner (ask in one batch before H3, H5 and H7; recommendations in bold)

1. **Do alerts to Admins ignore quiet hours and mutes?** Quiet hours hold messages from 9 pm to 9 am, and people can mute categories. A "site down" or "backups failing" alert held until 9 am, or muted, defeats its purpose. **Recommendation: alerts always go at once and cannot be muted, like sign-in codes.** Repeats are limited (for example, site down at most every 30 minutes), and a WhatsApp opt-out is still honoured with email instead.
2. **What does deleting a person's data remove?** **Recommendation: anonymise.** Name, email, phone and sign-in are removed. Their comments and decisions stay, shown as "Former client member". An Admin chooses which agreement notes that mention them are blanked. Deleting their comments and decisions outright would leave holes in the project's history that the studio may need in a dispute. Backups keep the old details for up to 30 days, then they are gone.
3. **Burned-in watermarks for Confidential projects** (spec §5) were deferred "to Plan 8" by Plans 3 and 4, but they are not in your Plan 8 list. **Recommendation: build them after launch**, as their own small plan, unless a Confidential client project is expected in the first month. The overlay watermark covers every review until then.
4. **Who may export a project's decision history (PDF/CSV)?** **Recommendation: Leads and Admins** (a new "Export a project's decision history" permission that custom roles can be given). Not artists.

## Needs the owner (manual launch tasks; nothing here blocks building)

- **Domain:**
  - choose it and set an A/AAAA record to the VPS;
  - register `https://<APP_HOST>/api/auth/google/callback` in Google Cloud;
  - verify the domain in SES (DKIM, SPF, DMARC);
  - fill `APP_HOST` and `ACME_EMAIL`.
- **VPS purchase:** one Linux VPS in or near India (Mumbai), Ubuntu 24.04 LTS, about **4 vCPU, 16 GB RAM** (the compose limits need about 10 GB), **160 GB+ SSD** (a second volume for worker scratch is recommended), and IPv4. Give the builder SSH access with a key.
- **GitHub repo** (exists: `viplavXpz/project-management`, private):
  - confirm the Actions permissions and minutes or spending limit if H1 finds them to be the cause;
  - turn on branch protection on `main` requiring `ci`;
  - create a read-only token for the VPS to pull images from GHCR (or allow building on the server).
- **Meta WhatsApp:**
  - submit and get approval for the templates (Plan 7's batch plus `xp_ops_alert`);
  - **move the WhatsApp Business account to INR billing before 31 Dec 2026** (spec §16: messages stop delivering from Jan 2027 otherwise);
  - check the messaging-limit tier.
- **SES:** production access (out of the sandbox) in the chosen region; bounce and complaint notifications to an Admin mailbox.
- **Backup keys and buckets:**
  - create the private backup bucket and its application key (`BACKUP_S3_*`);
  - generate and **store `WALG_LIBSODIUM_KEY` and a copy of `deploy/.env` in the team password manager**, findable by a second person (losing the key makes every backup unreadable);
  - run `b2-bucket.ps1 -Apply` then `-Check` for the media bucket's production origin.
- **Alert recipients:** confirm which Admins get alerts, and their WhatsApp numbers; optionally sign up for an external uptime check and a heartbeat check (free tiers suffice) and give the URLs.
- **Real-device tests:** lend or name the phones for the spec §14 list (an Android and an iPhone, with WhatsApp; Jio and Airtel SIMs).
- **Go/no-go:** sign off the launch checklist.

## Self-review (done while writing)

- **Scope covered:**
  - audit viewer with "Recorded for the client" (H2, D2);
  - export as PDF and CSV (H3, D4–D6);
  - abuse limits, burst alert, correction path (H4, D7–D10, H7);
  - security review items (H6 `security_checklist.rs`, H9);
  - personal data with notes and logs (H5, D11–D14);
  - VPS deploy, TLS, firewall, updates, near-zero downtime, rollback (H8, D18);
  - CI with Rust and web tests, Postgres services, a Playwright subset, the secret scan and the image build, plus the **no-run diagnosis and a green run** (H1);
  - monitoring and alerts by email and WhatsApp to Admins through a Plan 7 contract, with an external uptime option (H7, D16, C7-1);
  - backups with drills, including un-hiding a deleted final (H8, D20);
  - B2 retention and CORS checks (H8 `-Check`);
  - launch checklist with spec §14 and the owner's tasks (H9, "Needs the owner");
  - deferred minors decided (list above);
  - owner's retention answer: Admin media deletion (H5, D15);
  - no pricing (D19).
- **Future-notes Plan 8 items:**
  - audit viewer on `on_behalf` (H2);
  - dispute export (H3);
  - rate limit, burst alert, correction path (H4, H7);
  - backstop on every decision table, append-only, residual re-assessed (H6);
  - notes in export and deletion and out of logs (H5);
  - priced changes recordable (D19: left room, covered by the enumeration test);
  - the 30-day retention and CORS check, the un-hide drill, Object Lock considered (H8; Object Lock left out with its reason);
  - burn-in watermark identical internal and client: unchanged, Q3.
- **Type consistency:** `AuditFilter`, `AuditRow`, `ActionGroup`, `ExportRow`, `ExportHeader`, `EraseInput`, `EraseOutcome`, `AlertKind`, `OpsAlert`, `AlertRecipient`, `AlertOutcome`, `AlertSink`, `DirectSink`, `Buckets` and `Scope` are each defined once and used verbatim.
  - New error codes: `bad_range`, `history_too_large`, `rate_limited` (existing, 429), `cannot_erase_self`, `last_admin` (existing), `confirm_mismatch`, `not_on_their_projects`, `project_not_archived`, `too_late_to_restore`, `nothing_to_restore`, `cross_site` (403), `too_many_attempts`, `bad_characters` (existing).
- **Biggest risks:**
  - the redaction functions (RF 1; Opus slice and the security reviewer);
  - the CI cause being an account setting only the owner can change (H1 Step 3 asks);
  - WAL-G support for Postgres 18 (pgBackRest fallback, ledgered);
  - the `__Host-` cookie rename breaking web helpers (H6 Step 3 greps);
  - shared-file merges with Plans 6 and 7 (merge rule and checks).
