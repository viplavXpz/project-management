# Security checklist

One line per automated check. Each guarantee is enforced by a test that runs in CI, so the
list cannot drift silently. Items marked **(verify after merge)** belong to slices that were not
merged when this file was written (H4, H6, H7, and Plans 6 and 7). Confirm the named test exists
and passes, and fix the name here if it was changed.

Where tests live: `crates/db/tests/it/`, `crates/api/tests/it/`, `crates/auth`, `deploy/tests/`,
`web/tests/e2e/`.

## 1. Database guards (H6, db `security_checklist.rs`) (verify after merge)

- [ ] `every_decision_table_has_the_backstop`: every `app` table with an `on_behalf_id` column has a
  trigger calling `guard_client_decision`; plans, date changes, rounds, approvals and approval
  requests are also listed explicitly. Read from the live catalogue, so Plan 6 and 7 tables are
  covered at merge (H6-R10).
- [ ] `on_behalf_and_history_are_append_only`: `xp_app` cannot update or delete on-behalf records or
  project history (`append_only`).
- [ ] `append_only_holes_are_known`: definer functions that write on-behalf records, project
  history or audit events are on an allow-list (H5's privacy functions only).
- [ ] `audit_is_append_only_for_the_app`: the app roles hold no UPDATE or DELETE on the audit log.
- [ ] `client_cannot_resolve_recorded_by_to_a_person`: a client context gets no row from `app.users`
  for an opaque `recorded_by` or `actor_id`.
- [ ] `definer_functions_pin_search_path`: every `security definer` function in `app` has a pinned
  `search_path` that does not include `public`.
- [ ] `no_function_executable_by_public`: all `app` functions are revoked from PUBLIC; default
  privileges keep later functions the same.
- [ ] `xp_app_owns_nothing`: the app and worker roles own no objects.
- [ ] Row-level security by role: the existing `rls.rs` suites (client, staff, definer function list
  including `auth_purge` and `otp_failures_today`).

## 2. Sign-in abuse (H6, `auth_hygiene.rs`) (verify after merge)

These close the "launch blockers" the README listed.

- [ ] db `purge_respects_retention`: expired `otp_challenges`, `otp_send_log`, `sessions` and
  `invite_throttle_log` rows are purged on the retentions in the plan's budget table
  (`app.auth_purge`, run in the worker's minute schedule).
- [ ] db `failures_today_counts_across_codes`: failed guesses count per person across fresh codes.
- [ ] api `malformed_identifier_is_limited`: the README's malformed-input hole is closed.
- [ ] api `every_outcome_counts_toward_limits`: decoys and unknown identifiers count too.
- [ ] api `ipv6_limited_per_64`: IPv6 clients are limited by /64.
- [ ] api `daily_failure_cap`: the 21st wrong guess in a day gives `too_many_attempts`, even with a fresh code.
- [ ] api `cap_message_is_generic`: unknown identifiers answer the same, so nothing leaks who has an account.
- [ ] db `ceiling_is_per_browser` and api `known_device_signs_in_while_strangers_are_stopped`: the
  wrong-code cap counts per person and per browser, and the person's known device passes the
  cross-browser stop, so a stranger cannot lock the real person out of their own browser.
- [ ] api `identifier_threshold_alerts_admins`: 30 wrong codes across browsers on one person raise one Admin alert a day.
- [ ] db `fresh_browsers_are_slowed_then_stopped` (FX1, SEC-1): from 10 wrong codes across browsers a
  browser that never signed in waits (15 s doubling, `429 rate_limited`), from 30 it is stopped;
  the person's known device is neither; unknown identifiers are throttled alike.
- [ ] db `send_limits_count_per_browser_under_a_ceiling` (FX1, SEC-2): code requests count per
  browser under a per-identifier ceiling that alerts; a known device is not limited.
- [ ] api `known_device_signs_in_while_strangers_are_stopped` (FX1): the known-device cookie is set at
  sign-in and lets the person through the cross-browser throttles.
- [ ] db `write_policies_fx1::*` (FX1, DATA-2/5/6, SEC-11): people and role writes need the
  capability in the database too; clients read only their company's links and client roles;
  assigned staff read only their projects' audit entries and invitations; privileged definer
  functions check capabilities.
- [ ] db `pool_release::*` (FX1, STUDIO-1): a connection left inside a transaction (a cancelled
  request) is closed, never reused; the idle-in-transaction guard ends a stuck transaction.
- [ ] api `ready_probes_at_most_once_per_interval` (FX1, SEC-7): the public readiness check probes
  storage and the database at most once per 5 s.
- [ ] api `caddy_logs_drop_query_strings_and_the_apollo_token` (FX1, SEC-9; audit of 23 Dec,
  A12 and round 2): no query string (unsubscribe tokens, the Exotel key and caller, searches) and
  no Apollo webhook token reaches Caddy's access log or its own (error) log; CI's lint job runs
  `scripts/check-caddy.ps1` against the real Caddy, also with the API stopped (Caddy's own 502);
  api `logs::no_query_string_or_apollo_token_in_the_api_log` and
  `ops::tests::the_apollo_token_is_masked_in_the_request_log` for the API's own log. After the release: `deploy.md`, "Access logs: after the 23 Dec fix".
- [ ] api `admin_clears_sign_in_lock`: an Admin's "Clear sign-in lock" resets it, and is audited
  (`user.sign_in_lock_cleared`).
- [ ] api `control_characters_in_path_or_query_are_422`: control characters in the path or query are
  refused on every method.
- [ ] api `data_export_refuses_cross_site` and `erasure_drops_live_exports_of_their_projects`: the
  personal-data export is guarded, and an erasure deletes the decision-history exports it touches.
- [ ] api `admin_redacts_one_note_after_erasure`: a single agreement note can be removed on its own.

## 3. Request and cookie guards (H6, api `security.rs`) (verify after merge)

- [ ] `cross_site_post_refused`: a non-GET `/api/` request with `Sec-Fetch-Site: cross-site` gets 403 `cross_site`.
- [ ] `same_origin_post_allowed`: `same-origin` and `none`, or `Origin == APP_ORIGIN` when the header is absent, pass.
- [ ] `bodyless_posts_covered`: preview start, resend, sign-out and preview exit are guarded too.
- [ ] `api_responses_are_no_store`: `/api/*` responses without `Cache-Control` get `no-store`.
- [ ] `session_cookie_is_host_prefixed`: the session cookie is `__Host-` prefixed (Secure, Path=/, no Domain).
- [ ] `nul_in_any_json_string_is_422`: a NUL byte in any JSON string is refused, over a table of 10 routes.
- [ ] `google_email_domain_must_match`: a Google token whose email is outside the allowed domain is refused.
- [ ] `google_iat_in_future_refused`: a token issued in the future is refused.
- [ ] `jwks_with_unknown_key_type_still_works`: an unknown key type in the JWKS does not break sign-in.
- [ ] Web: `sign-in.spec.ts` passes with the renamed cookie (no stale cookie name left in
  `hooks.server.ts` or `web/tests/e2e/stack.ts`).

## 4. Abuse limits and the correction path (H4) (verify after merge)

- [ ] db `record_limit.rs`: recording decisions on behalf of clients is capped at 30 per hour per
  recorder (index `on_behalf_records_recorder_idx`); bursts are logged in `app.ops_record_bursts`.
- [ ] api `record_limit.rs`: the 429 `rate_limited` comes before the handler; `schedule/change`,
  exports and privacy actions have their own buckets.
- [ ] `docs/operations/correcting-recorded-decisions.md` exists and the audit viewer links to it.

## 5. Personal data (H5, merged)

- [ ] Erasure logs one `erasure` ledger row from inside `app.privacy_erase_user`; the rewrite lives
  in owner-only cores that `privacy_reapply()` replays (H5-R2).
- [ ] Notes and logs: personal data is out of logs and covered by export and erasure; see
  `docs/operations/personal-data.md`.
- [ ] Erasure guards: nobody erases themselves, nobody erases someone with more access, the last
  Admin cannot be erased (`cannot_erase_self`, `last_admin`, `confirm_mismatch`).
- [ ] After a restore of an older dump, `privacy_reapply` runs and the person is still erased
  (stack rehearsal step, G1).

## 6. Audit viewer and export (H2, H3, merged)

- [ ] The audit viewer is studio-only; clients cannot read it (RLS).
- [ ] Export of a project's decision history is permission-gated (`history.export`, Leads and Admins)
  and logged.
- [ ] `audit_target_types_are_mapped`: any new audit target type from Plans 6 and 7 fails the build
  until it is mapped.

## 7. Secrets and deploy (H1, H8)

- [ ] `scripts/secret-scan.ps1 -Paths .` is clean and `ci-secret-scan.ps1` runs in CI.
- [ ] `check-compose.ps1` passes; the API container holds no owner credentials
  (`MIGRATOR_DATABASE_URL` is used only by `migrate` and `bootstrap`).
- [ ] The browser-test endpoints are absent in release builds (feature not compiled in).
- [ ] `provision.sh --check` is clean: firewall (22, 80, 443 only), unattended upgrades, Docker log rotation.
- [ ] `curl -I https://<APP_HOST>` shows HSTS, CSP and `nosniff`; `http://` redirects.
- [ ] Media bucket private, CORS exactly `https://<APP_HOST>`, 30-day hidden-file lifecycle
  (`b2-bucket.ps1 -Check`); backup bucket private with no CORS.

## 8. Monitoring role (H7)

- [ ] The `xp_ops` role (watchdog) has no table privileges and only the function grants listed in
  migration 0031 (db `ops::ops_role_can_only_execute_ops_functions`); the watchdog cannot read
  project data, people or the audit log. The compose service has no ports, no volumes, a read-only
  root and is not on the render network (`check-compose.ps1`).
- [ ] No alert text carries a note, a comment or a client name (api `watchdog::bursts_link_prefilters_audit_and_the_text_has_no_notes`).
- [ ] Admin alerts cannot be muted and ignore quiet hours (F-R5); `alerts.receive` is held by Admins only.

## 9. Notifications and client-facing data (Plans 6 and 7) (verify after merge)

- [ ] Plan 7: the notifier connects as `xp_notifier` with `NOTIFIER_DATABASE_URL`; stand-in senders
  are refused on a public origin (`stand_in_provider`) unless `ALLOW_FAKE_PROVIDERS`.
- [ ] Plan 7: a send's payload never holds an address; contacts are read fresh at delivery.
- [ ] Plan 6: a client cannot see artist names; the contact card shows the Lead's name and an Email
  button only; `app.project_contact` returns `(display_name, email)` only (tested).
- [ ] Plan 6: `projects_contact_guard` refuses a client changing `contact_user_id`.
- [ ] Plan 6 gap carried here: a client full-table select on `projects` exposes `contact_user_id` in
  raw SQL (the API never selects it). Same class as the residual below.

## Residual risk (accepted)

- [ ] **H6 ruling (a), re-confirmed by the G2 security reviewer.** A client database context can read
  the opaque studio user ids in `recorded_by` and `actor_id` (and the decider and sender columns of
  plans and date changes) with raw SQL. It cannot resolve them to a person
  (`client_cannot_resolve_recorded_by_to_a_person`) and the API never sends them. Option (b), a
  security-barrier view, would change every client read path and was declined.
- [ ] The client "change window" write guard stops a mistaken query, not an attacker who can already
  run arbitrary SQL as the app role.
- [ ] `roles.manage` and `users.manage` are effectively Admin powers; give them only to people you
  would make an Admin.
- [ ] Backups keep an erased person's old details for up to 30 days.
- [ ] Burned-in watermarks for Confidential projects are not built (owner: after launch); the overlay
  watermark covers every review until then.
