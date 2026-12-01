# Plan 7: notifications, live updates, reminders and the daily digest

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan slice by slice. Steps use checkbox (`- [ ]`) syntax for tracking. The plan is built as **vertical slices**: one agent builds one slice end to end (domain, db, notifier, API, web, tests) on a **long-lived lane** worktree. Slices merge into `plan-07-notifications` in the order of the merge table. The model for each slice is named in its heading. **Plan 7 runs in parallel with Plans 6 and 8.** The three plans share only the files listed under "Living next to Plans 6 and 8".

**Goal:** Everyone hears about what concerns them, on the channel they chose, without being woken up or spammed, and every open page stays current without reloading. A client gets a WhatsApp message and an email when a version is ready, when the plan or a date change waits for them, when their finals are ready or taken back, and **every time the studio records a decision on their behalf**. The studio hears when feedback arrives, when the client answers, and when work is assigned to them. Reminders chase anything waiting on the client (1 working day before it is due, on the due day, then every 2 working days, at most 3 times) and stop the moment it is done or recorded. Admins and Leads get one 9 am IST summary email. Messages created between 9 pm and 9 am in the recipient's time zone wait until 9 am their time. People mute categories, WhatsApp opt-out is always honoured, and a failed WhatsApp message falls back to email. Bounces and complaints stop email to that address before SES pauses the account. Every page that shows shared data updates live over **one Server-Sent Events stream** per tab, recovers without gaps after a phone switches networks, and never tells a client anything the client may not see.

**Architecture:**
- **One pipeline, written in the business transaction.**
  - **Producers:** `AFTER INSERT` triggers on `app.audit_events` and `app.project_history` copy the rows the catalogue cares about into `app.notify_outbox`, in the same transaction as the change. A change that commits is always announced; a change that rolls back never is. The scanners (reminders, digest, double-booking) and Plan 8's admin alerts write outbox rows too, with dedupe keys.
  - **Fan-out** (new crate `notify`, run by the new `xp-notifier` service): claims outbox rows, maps each to catalogue events (`domain::notify::catalogue`), resolves recipients with `domain::can` over freshly loaded principals, composes the wording per audience (`domain::notify::wording`), and writes **in-app notices** (`app.notifications`) and **sends** (`app.notify_sends`, one per person per channel) with quiet hours, batching and preferences applied.
  - **Delivery:** claims due sends, re-checks that the message is still true, calls SES or the WhatsApp Cloud API through the existing `providers` adapters, retries transient failures with backoff, and falls back from WhatsApp to email.
  - **Webhooks:** SES bounce and complaint events (SNS, signature-verified) and WhatsApp status and inbound events (Meta, HMAC-verified) update sends, suppress addresses, and record STOP opt-outs.
- **Live updates: Server-Sent Events from the Rust API** (D21). Statement-level triggers on the shared tables write **hint rows** (`app.live_events`: project, audience, topic, subject id; never content) in the same transaction. A hub in each API process reads them with a gap-free **transaction-horizon cursor** (D23), filters them per connection by side, project and person, and streams them on `GET /api/live`. The browser refetches through the existing audience-exact endpoints. The 20 s review poll and the 60 s schedule refresh become slow fallbacks.
- **Least privilege:** the notifier logs in as a new role **`xp_notifier`** (D29): it reads what it needs for recipients and wording, and writes only notification tables. The API never sends notifications itself.
- **One migration, 0028**, holds all of Plan 7's schema up front (Plan 4's Foundation pattern); fixes after the gate use **0029**.

**Tech stack additions:**
- New crate `crates/notify` (library plus the `xp-notifier` binary), shipped in the API image.
- Rust: `x509-cert` and `rsa` (SNS signature verification, S3); `tokio-stream` (SSE in axum, S6). Everything else is already in the workspace (`hmac`, `sha2`, `chrono-tz`, `aws-sdk-sesv2`, `reqwest`).
- Web: none. `EventSource` is native.

**Spec:** `docs/superpowers/specs/2026-11-28-xperienz-studio-portal-design.md`:
- §3 permission model ("live channels are re-authorised"), §9 notifications and access lifecycle, §10 live updates and background jobs, §14 "live-update recovery when phones switch networks", §15 time zones and the working calendar, §16 WhatsApp billing and limits and SES pause rates.

The gate's record task (G4) amends §9 and §10 with dated "Changed (Plan 7)" notes (SSE instead of Centrifugo; the event list). Until then **this plan is the authority where they disagree**.

**Binding inputs (read before Task 0):**
- `docs/superpowers/plans/2026-12-01-plans-6-8-owner-answers.md` §"Plan 7" (both channels, reminder timing, quiet hours, digest, the `deploy/.env` key names).
- `docs/superpowers/plans/2026-11-30-future-plans-notes.md` §"Plan 7" (recorded decisions, wording, source, studio side, reminders, live rules, withdrawn finals).
- "Contracts for later plans" in Plan 4 (`2026-11-30-plan-04-review.md`) and Plan 5 (`2026-11-30-plan-05-schedule.md`).
- Lane and test conventions: Plan 5's brief (`.superpowers/sdd/plan-05-schedule/agent-brief.md`). Task 0 copies it with Plan 7's lanes, ports and migration numbers.

**Plan sequence:** 1 Foundation · 2 Projects and plans · 3 Media · 3B Client decisions · 4 Review · 5 Schedule · **6 Client home (parallel) · 7 Notifications and live updates · 8 Hardening (parallel)**.

---

## How we work (owner-approved workflow, binding)

- **Vertical slices.** One agent builds one slice end to end on a long-lived lane. Never a new worktree per slice. **Never `git stash`**; save work as a WIP commit or a patch file.
- **Model per slice:** Sonnet by default; Opus only where the work is genuinely complex. In this plan: the Foundation (schema, recipient parity, triggers), the outbox and delivery engine, and live updates are **Opus**; the event catalogue, webhooks, reminders and digest, and the in-app screens are **Sonnet**.
- **Tests first.** Each slice writes its failing tests, then the code. Agents **run** their own crate modules (`cargo test -p <crate> <module>` or `--test it <module>::`) and vitest. Agents **write** Playwright specs but **do not run them**; the gate's verification pass runs every spec once.
- **One verification pass per plan** (G1).
- **Gate:** 3 reviewers (security, correctness, product) and 1 browser QA pass in parallel, then **one** fix round (schema fixes in 0029).
- **Live sending is switched on by configuration** (`NOTIFY_EMAIL`, `NOTIFY_WHATSAPP`, D13). Every automated test uses the fake senders (`CaptureEmail`, `FakeWhatsApp`). The owner runs a **manual live smoke test** (section near the end) before switching it on in production.
- **Secrets:** never read or print the values in `deploy/.env`. Use the key names only.

## Owner decisions (binding; 1 Dec 2026 answers and the 30 Nov notes)

- **Accounts:** SES and the WhatsApp Cloud API are ready; keys are in `deploy/.env` (`EMAIL_PROVIDER`, `AWS_SES_REGION`, `AWS_SES_ACCOUNT_ID`, `AWS_SES_ACCESS_KEY_ID`, `AWS_SES_SECRET_ACCESS_KEY`, `SES_FROM`, `SES_OTP_CONFIGURATION_SET`, `WHATSAPP_PROVIDER`, `WHATSAPP_OTP_TEMPLATE`, `WHATSAPP_INVITE_TEMPLATE`, `WHATSAPP_OTP_TEMPLATE_LANGUAGE`, `WHATSAPP_TOKEN`, `WHATSAPP_PHONE_NUMBER_ID`). New notification templates need Meta approval: **draft them early** (this plan drafts them; the owner submits them).
- **Channels:** WhatsApp **and** email for everyone who has both, clients and studio. People mute categories. WhatsApp opt-out is always honoured. WhatsApp failure falls back to email.
- **Reminders** for anything waiting on the client: 1 working day before due, on the due day, then every 2 working days while overdue, **at most 3 overdue reminders**. They stop the moment it is done or recorded. Never for projects without a client login.
- **Quiet hours:** messages created between **9 pm and 9 am in the recipient's time zone** are held until 9 am their time. **Sign-in codes always go at once.**
- **Daily digest:** Admins and Leads get a **9 am IST** summary email (waiting on client, overdue, at risk, due this week, decisions recorded yesterday); **skipped when there is nothing to say**.
- **Recorded decisions (30 Nov notes):**
  - Every recorded decision notifies the client side: the client people who could have made it in the portal, or, when there are none, every active client member. Nothing when the project has no client login.
  - Wording (email and WhatsApp): "Recorded on your behalf: {decision}, agreed {via phrase}, {agreed_on}. Note from the studio: "{note}". If this isn't right, reply to the studio." **Never the recorder's name.** The link lands on the project's history entry.
  - Source: derived from `project_history` rows (and audit actions with `data.on_behalf`) in the same outbox transaction.
  - Studio side: the other Leads get "Lena recorded the client's approval of the plan (agreed on a call, 30 Nov)"; the recorder is not notified.
  - Withdrawn finals notify the client people who could download them ("The studio took back Final 1: {reason}").
- **Live (30 Nov notes):** client channels carry history entries (client-safe facts only) and never logged comments before they are recorded; studio channels never carry client drafts.

## What earlier plans bind (do not re-decide)

- **Permissions:** code checks capabilities only through `domain::can`. Anything inaccessible is the identical 404. Preview-as writes are `403 preview_read_only`. New refusals are `422 {"error": code}`, each with a sentence in `web/src/lib/admin/errors.ts`. Per-audience structs leave restricted keys out.
- **Clients never see:** internal versions or files, artist names, drafts of other audiences, logged comments before recording, studio comments, snapshots, the recorder's name (Plan 3B, Plan 4 D26/D30/D38).
- **Record-on-behalf (Plan 3B):** `app.on_behalf_records`, `app.project_history` (append-only, client-safe `facts`), `domain::on_behalf::via_phrase`. History kinds today: `plan_confirmed`, `date_change_approved`, `date_change_declined`, `finals_released`, `finals_withdrawn`, `feedback_sent`, `items_approved`, `version_approved`, `extra_round_requested`, `extra_round_decided`, `review_reopened`, `changes_checked`.
- **Audit:** `db::audit::record` in the change's transaction; actions are listed in the catalogue below with the keys their `data` carries today (`data.project` on most; `studio_note.posted` uses `target_id` = project; `data.source = "schedule" | "my_work" | "client_approval"` from Plan 5).
- **Delivery records (review O-13):** sign-in codes and invitations keep their path (`api::delivery`, `app.message_deliveries`). **Plan 7 does not change it.** It only adds `reply_to`/`from`/headers fields to `EmailMessage` and a richer template method to `WhatsAppSender` (F), with the existing call sites updated mechanically.
- **Stand-in providers on a public origin** answer "sent" and deliver nothing; such a delivery is recorded as failed with `stand_in_provider` (review O3-2). The notifier follows the same rule.
- **IST:** studio dates (due days, "today", working days) are IST calendar days with the studio calendar (`db::calendar`, `domain::schedule::Calendar`). Only quiet hours use the recipient's own zone.
- **Tests:** one integration test binary per crate (`crates/<crate>/tests/it/*.rs`, each registered with `mod x;`); db tests through `with_user` as `xp_app`, role tests through `db::testing` pools; Playwright on the `chrome` channel, specs import `{ API, WEB } from './stack'` and `test.use({ baseURL: WEB })`; vitest for pure TypeScript. `openapi.json` and `schema.d.ts` are only regenerated (`npm run gen:api`).

## Decisions made while planning (ledger them as rulings; each says what changes if it is wrong)

Decisions tagged **(Qn)** depend on an open question for the owner (end of this plan). They follow the recommendation until the owner answers; the owner is asked before F starts.

- **D1 One pipeline, announced in the same transaction.**
  - `AFTER INSERT … FOR EACH ROW` triggers on `app.audit_events` (only for actions in `app.notify_audit_actions()`) and on `app.project_history` (every kind) insert one `app.notify_outbox` row each and `pg_notify('xp_notify', '')`.
  - **The triggers interpret nothing.** They copy `action`/`kind`, `data`/`facts`, actor, `on_behalf_id`, `subject_id`, the instant (`new.at`, the injected clock) and a project id from `app.notify_try_uuid(data->>'project')`, else `target_id` when `target_type = 'project'`. They never raise on odd data, so a notification bug can never block a business write. All interpretation happens in the fan-out.
  - Scanners and alerts insert outbox rows with a `dedupe_key` (unique per studio), so re-running a scan is harmless.
  - The Rust list `domain::notify::catalogue::AUDIT_ACTIONS` and the SQL function must be equal (test `catalogue_actions_match_trigger_list`).
  - *If wrong (triggers prove too slow):* the same rows are written by `db::audit::record` and `db::history::append`; one call each.
- **D2 Where wording comes from.**
  - **Client-facing** text uses only client-safe values: `project_history.facts`, the on-behalf record (`via`, `agreed_on`, `note`), and fields read fresh at fan-out that the client already sees (project name, milestone name, client version number, due dates, file labels of shared or released versions, date-change reasons, extra-round decline reasons, withdrawal reasons, studio notes marked for the client). **Never audit `data`, never a studio person's name** (the project contact of Plan 6 excepted, as email Reply-To only).
  - **Studio-facing** text may use audit `data` and studio names.
  - Each event has one source (the catalogue's Source column), so a decision that writes both an audit row and a history row is announced once per audience.
- **D3 Recipients by capability, evaluated in Rust.**
  - The notifier loads the **principals** of a project's candidates (active studio users whose role reaches the project; active client members) through `db::notify_side::principals_for_project`, a definer read of exactly what `db::principal_loader::load_principal` reads, then asks `domain::can` (and `domain::review::client_powers` for "may send"). Parity test `principals_match_principal_loader` builds both for every fixture user.
  - Rules (`notify::recipients::Who`): `ClientHolders(cap)`, `ClientSenders` (`client_powers().send`), `ClientDeciders(kind)` (holders of the cap that decision needs; **else every active client member**), `ClientAll`, `StudioHolders(cap)`, `MilestonePeople(m)` (whole-milestone assignees and its tasks' assignees), `User(id)`, `StudioGlobal(cap)`.
  - Always excluded: the actor of the change, the recorder of a recorded decision, inactive or deactivated people, freelancers past their end date, preview sessions (never a recipient), invited-but-not-accepted members.
  - A project with **no active client member** produces no client notifications and no reminders.
  - **Studio recipients of project events are everyone who could act on it** (Leads and Admins reach every project), each able to mute categories. **(Q2)**
  - *If wrong (only the project contact):* `StudioHolders` gains a filter by Plan 6's project contact; one function.
- **D4 Channels.**
  - **In-app** for every event except the digest, for every recipient (it is the record of what was said; not mutable).
  - **Email** and **WhatsApp** per the catalogue's channel columns and the person's preferences. WhatsApp needs a phone, no opt-out, an approved template (`NOTIFY_WHATSAPP=on`) and room under the daily limit (D17).
  - Low-urgency events are in-app and email only (catalogue), to keep WhatsApp for things that need attention and to control cost (§16).
  - *If wrong:* one column per event in `catalogue.rs`.
- **D5 Categories and mutes.**
  - Categories (`domain::notify::catalogue::Category`), each with a per-channel switch on the person's settings page:
    - client: `reviews`, `plans_dates`, `rounds`, `delivery`, `recorded_for_you`, `studio_notes`, `reminders`, `progress`;
    - studio: `feedback`, `client_answers`, `my_work`, `team_recorded`, `client_delays`, `clashes`, `digest` (email only), `admin_alerts`.
  - `recorded_for_you` and `admin_alerts` keep **at least one channel** on: the UI disables the last remaining switch with the sentence "We always tell you about decisions recorded for you" / "Alerts always reach you on at least one channel". The API refuses the rest as `422 last_channel`.
  - Defaults: everything on. No row in `app.notify_prefs` means on.
- **D6 WhatsApp opt-out and consent.**
  - A person turns WhatsApp off with one switch (all categories), or replies **STOP** (also "stop", "unsubscribe", "stop all", trimmed, any case) to the business number. Both are honoured at once and on every later send.
  - Every change is appended to `app.whatsapp_consent` (`informed`, `opted_out`, `opted_in`, `stop_received`; source `portal`, `whatsapp_reply`, `admin`).
  - **First sign-in notice** for people with a phone: "We'll send you updates about your projects on WhatsApp and by email. You can turn either off any time in Notification settings." with **OK** and **Turn off WhatsApp**. Showing it records `informed`. WhatsApp sends wait until `informed` exists (a person who never signed in since Plan 7 gets email only until they do).
  - Re-subscribing after STOP happens only in the portal (`opted_in`).
  - *If wrong (no notice needed):* drop the gate in `channel_available`; the consent table stays.
- **D7 Fallback.**
  - A WhatsApp send that ends **failed** (a final rejection, retries exhausted, a `failed` status webhook, or skipped for opt-out, no phone, no consent, templates off, or the daily limit) creates an **email fallback** for the same event and person, unless an email for that event and person already exists or is sent.
  - The fallback **ignores the email mute** for that category (WhatsApp was the channel the person chose for it), but never a suppressed address (D15).
  - No email address and no WhatsApp: in-app only, and the person's settings page says "We can't reach you outside the portal".
  - Email never falls back to WhatsApp (they already get WhatsApp when it is on).
- **D8 Quiet hours.**
  - `domain::notify::quiet::release_at(created, tz)`: created at a local time in `[21:00, 09:00)` → the next 09:00 local (DST-safe through `chrono-tz`), else at once.
  - Applies to email and WhatsApp sends; **in-app notices and live updates are never held**.
  - Not affected: sign-in codes and invitations (their Plan 1 path, unchanged; an invitee has no known time zone yet). Admin alerts: **(Q3)**, default bypass.
  - Held sends re-check relevance at release (D11), and same-batch items merge while held (D10).
- **D9 Time zone.**
  - `app.notify_profiles.time_zone` (IANA name) and `time_zone_source` (`browser` | `manual`).
  - The web sends `Intl.DateTimeFormat().resolvedOptions().timeZone` with `PUT /api/me/time-zone {tz, source:"browser"}` once per session when it differs and the source is not `manual`. The settings page sets it manually.
  - Unknown or invalid → **IST** (`domain::clock::studio_tz`).
- **D10 Batching.**
  - **One message per review round:** `FeedbackArrived` comes from `round.sent` (one row per round) and is deduped by round; comments inside a round never produce their own message.
  - **Windows:** `AssignedToYou` and `DatesChanged` batch per (person, project) for **10 minutes** (Plan 5 contract). A new item joins an open batch (`held` or `queued` with `send_after > now + 30 s`) by `batch_key`; the send's `batch_count` grows and its wording switches to the counted form ("3 changes assigned to you"). Otherwise a new send starts with `send_after = max(created + 10 min, quiet release)`.
  - In-app notices are written per item and grouped in the list by the same key (UI), so nothing is lost.
- **D11 Relevance at send time.** Just before calling a provider, `notify::relevance::still_true(conn, send)` re-reads the subject. A send that is no longer true is `cancelled` with a reason (in-app notice stays):
  - `ReviewReady`: the version is still shared and its review still with the client.
  - `PlanSent`: the plan is still Sent (same snapshot).
  - `DateChangeRequested`: the request is still pending (a recorded one is approved in the same transaction, so it is cancelled before it goes; the client gets `RecordedForYou` instead).
  - `Reminder`: the item is still waiting (not done, not recorded).
  - `StudioNote`: that note is still the current one.
  - `AssignedToYou`: the person is still the assignee of at least one batched item (the count is recomputed).
  - Everything else (decisions, releases, withdrawals, alerts) is always true.
  - Also re-checked: the recipient is still active and still on the project; the category and channel are still on.
- **D12 Delivery engine.**
  - **Claim:** `for update skip locked` on due sends (`status = 'queued' and send_after <= now`), set `sending` with a fresh `lease_token` and `lease_expires_at = now + 60 s`, commit. Call the provider **outside** any transaction. Write the result in a new transaction **fenced by the lease token**.
  - **Idempotency:** every send has `idempotency_key = "{outbox}:{event}:{user}:{channel}"` (unique). Neither SES nor the Cloud API deduplicates for us, so a crash between the provider call and the result commit can repeat a message once: a send whose lease expired in `sending` returns to `queued` with `attempts + 1` and the error `lease_lost`. **At least once, at most two copies; documented.**
  - **Retries:** transient errors (`ProviderError::is_transient`) wait 1 min, 5 min, 30 min, 2 h, 6 h (6 attempts in all), then `failed`. A rejection is `failed` at once. A held-then-retried send is never re-held by quiet hours (it was created earlier; it goes when due).
  - **Throughput:** at most `NOTIFY_SEND_CONCURRENCY` (default 4) provider calls at once; email at most `SES_NOTIFY_MAX_PER_SECOND` (default 5, under the SES account rate).
  - **Statuses:** `held` → `queued` → `sending` → `sent` → (`delivered`, from webhooks) | `failed` | `cancelled` | `skipped` (with `skip_reason`: `muted`, `opted_out`, `no_consent`, `no_address`, `suppressed`, `channel_off`, `daily_limit`, `email_paused`).
- **D13 Live sending is configuration.**
  - `NOTIFY_EMAIL=on|off` and `NOTIFY_WHATSAPP=on|off`, both **default `off`**. Off: sends are `skipped` with `channel_off` (WhatsApp off then falls back to email per D7); in-app still works.
  - `EMAIL_PROVIDER`/`WHATSAPP_PROVIDER` keep choosing the real or fake adapter, exactly as for sign-in codes. On a public origin with a stand-in provider and `ALLOW_FAKE_PROVIDERS=1`, sends are `failed` with `stand_in_provider` (O3-2), never "sent".
  - The notifier refuses to start with `NOTIFY_WHATSAPP=on` and `WHATSAPP_PROVIDER=meta` unless every template name in `domain::notify::templates::ALL` is listed in `WHATSAPP_APPROVED_TEMPLATES` (comma-separated), so an unapproved template can never be called in production. Tests use the fake.
- **D14 SES separation.**
  - Sign-in codes keep `SES_FROM` and `SES_OTP_CONFIGURATION_SET`. Notifications use **`SES_NOTIFY_FROM`** (a separate sending subdomain, for example `updates@mail.<domain>`, with its own DKIM) and **`SES_NOTIFY_CONFIGURATION_SET`**. So notification bounces and complaints never touch the reputation that sign-in depends on, and pausing notification email (D15) never pauses codes.
  - Email `Reply-To`: the project contact (Plan 6) when known, else `NOTIFY_REPLY_TO` (the studio inbox).
  - Every notification email carries `List-Unsubscribe` (one-click, RFC 8058) for that category and an in-body link to settings.
- **D15 Bounces and complaints (SES → SNS → `POST /api/hooks/ses`).**
  - The endpoint accepts only messages whose `TopicArn` equals `SES_SNS_TOPIC_ARN` (account part = `AWS_SES_ACCOUNT_ID`) and whose **SNS signature verifies** (SignatureVersion 1 SHA1 or 2 SHA256; certificate URL must be `https://sns.<region>.amazonaws.com/…pem`; certificates cached 24 h). `SubscriptionConfirmation` for that topic is confirmed by fetching its `SubscribeURL` (same host rule). Anything else is `403` with nothing done.
  - **Permanent bounce** or **complaint**: the address is suppressed (`notify_profiles.email_suppressed_at`, `email_suppressed_reason`), pending email sends to it are `skipped`/`suppressed`, the person sees "Emails to a@b.com bounced. Check the address with the studio." on their settings page, and the people page shows it to `users.manage`. Transient bounces are recorded only.
  - **Delivery** events mark sends `delivered` by provider message id.
  - **Rate guard:** over the last 30 days of notification email (minimum 200 sends), a bounce rate **≥ 5%** or a complaint rate **≥ 0.25%** (half of SES's 10% / 0.5%) **pauses notification email** studio-wide (`app.notify_channel_state`), raises an admin alert (WhatsApp and in-app, not email), and shows a banner on `/admin/notifications`. An Admin resumes it with "Resume notification email" (`settings.manage`, audited). Sign-in codes are never paused.
- **D16 WhatsApp webhook (`GET/POST /api/hooks/whatsapp`).**
  - `GET` verification answers `hub.challenge` only when `hub.verify_token` equals `WHATSAPP_WEBHOOK_VERIFY_TOKEN`.
  - `POST` bodies must carry a valid `X-Hub-Signature-256` (HMAC-SHA256 with `WHATSAPP_APP_SECRET`, constant-time compare) or get `403`.
  - **Statuses:** `sent`/`delivered`/`read` update the send; `failed` ends it as failed and triggers the D7 fallback; error 131026 (undeliverable) also sets `whatsapp_unreachable_at` so later sends skip WhatsApp until the person changes their number or 30 days pass.
  - **Inbound text:** STOP words → opt-out (D6). No confirmation message is sent (free-form replies are not part of this product); the person's settings page shows WhatsApp off with "You replied STOP on WhatsApp". Any other inbound text is **forwarded by email** to the sender's project contacts, else `NOTIFY_REPLY_TO`, with "WhatsApp from {client name} ({project names}): {text}" and an in-app notice to the same studio people. **(Q4)** No auto-reply.
- **D17 WhatsApp cost and limits (§16).**
  - A rolling 24 h count of **unique WhatsApp recipients**; at 90% of `WHATSAPP_DAILY_UNIQUE_LIMIT` (default 250, the starting tier) new recipients are skipped with `daily_limit` (falling back to email) and one admin alert per day is raised. People already messaged in the window keep getting WhatsApp.
  - The digest is email only; low-urgency events have no WhatsApp (D4).
- **D18 Reminders (S4; owner rule).**
  - **What waits on the client** (`notify::waiting::client_waiting`), per project with at least one active client member, from the Plan 4 contract sources: a review the client holds (`ReviewState::WithClient`; due = the version's `feedback_due_on`), a Sent plan, and a pending date-change request.
  - **Due day:** reviews use `feedback_due_on`. Plans and date-change requests have no due date today: **due = 2 working days after the IST day it was sent (Q1)**.
  - **Steps** (`domain::notify::remind::step_for`): `DayBefore` (the working day before the due day), `DueDay` (the due day, or the next working day if it is not one), `Overdue(1..=3)` (every 2 working days after the due day). Reminders go only on working days. A step on or before the day the item started waiting is skipped (no reminder the same day as the original message).
  - **Recipients:** the people who can act (`ClientSenders` for reviews, `ClientHolders(plan.confirm)`, `ClientHolders(date_change.decide)`), else every active client member.
  - Scanned daily at **09:30 IST** (catch-up on start if the day's scan is missing); each reminder is an outbox row with `dedupe_key = "reminder:{kind}:{subject}:{step}"`. Quiet hours then hold it until 9 am for recipients elsewhere. Relevance is re-checked at send time (D11), so a review approved or recorded at 09:00 is never reminded.
  - *If wrong (other due rules):* one function, `notify::waiting::due_for`.
- **D19 Daily digest (S4).**
  - Recipients: active studio users holding the new capability **`notify.digest`** (built-in Lead and Admin), email only, category `digest` (mutable).
  - Built at **09:00 IST on studio working days (Q6)** with `dedupe_key = "digest:{user}:{date}"`; per recipient, over the projects they can see:
    - **Waiting on the client** (turn = Client, with how long and the due day);
    - **Overdue** (client-facing milestones past their due day; client feedback past due);
    - **At risk** (studio health At risk or Late);
    - **Due this week** (agreed dates and review due days, Monday–Sunday IST);
    - **Decisions recorded yesterday** (on-behalf history rows with `recorded_at` on the previous IST day, with who recorded them).
  - **Skipped when all five sections are empty** (no send row; the scan records the skip in the ledger log line only).
- **D20 In-app notices (S5).**
  - A bell in the header with the unread count ("99+" above 99; an accessible name "Notifications, 3 unread"), a popover with the latest 10, and `/notifications` with paging (30 per page), "Mark all as read", category filter and grouping by batch key.
  - Every notice links through **`/n/{id}`**: the API returns the deep link only when the caller may open the target (else the identical 404), and marks the notice read when the caller is its recipient. **Links never sign anyone in**: a signed-out visitor goes through sign-in and returns. Emails and WhatsApp buttons use the same `/n/{id}`.
  - Retention 90 days.
- **D21 Live updates: Server-Sent Events from the API (not Centrifugo, not WebSockets).**
  - Traffic is one-way (writes already go through REST with `mutate()`), so a bidirectional socket buys nothing.
  - SSE is plain HTTP on the one origin: Caddy proxies it with no new service, port, secret or token endpoint; the session cookie authenticates it with the same `Authed` extractor; the CSP stays `connect-src 'self'`; HTTP/2 and HTTP/3 multiplex it, so per-tab streams cost nothing extra.
  - `EventSource` reconnects by itself and sends `Last-Event-ID`, which is exactly the resume point the gap-free cursor (D23) needs.
  - Centrifugo (spec §10) would add a container, a token-signing secret, a second history store to keep consistent with Postgres, and its own re-authorisation path. Its strengths (100k+ connections, presence, client publishing) are not needed by one studio.
  - *If wrong (scale or bidirectional needs later):* `live_events` stays the source; a Centrifugo publisher reads the same cursor. The browser side is one module.
- **D22 Live hint rows, written by triggers.**
  - **Statement-level** `AFTER INSERT`, `AFTER UPDATE` and `AFTER DELETE` triggers (three per table: Postgres allows transition tables for one event per trigger) with `REFERENCING NEW TABLE`/`OLD TABLE` collapse a statement into one row per (project, audience, topic, subject), with `on conflict do nothing` on `(txid, project_id, audience, user_id, topic, subject_id)`, and `pg_notify('xp_live', '')`.
  - **Payload is a hint only:** topic, project id, subject id. Never names, bodies, statuses or dates. The browser refetches through the audience-exact endpoints, which already decide what each side sees.
  - **Audience rules** (`app.live_comment_audience(side, status)` and the trigger table in F):
    - client draft (`side='client' and status='pending'`) → `client` only; logged (`status='logged'`) → `studio` only; studio comment (`side='studio'`) → `studio` only; otherwise `both`. An update emits for the audiences that can see the **new** row (and, for a delete, the old row), so recording a logged comment (logged → open) emits `both`, and editing a draft emits `client` only;
    - client conflict flags involving a draft → `client`; studio flags → `studio`; others `both`;
    - versions: internal → `studio`; shared → `both`; files and renditions follow their version;
    - milestones → `both` (clients see names and statuses on the progress line); tasks, assignees, comment assignments, delay flags, snapshots → `studio`;
    - rounds, approvals, approval requests, plan snapshots, date-change requests, project history, studio notes → `both`;
    - `notifications` inserts → `user` (the recipient), topic `notices`; assignee and comment-assignment changes also → `user` (topic `work`) for the people concerned;
    - project members, roles, role capabilities, studio memberships, user status → `user` rows with topic `access` for each person affected.
  - Retention 24 h (deleted by the notifier's maintenance).
- **D23 Gap-free cursor: the transaction horizon.**
  - Every hint row stores `txid xid8 default pg_current_xact_id()`.
  - A reader takes one snapshot and reads rows with `txid >= :from and txid < pg_snapshot_xmin(pg_current_snapshot())`, ordered by `(txid, id)`; the new cursor is that `xmin`. Every transaction below `xmin` has finished, so the set below it can never grow later: **no event is skipped, whatever the commit order**. Duplicates across a reconnect are harmless (hints are idempotent).
  - The cost is latency: a long-running transaction holds the horizon back. Requests are bounded by `REQUEST_TIMEOUT_SECS` (30 s); `idle_in_transaction_session_timeout` is already short on `xp_app`'s pool (the builder checks and ledgers it; if unset, 0028 sets it for `xp_app` to `60s`).
  - Wire cursor: `h.<xid8 decimal>`, opaque to the browser. A cursor older than the oldest retained row → `event: reset`.
- **D24 Recovery after network switches (§14).**
  - **Server:** `retry: 3000`; a `: ping` comment every **25 s**; each event batch is sent with `id:` = the batch's **start** cursor and closed by `event: sync` with `id:` = the new cursor, so a stream cut mid-batch resumes at the start of that batch.
  - **Browser** (`web/src/lib/live/connection.svelte.ts`): a watchdog closes and reopens when nothing (ping included) arrived for **45 s**; reconnects at once on `online` and when the tab becomes visible; after an `EventSource` error it backs off 1, 2, 4, 8, 16, 30 s (±20% jitter); it reopens with the last `sync` cursor as `?after=` (EventSource cannot set headers on a manual reopen) and the server accepts `Last-Event-ID` or `after`.
  - On `reset`, the page refetches everything live-bound (`invalidateAll()` and the review store's full reload).
  - **Fallback polling stays** at a slower pace while live is healthy (review comments every 5 min, schedule every 5 min) and returns to the old pace (20 s, 60 s) while disconnected for more than 30 s.
  - After 30 s disconnected, a small status line says "Offline: changes will appear when you're back online" (`role="status"`).
- **D25 Re-authorisation (§3, §9).**
  - Each connection's subscription (side, visible projects, `schedule.view_all`) is rebuilt from `load_principal` **every 60 s** and at once on an `access` hint for that person.
  - If the session is gone, expired or the person deactivated: `event: signed_out`, close. The browser goes to sign-in. Deactivation and removals therefore end live access within a minute.
  - Preview sessions get the previewed person's stream (read-only by nature).
  - Limits: 10 open streams per person (the eleventh closes the oldest), 2,000 per API process (`503 live_busy` beyond).
- **D26 Web wiring.**
  - `web/src/lib/live/topics.ts` maps a hint to SvelteKit dependency keys; `LiveInvalidator.svelte` (in the app layout) debounces 250 ms and calls `invalidate(key)` for each.
  - Keys: `comments` → `app:comments`, `app:feedback`; `versions`, `review` → `app:versions`, `app:feedback`; `project`, `planning`, `history` → `app:project:{p}`, `app:history:{p}`, `app:home`; `schedule`, `planning`, `work` → `app:schedule`, `app:work`; `notices` → `app:notices`.
  - Pages that use stores (review comments, schedule window, My work) also subscribe through `onLive(topics, fn)` and call their existing `refresh()`.
  - Plan 6's pages declare `depends('app:home')`, `depends('app:project:' + id)` and `depends('app:history:' + id)` (contract).
- **D27 Privacy and retention.**
  - Logs never contain a recipient address, phone or message text (the providers already reduce errors to codes).
  - A send's composed `payload` is nulled when it reaches a final status; metadata stays 90 days, notices 90 days, outbox rows 30 days, live hints 24 h, provider webhook events 30 days, consent history for the life of the account.
  - Plan 8's personal-data export and deletion include `notify_profiles`, `notify_prefs`, `whatsapp_consent`, `notifications` and `notify_sends` (contract).
- **D28 Two new capabilities** (catalogue 44 → 46; 0028 grants them to the existing built-in roles):
  - `notify.digest` "Receive the daily studio summary", group "Notifications", `StudioOnly`, not mutating, studio-global. Lead and Admin.
  - `alerts.receive` "Receive system alerts", group "Notifications", `StudioOnly`, not mutating, studio-global. **Admin only** (added to Lead's exclusion list in `db::roles`).
- **D29 The notifier service and its role.**
  - Binary `xp-notifier` (crate `notify`), built into the API image, run as compose service `notifier` (`command: ["xp-notifier"]`), one instance (several are safe: every claim is skip-locked and every scan deduped).
  - Database role **`xp_notifier`** (created by the init scripts like `xp_worker`; 0028 refuses to run without it): `select` on the tables it reads for recipients and wording (users, client_users, studio_memberships, project_members, roles, role_capabilities, projects, milestones, tasks, milestone_assignees, versions, files, version_items, rounds, comments **only `side='client' and status not in ('pending','logged')` or studio rows**, comment_assignments, approvals, approval_requests, plan_snapshots, date_change_requests, client_delay_flags, studio_notes, on_behalf_records, project_history, working_calendar, holidays, audit_events), each through a `notifier_select` policy; `select, insert, update, delete` on the notification tables only. **No** rights on sessions, OTP tables, invitations or jobs.
  - Healthcheck: a heartbeat file touched while the loops make progress (the worker's pattern); `xp-notifier healthcheck`.
- **D30 Migration 0028 holds all of Plan 7's schema up front**; slices write no migration. 0029 is the fix round's. 0028 references nothing created by 0026/0027 (Plan 6) or 0030/0031 (Plan 8).
- **D31 Wording rules.**
  - Client messages speak to "you", name the project and the milestone, use the client's version number ("V3"), and dates as "Tue 2 Dec" (IST calendar dates; no times except quiet-hours-independent "today"/"tomorrow").
  - Words: "rounds" (never "cycles"), "the studio", "on your behalf", "changes" for comments, "client date" in studio text. Never "override", "proxy", "force".
  - Studio messages start with the project **code** ("LUM: round 2 arrived on Lighting V3").
  - WhatsApp parameters are cleaned by `domain::notify::params::wa_param` (newlines and tabs to spaces, at most 3 spaces in a row, trimmed, at most 300 characters with "…"), because Meta rejects parameters with newlines or long runs of spaces.
- **D32 Test seams.**
  - The engine takes `now` and the senders as arguments; tests use `FixedClock`, `CaptureEmail` and `FakeWhatsApp`.
  - Test endpoints (feature `test-endpoints`): `POST /api/test/notify/drain {now?}` runs fan-out and delivery until nothing is due at `now` and returns the reports; `GET /api/test/notify/sent?to=` returns the captured emails and WhatsApp messages for an address or phone; `POST /api/test/notify/notice` seeds a notice (S5 before S1 lands); `POST /api/test/live/emit` is **not** provided (live tests use real writes).

## The event catalogue

Recipients use D3's rules (actor and recorder always excluded). Channels: **A** in-app, **E** email, **W** WhatsApp (template in brackets). Batch: per round unless stated. Every link goes through `/n/{id}` to the target shown.

### Client side

| Event | Source (outbox) | Recipients | Category | Channels | Wording (in-app title = email subject; body) | Target |
|---|---|---|---|---|---|---|
| `ReviewReady` | audit `version.shared` (dedupe `shared:{version}`) | `ClientSenders` ∪ `ClientHolders(version.approve)`, else all | reviews | A E W [`xp_review_ready`] | "{Project}: {Milestone} V{n} is ready for your review" · "Please send your feedback by {Tue 2 Dec}." | review page |
| `PlanSent` | audit `plan.sent` | `ClientHolders(plan.confirm)`, else all | plans_dates | A E W [`xp_plan_ready`] | "{Project}: the plan is ready for you to confirm" (an update: "an updated plan is ready…") · "Check the dates and confirm the plan." | project plan |
| `DateChangeRequested` | audit `date_change.requested` | `ClientHolders(date_change.decide)`, else all | plans_dates | A E W [`xp_date_change_request`] | "{Project}: the studio asks to move {Milestone} to {new}" · "Now {old}. Reason: "{reason}". Approve or decline it in the portal." | project requests |
| `ExtraRoundDecided` | history `extra_round_decided` (studio actor) | `ClientSenders`, else all | rounds | A E W [`xp_extra_round_decided`] | approved: "{Project}: your extra round on {Milestone} is approved" · declined: "{Project}: the studio declined the extra round on {Milestone}" · "Reason: "{reason}"." | review page |
| `RoundNotCounted` | audit `round.not_counted` | `ClientSenders`, else all | rounds | A E | "{Project}: round {n} won't count toward your {limit} rounds" · reason only when the client's round history already shows it (the builder checks the client round shape) | review page |
| `ReviewReopened` | history `review_reopened` | `ClientSenders`, else all | reviews | A E | "{Project}: the studio reopened the review of {Milestone}" | review page |
| `FinalsReleased` | history `finals_released` | `ClientHolders(final.download)` | delivery | A E W [`xp_finals_ready`] | "{Project}: your final files are ready to download" · "{label}." | Delivery page |
| `FinalsWithdrawn` | history `finals_withdrawn` | `ClientHolders(final.download)` | delivery | A E W [`xp_finals_withdrawn`] | "{Project}: the studio took back {label}" · "The studio took back {label}: {reason}." | project page |
| `RecordedForYou` | history row with `on_behalf_id` (any kind) | `ClientDeciders(kind)` (table below), else all; nothing without a client login | recorded_for_you (≥ 1 channel) | A E W [`xp_recorded_for_you`] | "{Project}: recorded on your behalf" · **"Recorded on your behalf: {decision}, agreed {via phrase}, {agreed_on}. Note from the studio: "{note}". If this isn't right, reply to the studio."** | history entry |
| `StudioNote` | audit `studio_note.posted` with `data.send_to_client = true` and `cleared = false` (Plan 6 contract) | `ClientAll` | studio_notes | A E W [`xp_studio_note`] | "{Project}: a note from the studio" · ""{note}"" | project page |
| `MilestoneDone` | audit `milestone.status` with status `done`, milestone not internal and not review (review ends by approval, delivery by release) | `ClientAll` | progress | A | "{Project}: {Milestone} is done" | project page |
| `Reminder` | scanner (D18) | per item (D18) | reminders | A E W [`xp_reminder`] | "{Project}: {what} is due tomorrow" / "…is due today" / "…was due {Tue 2 Dec}"; what = "your feedback on {Milestone} V{n}" \| "confirming the plan" \| "the date change for {Milestone}" | the item |

`ClientDeciders(kind)` and the `{decision}` phrase per recorded history kind:

| History kind | Who could have made it | `{decision}` |
|---|---|---|
| `plan_confirmed` | `plan.confirm` | "confirmation of the plan for {Project}" |
| `date_change_approved` | `date_change.decide` | "approval of moving {Milestone} in {Project} to {date}" |
| `date_change_declined` | `date_change.decide` | "decline of moving {Milestone} in {Project} to {date}" |
| `feedback_sent` | senders (`client_powers().send`) | "round {n} of feedback on {Milestone} V{v} in {Project} ({count} changes)" |
| `items_approved` | `version.approve` | "approval of {k} files of {Milestone} V{v} in {Project}" |
| `version_approved` | `version.approve` | "approval of {Milestone} V{v} in {Project}" |
| `extra_round_requested` | `client_powers().request_extra` | "a request for an extra round on {Milestone} in {Project}" |
| `changes_checked` | senders | "your check of the changes in {Milestone} V{v} of {Project}" |

A future recordable kind with no row here fails `every_recordable_kind_has_a_phrase` (S2), so a new decision can never go unannounced silently.

### Studio side

| Event | Source | Recipients | Category | Channels | Wording | Target |
|---|---|---|---|---|---|---|
| `FeedbackArrived` | audit `round.sent` (dedupe by round) | `StudioHolders(comment.assign)` ∪ `MilestonePeople` | feedback | A E W [`xp_feedback_arrived`] | "{CODE}: round {n} arrived on {Milestone} V{v}" · "{count} changes from {client name}." / "…recorded for the client by {name}." / "Over the limit: the client asks for an extra round." | studio review |
| `ClientApproved` | audit `version.approved`, `items.approved` | `StudioHolders(comment.assign)` ∪ `MilestonePeople` | client_answers | A E, W for `version.approved` [`xp_client_approved`] | "{CODE}: the client approved {Milestone} V{v}" / "…approved {k} of {total} files in {Milestone} V{v}" (+ "recorded by {name}") | studio review |
| `ExtraRoundRequested` | audit `extra_round.requested` | `StudioHolders(extra_round.decide)` | client_answers | A E W [`xp_extra_round_requested`] | "{CODE}: the client asks for an extra round on {Milestone}" · "Round {n} is over the limit of {limit}. Approve or decline it." | studio review |
| `PlanConfirmed` | audit `plan.confirmed` | `StudioHolders(plan.send)` | client_answers | A E W [`xp_plan_confirmed`] | "{CODE}: {client name} confirmed the plan" (recorded: "the client's confirmation was recorded by {name}") | project plan |
| `DateChangeAnswered` | audit `date_change.approved`, `date_change.declined` (not `source = client_approval`) | the requester ∪ `StudioHolders(date_change.request)` | client_answers | A E W [`xp_date_change_answered`] | "{CODE}: the client approved moving {Milestone} to {date}" / "…declined…" | project page |
| `AssignedToYou` | audit `comment.assigned` (after.assignee), `milestone.assigned`, `task.updated` with an assignee change | `User(new assignee)` | my_work | A E W [`xp_assigned`]; batch 10 min per (person, project) | "{CODE}: change {#n} on {Milestone} is yours" / "{CODE}: {k} changes are yours" / "{CODE}: {Name} is yours ({start}–{end})" | My work |
| `DatesChanged` | audit `milestone.updated`, `task.updated` whose before/after dates differ (any `source`) | the item's assignees | my_work | A E; batch 10 min per (person, project) | "{CODE}: {Name} now runs {start}–{end}" / "{CODE}: {k} of your items have new dates" (`client_approval`: "…the client agreed the new date") | My work |
| `ClientLate` | audit `delay_flag.created` | `StudioHolders(date_change.request)` | client_delays | A E | "{CODE}: client feedback arrived {d} days late" · the flag's evidence sentence | project page |
| `RecordedByColleague` | history row with `on_behalf_id` | `StudioHolders(client_decision.record)` minus the recorder | team_recorded | A E | "{Recorder} recorded the client's {decision} (agreed {via phrase}, {agreed_on})" | history entry |
| `WhatsAppReply` | WhatsApp webhook, inbound text that is not a STOP word (S3; Q4) | the sender's project contacts (Plan 6), else `NOTIFY_REPLY_TO` by email and `StudioGlobal(client_decision.record)` in-app | client_answers | A E (the email goes to the studio inbox when no contact is known) | "WhatsApp from {client name} ({project names})" · ""{text}"" | the client's project |
| `DoubleBooked` | daily scan at 09:15 IST over the next 30 days (`domain::schedule::overbookings`; dedupe `clash:{person}:{start}:{end}:{date}`) | `StudioGlobal(schedule.edit)` | clashes | A E | "{Person} is double-booked {3–5 Dec}" · the items | schedule |
| `Digest` | daily scan (D19) | `StudioGlobal(notify.digest)` | digest | E | "Studio summary, {Tue 2 Dec}" | Projects home |
| `AdminAlert` | `notify::alerts::raise` (Plan 8 and D15/D17) | `StudioGlobal(alerts.receive)` | admin_alerts (≥ 1 channel) | A E W [`xp_admin_alert`] | "Portal alert: {title}" · "{detail}" | `/admin/notifications` |
| `Test` | `POST /api/me/notify/test` | the caller | — (bypasses mutes and quiet hours) | every channel the caller has | "Test message from the Xperienz portal" | settings |

Deliberately **not** notified: drafts and anything before a send (never audited), studio comments, logged comments before recording, internal versions, uploads and processing, invitations accepted, and the actor's own actions.

## WhatsApp templates (drafts for Meta approval — **the owner submits them**)

All: category **UTILITY**, language **`en`** (`WHATSAPP_NOTIFY_LANGUAGE`), no header, footer **"Xperienz studio portal"**, one **URL button "Open"** with a dynamic suffix: `https://<APP_HOST>/n/{{1}}` (button parameter = the notice id). The button needs the final domain (Q5). Body variables are positional; each body starts and ends with fixed text (Meta refuses bodies that start or end with a variable). Samples are what Meta asks for with the submission.

| Name | Body | Sample values |
|---|---|---|
| `xp_review_ready` | Hi {{1}}, a new version of {{2}} is ready for your review: {{3}}. Please send your feedback by {{4}}. Tap the button to open it. | Asha · Lumen film · Lighting V3 · Tue 2 Dec |
| `xp_plan_ready` | Hi {{1}}, the studio has sent the plan for {{2}}. Please check the dates and confirm it in the portal. | Asha · Lumen film |
| `xp_date_change_request` | Hi {{1}}, the studio asks to move {{2}} in {{3}} from {{4}} to {{5}}. Reason: {{6}}. Please approve or decline it in the portal. | Asha · Lighting review · Lumen film · Fri 12 Dec · Mon 15 Dec · The new pack shots arrived late |
| `xp_extra_round_decided` | Hi {{1}}, your request for an extra review round on {{2}} in {{3}} was {{4}}. The details are in the portal. | Asha · Lighting · Lumen film · approved |
| `xp_finals_ready` | Hi {{1}}, the final files for {{2}} are ready to download: {{3}}. Tap the button to open them. | Asha · Lumen film · Final 1 |
| `xp_finals_withdrawn` | Hi {{1}}, the studio took back {{2}} in {{3}}. Reason: {{4}}. Your studio contact can tell you more. | Asha · Final 1 · Lumen film · A frame was missing in the 4K master |
| `xp_recorded_for_you` | Recorded on your behalf: {{1}}, agreed {{2}}, {{3}}. Note from the studio: "{{4}}". If this isn't right, reply to the studio. | approval of the plan for Lumen film · on a call · Tue 2 Dec · Asha confirmed all dates on the Monday call |
| `xp_studio_note` | Hi {{1}}, a note from the studio about {{2}}: "{{3}}". Tap the button to see your project. | Asha · Lumen film · Lighting moves to Monday because of the holiday |
| `xp_reminder` | Hi {{1}}, a friendly reminder about {{2}}: {{3}}, {{4}}. Tap the button to open the portal. | Asha · Lumen film · your feedback on Lighting V3 · due tomorrow (final merge: one body for one item or a day's list) |
| `xp_feedback_arrived` | Feedback for {{1}}: round {{2}} on {{3}} arrived with {{4}} changes. Tap the button to open the review. | LUM Lumen film · 2 · Lighting V3 · 9 |
| `xp_client_approved` | Approval in {{1}}: the client approved {{2}}. Tap the button to see it. | LUM Lumen film · Lighting V3 |
| `xp_extra_round_requested` | Extra round asked in {{1}}: the client sent round {{2}} on {{3}}, over the limit of {{4}}. Please approve or decline it. | LUM Lumen film · 4 · Lighting · 3 |
| `xp_plan_confirmed` | Plan confirmed in {{1}}: {{2}} confirmed the plan on {{3}}. Tap the button to see it. | LUM Lumen film · Asha · Tue 2 Dec |
| `xp_date_change_answered` | Date change in {{1}}: the client {{2}} moving {{3}} to {{4}}. Tap the button to see it. | LUM Lumen film · approved · Lighting review · Mon 15 Dec |
| `xp_assigned` | New work in {{1}}: {{2}} assigned to you. Tap the button to see your list. | LUM Lumen film · 3 client changes on Lighting |
| `xp_admin_alert` | Portal alert: {{1}}. {{2}} Please check the admin pages. | Backups failing · The nightly backup has failed twice in a row. |

`domain::notify::templates` holds each name, its parameter count and its body text; the test `template_bodies_match_plan` pins the bodies to this table (so the approved text and the code cannot drift), and `every_whatsapp_event_has_a_template` pins the catalogue.

## Global Constraints (in addition to Plans 1–5, which all still hold)

- **No business write path changes.** Plan 7 adds triggers and reads; it does not edit Plan 2–5 db or route files, except: `providers` (F: new fields and method), the existing `EmailMessage` constructors in `crates/api/src/routes/{auth.rs, invitations.rs}` (F: `..Default::default()`, mechanical), `crates/db/src/roles.rs` (F: Lead's exclusion list), `crates/db/src/testing.rs` (F: `notifier_pool()`), and the web stores named in S6.
- **Rules live once:** the catalogue, quiet hours, reminder steps, wording and parameter cleaning are pure functions in `domain::notify`; recipients are `domain::can` over loaded principals. The web shows labels only; it never decides who gets what.
- **Per-audience:** client notices, emails and WhatsApp texts are composed by the client branch of `compose` from D2's client-safe values only. Tests scan composed client texts of every event for the fixture's studio names, artist names, internal version labels and logged comment bodies (`client_texts_carry_no_studio_data`).
- **Locking:** the notifier never locks business rows. Claims are `skip locked` on notification tables with leases and fenced result writes.
- **Web:** Svelte 5 runes; every save through `mutate()`; dialogs from `confirmAction`/`toast`/`FormMessage`; focus returns to the trigger; the bell, notices list and settings work at 375 px without horizontal scroll; WCAG 2.2 AA; colour never the only signal.
- **Wording:** D31. UI words: "Notifications", "Notification settings", "Mute", "WhatsApp", "Email", "Quiet hours 9 pm – 9 am (your time)".
- **Test registration:** `mod` lines in `crates/{db,api,notify}/tests/it/main.rs`.
- **Migrations:** 0028 only (D30); 0029 after the gate.

## Review Focus (what the gate's reviewers must try to break)

1. **A client learns something studio-only** through a notice, an email, a WhatsApp text or a live hint: a logged comment before recording, a client draft reaching the studio, an internal version, an artist's or the recorder's name, a studio note not marked for the client, another project's ids.
   - Expected: nothing; client texts come only from D2's values; hints follow D22's audiences.
   - Tests: F `live_audiences_table`; S2 `client_texts_carry_no_studio_data`, `recorded_for_you_never_names_the_recorder`; S6 `client_stream_never_gets_studio_hints`, `studio_stream_never_gets_drafts`.
2. **A change that is never announced, or announced though it rolled back.** Kill the notifier between claim and commit; roll back a business transaction after its audit insert; run two notifiers.
   - Expected: every committed catalogue row produces its notices exactly once; a rolled-back one never does.
   - Tests: F `outbox_row_only_when_committed`; S1 `fanout_is_idempotent`, `lost_lease_is_reclaimed`, `two_notifiers_one_result`.
3. **Duplicates and spam.** Retries, re-shares, a burst of 30 assignments, a held night of messages, a reminder on the day of the original message.
   - Expected: one send per (event, person, channel); batches merge; at most two copies after a crash mid-call (documented).
   - Tests: S1 `batch_merges_within_window`, `retry_schedule`, `crash_mid_call_sends_at_most_twice`; S4 `no_reminder_on_the_first_day`.
4. **Quiet hours and time zones.** A client in Los Angeles, Auckland and IST; DST changes; a message at 20:59 and 21:00; reminders on holidays.
   - Tests: F `quiet_hours_table`, `reminder_steps_table`; S1 `held_until_nine_local`.
5. **Preferences, opt-out, suppression and fallback.** Muted categories, WhatsApp off, STOP replies, a bounced address, a complaint, no phone, no email, WhatsApp failure.
   - Tests: S1 `fallback_to_email_ignores_email_mute`, `opted_out_never_gets_whatsapp`; S3 `stop_reply_opts_out`, `bounce_suppresses_and_skips`.
6. **Forged webhooks.** Unsigned or wrongly signed SNS and Meta posts, an SNS certificate from another host, a different topic, a replayed subscription confirmation.
   - Tests: S3 `sns_rejects_forged`, `meta_rejects_bad_signature`.
7. **Stale messages.** A version unshared during quiet hours, a plan confirmed before its message goes, a recorded date change whose request message is still queued, a reminder for something recorded at 08:59.
   - Tests: S1 `relevance_cancels_stale_sends`; S4 `reminder_stops_when_recorded`.
8. **Live gaps and lingering access.** Commit out of order; reconnect after a network switch; a removed member or deactivated user keeps a stream; a client asks `after=` a studio-only cursor.
   - Tests: F `horizon_never_skips_out_of_order_commits`; S6 `resume_after_disconnect_misses_nothing`, `removed_member_stream_closes_within_a_minute`.

---

## File structure

```
crates/domain/src/notify/{mod.rs, catalogue.rs, quiet.rs, remind.rs, wording.rs, params.rs, templates.rs}   # F (S2 completes wording; S4 reminder phrases)
crates/domain/src/{lib.rs (line), capability.rs (2 rows), can.rs (CATALOGUE_ROWS 46)}                      # F
crates/providers/src/{email.rs, whatsapp.rs, lib.rs}                                                       # F: reply_to/from/headers, TemplateMessage
crates/db/migrations/0028_notifications.sql                                                                # F (all schema)
crates/db/src/notify_side.rs                                                                               # F principals_for_project and reads for the notifier
crates/db/src/notices.rs                                                                                   # F (xp_app side: notices, prefs, profiles, consent)
crates/db/src/{lib.rs (lines), roles.rs (Lead exclusion), testing.rs (notifier_pool)}                      # F
crates/notify/{Cargo.toml, src/lib.rs, src/main.rs (xp-notifier)}                                          # F skeleton; S1 runner
crates/notify/src/{config.rs, senders.rs, outbox.rs, fanout.rs, deliver.rs, relevance.rs, recipients.rs,
                   facts.rs, links.rs, maintenance.rs, runner.rs, alerts.rs}                               # F recipients/alerts · S1 engine · S2 facts/links
crates/notify/src/{waiting.rs, reminders.rs, digest.rs, clashes.rs}                                        # S4
crates/notify/src/webhooks/{mod.rs, sns.rs, meta.rs, unsubscribe.rs}                                       # S3
crates/notify/tests/it/{main.rs, outbox.rs, recipients.rs, fanout.rs, deliver.rs, catalogue.rs,
                       webhooks.rs, reminders.rs, digest.rs}
crates/api/src/routes/{notices.rs, notify_prefs.rs}                                                        # S5
crates/api/src/routes/{hooks.rs, admin_notify.rs}                                                          # S3
crates/api/src/live/{mod.rs, hub.rs, filter.rs}, crates/api/src/routes/live.rs                             # S6
crates/api/src/test_support_notify.rs                                                                      # S1 drain/sent · S5 notice seed
crates/api/src/{lib.rs, routes/mod.rs, openapi.rs, state.rs (live hub), main.rs (start hub)}               # register only
crates/api/tests/it/{notices.rs, notify_prefs.rs, hooks.rs, admin_notify.rs, live.rs, openapi.rs (list)}
web/src/lib/notify/{types.ts, labels.ts, labels.test.ts, prefs.ts, prefs.test.ts, NoticeBell.svelte,
                    NoticeList.svelte, NotifySettings.svelte, WhatsAppNotice.svelte, timezone.ts, timezone.test.ts}   # S5
web/src/routes/(app)/{notifications/+page.*, settings/notifications/+page.*, n/[id]/+page.server.ts}     # S5
web/src/routes/(app)/admin/notifications/+page.*                                                           # S3
web/src/routes/unsubscribe/+page.*                                                                         # S3 (no sign-in; token)
web/src/lib/live/{connection.svelte.ts, connection.test.ts, topics.ts, topics.test.ts,
                  LiveInvalidator.svelte, LiveStatus.svelte}                                               # S6
web/src/lib/review/store-core.ts, web/src/lib/schedule/window.svelte.ts, web/src/routes/(app)/my-work/+page.svelte  # S6 (wake + slower fallback)
web/src/routes/(app)/+layout.svelte                                                                        # S5 bell + notice · S6 invalidator + status
web/src/lib/admin/errors.ts                                                                                # one "Plan 7" block
web/src/lib/api/{openapi.json, schema.d.ts}                                                                # regenerated only
web/tests/e2e/{notify-review, notify-recorded, notify-settings, notify-reminders, notify-admin, live-updates}.spec.ts
deploy/{docker-compose.yml, .env.example, api.Dockerfile, Caddyfile, initdb/01-roles.sql,
        initdb-prod/01-roles.sh, roles/add-notifier-role.sql}, scripts/{test-db.ps1, dev-db.ps1}, web/playwright.config.ts   # F/S1/S6, shared with Plan 8
```

## Slices, models and merge order

| Slice | What (end to end) | Model | Lane | Depends on |
|---|---|---|---|---|
| **F** | Foundation: 0028 (every table, trigger, policy, role check, grants, the two capabilities); `domain::notify` catalogue, quiet hours, reminder steps, params, templates (wording stubs per event); providers extensions; `db::notify_side` principals and parity; `db::notices`; `notify` crate skeleton with `recipients` and `alerts::raise` (Plan 8 contract); `xp_notifier` role in init scripts and test harness | **Opus** | D | Task 0 |
| **S1** | Engine: outbox claim, fan-out (notices + sends, prefs, quiet hours, batching), delivery (claim, lease, provider call, retries, fallback, daily limit, stand-in rule), relevance, maintenance, runner and `xp-notifier` binary, compose service, drain/sent test endpoints; tracer events `ReviewReady` and `FeedbackArrived` end to end | **Opus** | D | F merged |
| **S6** | Live: SSE endpoint, hub (LISTEN + horizon reader + broadcast), per-connection filter and re-authorisation, Caddy route; browser connection, watchdog, backoff, invalidator, status line; wiring into review store, schedule window, My work | **Opus** | E | F merged |
| **S5** | In-app and settings: notices API and bell, `/notifications`, `/n/{id}`, settings page (categories × channels, WhatsApp switch, time zone, address status), first-sign-in WhatsApp notice, time-zone capture, test message | **Sonnet** | E | F merged (S6 merged first on lane E) |
| **S2** | Catalogue: every remaining event's routing, facts, recipients, wording (client and studio), email layout (text + HTML), links; recorded-for-you and recorded-by-colleague; Plan 6 studio-note intent | **Sonnet** | D | S1 merged |
| **S3** | Webhooks and deliverability: SNS (signature, bounce, complaint, delivery), Meta (signature, statuses, STOP, inbound forward), one-click unsubscribe, email rate guard and pause, `/admin/notifications` | **Sonnet** | D | S2 merged |
| **S4** | Reminders, digest, double-booking scan: waiting items, due rules, steps, scheduler, digest sections, skip-when-empty | **Sonnet** | E | S1 merged (S5 merged first on lane E) |

Merge order into `plan-07-notifications`: **F → (S1 ∥ S6) → S5 → S2 → (S3 ∥ S4) → gate (G1–G4)**.

**Lanes** (Task 0 confirms free ones with the Plan 6 and Plan 8 orchestrators; these are the defaults now that Plan 5 has finished with them):

| Lane | Worktree | Test DB (`scripts/test-db.ps1 -Port`) | `E2E_PORT_OFFSET` | `E2E_DB_PORT` |
|---|---|---|---|---|
| D | `../xp-lane-d` | 5571 | 600 | 5571 |
| E | `../xp-lane-e` | 5572 | 800 | 5572 |

Heavy agents across **Plans 6, 7 and 8** stay at most 3 at once. Plan 7 holds at most two. Re-run `test-db.ps1` after pulling 0028 (it creates `xp_notifier` after F).

## Concurrency and locking rules

1. **Producer:** the triggers run inside the business transaction and only insert. They take no locks beyond the insert, interpret nothing (D1), and their `pg_notify` fires at commit.
2. **Fan-out:** `notify::outbox::claim(limit)` selects `status = 'pending'` (or `leased` with an expired lease) `for update skip locked`, sets a lease (120 s), commits. Each row is then processed in **one transaction**: write notices and sends with `on conflict do nothing` on their unique keys, mark the row `done` fenced by its lease token. A crash replays the row; the unique keys make the replay a no-op for what was already written.
3. **Batch merge vs delivery claim:** a merge selects the open batch row `for update` only when `send_after > now + 30 s`; the delivery claim takes only `send_after <= now`. The two sets never overlap, so a batch is never merged into while it is being sent.
4. **Delivery:** claim (`skip locked`, lease 60 s) → commit → relevance read → provider call (no transaction) → result write fenced by lease token. A fenced-out result (lease lost) writes nothing and logs `lease_lost`.
5. **Fallback:** created in the same transaction as the WhatsApp send's final status, with `fallback_of` set and its own idempotency key (`…:email`), so it is created once.
6. **Scanners** (reminders, digest, clashes) only insert outbox rows with dedupe keys; any number of notifiers may run them.
7. **Live hub:** one reader task per API process; connections never read `live_events` except for their own catch-up from `after`, which happens **after** subscribing to the broadcast, de-duplicated by cursor.

## Timeouts, limits and budgets

| Where | Value | On exceeding |
|---|---|---|
| Outbox claim | 50 rows, lease 120 s | reclaimed after expiry |
| Send claim | 20 rows, lease 60 s; `NOTIFY_SEND_CONCURRENCY` 4 | `lease_lost` → requeued |
| Retries | 1 min, 5 min, 30 min, 2 h, 6 h (6 attempts) | `failed` → fallback |
| Email rate | `SES_NOTIFY_MAX_PER_SECOND` 5 | waits |
| WhatsApp unique recipients | 90% of `WHATSAPP_DAILY_UNIQUE_LIMIT` (250) per rolling 24 h | `daily_limit` → email, alert once a day |
| Batch window | 10 min (`AssignedToYou`, `DatesChanged`) | — |
| Quiet hours | 21:00–09:00 recipient local | held |
| WhatsApp parameter | 300 chars after cleaning; body ≤ 1,024 | truncated with "…" |
| Email pause | bounce ≥ 5% or complaint ≥ 0.25% over 30 days, ≥ 200 sends | paused, alert |
| Commit → send latency (fake senders, test DB) | p95 ≤ 5 s with LISTEN; ≤ 7 s on the 5 s fallback tick | gate finding |
| SSE | ping 25 s; watchdog 45 s; retry 3 s; backoff to 30 s; re-auth 60 s; 10 streams per person; 2,000 per process | `503 live_busy` |
| Live catch-up | ≤ 5,000 hints from `after` | `reset` |
| Commit → hint at browser | p95 ≤ 1 s on the test DB | gate finding |
| Retention | hints 24 h; outbox 30 d; webhook events 30 d; sends and notices 90 d (payload nulled when final) | deleted by maintenance |
| Webhook bodies | 256 KB | `413` |
| Notices page | 30 per page; bell shows 10 | — |

---

### Task 0: Preconditions, branch, lanes (orchestrator; no agent)

**Files:** ledger only: `.superpowers/sdd/plan-07-notifications/{progress.md, agent-brief.md}`.

- [ ] **Step 1:** Confirm `main` ends at `0025_schedule_fixes.sql` and that Plans 6 and 8 hold 0026/0027 and 0030/0031. Read Plan 5's Task 0 Step 3 ledger: if the migrator refuses a lower-numbered migration added later, Plan 6 must merge into `main` before Plan 7 (or Plan 7 renumbers at merge time). Ledger the rule.
- [ ] **Step 2:** Agree lanes with the Plan 6 and Plan 8 orchestrators (defaults D and E above). Create `plan-07-notifications` from `main` and the lane branches. Copy `.env` into each lane (never print it).
- [ ] **Step 3:** Write `agent-brief.md`: Plan 5's brief with Plan 7's lanes, ports, migration numbers, "How we work", the shared-file rules (Living next to Plans 6 and 8) and the owner's answers to the open questions.
- [ ] **Step 4:** Ask the owner the open questions **before F starts**. Ledger the answers as binding. Hand the owner the template table and the "Owner actions" list now (template approval takes time).

---

### F: Foundation (Opus, lane D)

**Files:**
- Create: `crates/db/migrations/0028_notifications.sql`; `crates/domain/src/notify/*`; `crates/db/src/{notify_side.rs, notices.rs}`; `crates/notify/{Cargo.toml, src/lib.rs, src/main.rs, src/recipients.rs, src/alerts.rs}`; `crates/notify/tests/it/{main.rs, outbox.rs, recipients.rs}`; `crates/db/tests/it/{notify_schema.rs, live_events.rs}`; `deploy/roles/add-notifier-role.sql`.
- Modify: `Cargo.toml` (workspace member `crates/notify`, deps `x509-cert`, `rsa`, `tokio-stream` declared for later slices); `crates/domain/src/{lib.rs, capability.rs, can.rs}`; `crates/providers/src/{email.rs, whatsapp.rs, lib.rs}`; `crates/api/src/routes/{auth.rs, invitations.rs}` (constructor fields only); `crates/db/src/{lib.rs, roles.rs, testing.rs}`; `crates/db/tests/it/main.rs`; `deploy/initdb/01-roles.sql`, `deploy/initdb-prod/01-roles.sh` (role `xp_notifier`); `scripts/{test-db.ps1, dev-db.ps1}` if they create roles themselves.

**Interfaces:**
```rust
// domain/src/notify/catalogue.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, strum::EnumIter, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")] pub enum Channel { InApp, Email, WhatsApp }
#[derive(… same derives …)] #[serde(rename_all = "snake_case")]
pub enum Category { Reviews, PlansDates, Rounds, Delivery, RecordedForYou, StudioNotes, Reminders, Progress,
                    Feedback, ClientAnswers, MyWork, TeamRecorded, ClientDelays, Clashes, Digest, AdminAlerts }
impl Category { pub fn as_str(self) -> &'static str; pub fn parse(s: &str) -> Option<Self>;
                pub fn side(self) -> Side; pub fn keeps_one_channel(self) -> bool;   // RecordedForYou, AdminAlerts
                pub fn channels(self) -> &'static [Channel]; }                       // the switches offered; Digest: [Email] only
#[derive(… same derives …)] #[serde(rename_all = "snake_case")]
pub enum EventKey { ReviewReady, PlanSent, DateChangeRequested, ExtraRoundDecided, RoundNotCounted, ReviewReopened,
                    FinalsReleased, FinalsWithdrawn, RecordedForYou, StudioNote, MilestoneDone, Reminder,
                    FeedbackArrived, ClientApproved, ExtraRoundRequested, PlanConfirmed, DateChangeAnswered,
                    AssignedToYou, DatesChanged, ClientLate, RecordedByColleague, WhatsAppReply, DoubleBooked, Digest,
                    AdminAlert, Test }
pub enum Quiet { Hold, Bypass }
pub struct EventSpec { pub key: EventKey, pub audience: Side, pub category: Category, pub email: bool,
                       pub whatsapp: Option<&'static str>, pub batch_minutes: u32, pub quiet: Quiet }
pub fn spec(k: EventKey) -> EventSpec;                     // the catalogue tables above, verbatim
pub enum SourceRef<'a> { Audit { action: &'a str, data: &'a serde_json::Value },
                         History { kind: &'a str, recorded: bool, actor_side: Side },
                         Scan { key: EventKey } }                       // scans, alerts, tests and inbound WhatsApp name their event
pub fn route(s: SourceRef<'_>) -> Vec<EventKey>;          // e.g. History{recorded:true} → [RecordedForYou, RecordedByColleague]
pub const AUDIT_ACTIONS: &[&str];                          // = app.notify_audit_actions()

// domain/src/notify/quiet.rs
pub const QUIET_FROM_HOUR: u32 = 21; pub const QUIET_UNTIL_HOUR: u32 = 9;
pub fn time_zone(stored: Option<&str>) -> chrono_tz::Tz;   // invalid/None → studio_tz()
pub fn release_at(created: DateTime<Utc>, tz: chrono_tz::Tz) -> DateTime<Utc>;

// domain/src/notify/remind.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Step { DayBefore, DueDay, Overdue(u8) }  // as_str: day_before | due_day | overdue_1..3
pub const MAX_OVERDUE: u8 = 3; pub const OVERDUE_EVERY_WORKING_DAYS: u32 = 2; pub const DEFAULT_DUE_WORKING_DAYS: u32 = 2; // Q1
pub fn step_for(today: NaiveDate, due: NaiveDate, waiting_since: NaiveDate, cal: &Calendar) -> Option<Step>;
pub fn default_due(sent_on: NaiveDate, cal: &Calendar) -> NaiveDate;

// domain/src/notify/params.rs
pub const WA_PARAM_MAX: usize = 300;
pub fn wa_param(text: &str) -> String;

// domain/src/notify/templates.rs
pub struct Template { pub name: &'static str, pub params: usize, pub body: &'static str }
pub const ALL: &[Template];                                 // the 16 rows of the template table

// domain/src/notify/wording.rs   (F: types and the two tracer events; S2: the rest; S4: reminders and digest)
pub struct Composed { pub title: String, pub body: String, pub email_subject: String, pub email_text: String,
                      pub email_html: String, pub whatsapp: Option<WaMessage> }
pub struct WaMessage { pub template: &'static str, pub params: Vec<String> }   // button suffix added by the engine
pub enum EventFacts { /* one variant per EventKey, each a struct of the values its wording names */ }
pub fn compose(f: &EventFacts, to: Side, recipient_first_name: &str, batch_count: u32) -> Composed;

// providers
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmailMessage { pub to: String, pub subject: String, pub text: String, pub html: Option<String>,
                          pub configuration_set: Option<String>, pub from: Option<String>,
                          pub reply_to: Option<String>, pub headers: Vec<(String, String)> }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateMessage { pub to_e164: String, pub template: String, pub language: String,
                             pub body: Vec<String>, pub url_suffix: Option<String> }
// WhatsAppSender gains: async fn send_message(&self, m: &TemplateMessage) -> Result<ProviderMessageId>
//   (default impl → send_template(to, template, body); MetaCloudWhatsApp and FakeWhatsApp override;
//    FakeWhatsApp::messages() -> Vec<TemplateMessage>; sent() unchanged)

// db/src/notify_side.rs  (xp_notifier connection)
pub async fn principals_for_project(conn: &mut PgConnection, project: ProjectId, now: DateTime<Utc>)
    -> Result<Vec<Principal>, sqlx::Error>;        // active studio users reaching it + active client members
pub async fn studio_principals(conn: &mut PgConnection, now: DateTime<Utc>) -> Result<Vec<Principal>, sqlx::Error>;
pub struct Contact { pub user: UserId, pub side: Side, pub name: String, pub email: Option<String>,
                     pub phone: Option<String>, pub tz: Option<String>, pub whatsapp_opted_out: bool,
                     pub whatsapp_informed: bool, pub whatsapp_unreachable: bool, pub email_suppressed: bool,
                     pub prefs: Vec<(Category, Channel, bool)> }
pub async fn contacts(conn: &mut PgConnection, users: &[UserId]) -> Result<Vec<Contact>, sqlx::Error>;

// db/src/notices.rs  (xp_app, under with_user)
pub struct Notice { pub id: NoticeId, pub event: EventKey, pub category: Category, pub project: Option<ProjectId>,
                    pub title: String, pub body: String, pub batch_key: Option<String>,
                    pub created_at: DateTime<Utc>, pub read_at: Option<DateTime<Utc>> }
pub async fn page(conn, before: Option<NoticeId>, limit: i64, category: Option<Category>) -> Result<Vec<Notice>, sqlx::Error>;
pub async fn unread_count(conn) -> Result<i64, sqlx::Error>;
pub async fn mark_read(conn, ids: Option<&[NoticeId]>, now) -> Result<u64, sqlx::Error>;   // None = all
pub async fn link_target(conn, id: NoticeId) -> Result<Option<(String /*path*/, bool /*mine*/)>, sqlx::Error>;
pub async fn prefs(conn) / set_pref(conn, Category, Channel, bool) / profile(conn) / set_time_zone(conn, tz, source)
pub async fn set_whatsapp(conn, on: bool, source: ConsentSource, now) / mark_informed(conn, now)

// notify/src/recipients.rs
pub enum Who { ClientHolders(Cap), ClientSenders, ClientExtraRequesters, ClientDeciders(&'static str /*history kind*/),
               ClientAll, StudioHolders(Cap), MilestonePeople(MilestoneId), User(UserId), StudioGlobal(Cap) }
pub async fn resolve(conn: &mut PgConnection, project: Option<ProjectId>, who: &[Who], exclude: &[UserId],
                     now: DateTime<Utc>) -> Result<Vec<UserId>, sqlx::Error>;   // sorted, unique

// notify/src/alerts.rs   — the Plan 8 contract
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind { SiteDown, DiskFull, BackupFailed, ManyDecisionsRecorded, EmailPaused, WhatsAppLimitNear, DeliveryFailing }
pub struct AdminAlert { pub kind: AlertKind, pub dedupe_key: String, pub title: String, pub detail: String }
pub async fn raise(conn: &mut PgConnection, a: &AdminAlert, now: DateTime<Utc>) -> Result<bool, sqlx::Error>;
    // calls app.notify_raise_alert(studio, kind, dedupe_key, title, detail, now); false = deduped (same key within 6 h)
```
- **0028 contents** (one file, sections in this order, each with a header comment):
  1. Role check: `xp_notifier` must exist (the 0016 pattern for `xp_worker`).
  2. `app.notify_try_uuid(text) returns uuid` (null on bad input, immutable).
  3. Tables: `notify_outbox` (`source` in `audit|history|scan|alert|test|inbound`, `source_id`, `action`, `project_id`, `actor_id`, `on_behalf_id`, `subject_id`, `data`, `at`, `dedupe_key` unique per studio, `status` `pending|leased|done`, `lease_token`, `lease_expires_at`, `attempts`, `last_error`); `notifications` (unique `(outbox_id, event, user_id)`); `notify_sends` (unique `idempotency_key`; `batch_key`, `batch_count`, `batch_items jsonb`, `fallback_of`, statuses and skip reasons of D12, `payload jsonb` null when final); `notify_profiles`; `notify_prefs` (pk `(user_id, category, channel)`); `whatsapp_consent` (append-only trigger); `notify_channel_state`; `notify_provider_events`; `live_events` (`txid xid8 default pg_current_xact_id()`, `audience` in `studio|client|both|user`, `user_id`, `topic`, `subject_id`, unique as D22).
  4. Producer triggers (D1): `app.notify_audit_actions()`, `app.notify_from_audit()`, `app.notify_from_history()`, both `security definer`, `search_path` pinned.
  5. Live triggers (D22): `app.live_emit(...)`, `app.live_comment_audience(side, status)`, three statement-level triggers per table listed in D22.
  6. `app.live_read(p_from xid8, p_limit int)` returns `(rows…, horizon xid8, too_old boolean)`, definer, `execute` for `xp_app` only.
  7. `app.notify_raise_alert(...)`, definer, `execute` for `xp_app`, `xp_worker`, `xp_notifier`; resolves the studio when `p_studio` is null and exactly one studio exists.
  8. Definer functions for writes that have no signed-in user, each `execute` for `xp_app` only (the API verifies the token or signature first): `app.notify_unsubscribe(p_user uuid, p_category text, p_channel text)`; `app.notify_apply_provider_event(p_provider text, p_message_id text, p_kind text, p_code text, p_at timestamptz)` (S3: updates the send by provider message id, records the event); `app.notify_set_suppressed(p_email citext, p_reason text, p_at timestamptz)` and `app.notify_whatsapp_event(p_phone text, p_event text, p_at timestamptz)` (S3: bounce/complaint suppression, STOP opt-out, unreachable).
  9. RLS: `owner_all` for `xp_migrator` on every new table; `xp_app` reads and updates its own notices (`read_at` only), own prefs, own profile, own consent; `xp_notifier` `notifier_*` policies per D29; `live_events` and `notify_outbox` have **no** `xp_app` policy (reads only through `live_read`).
  10. Grants to `xp_notifier` per D29. On `comments` the grant is table-wide; the `notifier_select` row policy is what hides `pending` and `logged` rows.
  11. Capability grants: `notify.digest` to existing built-in Lead and Admin roles, `alerts.receive` to Admin (the 0024 pattern).
  12. If `xp_app` has no `idle_in_transaction_session_timeout`, `alter role xp_app set idle_in_transaction_session_timeout = '60s'` (D23; ledger whether it was needed).

- [ ] **Step 1: Failing tests.**
  - domain:
    - `catalogue_is_complete` (every `EventKey` has a spec; every W event names a template in `templates::ALL`; every category has a side);
    - `route_table` (each audit action and history kind of the catalogue maps to the listed events; `round.sent` → `FeedbackArrived` only; a history row with `recorded = true` → `RecordedForYou` and `RecordedByColleague`; `studio_note.posted` without `send_to_client` → nothing; `milestone.updated` with `source = client_approval` → `DatesChanged` and not `DateChangeAnswered`);
    - `quiet_hours_table`: IST 20:59 → now; 21:00 → next day 09:00; 08:59 → 09:00 same day; 09:00 → now; `America/Los_Angeles` on the spring-forward and fall-back nights; `Pacific/Auckland`; invalid tz → IST;
    - `reminder_steps_table`: due Wed (working) → Tue `DayBefore`, Wed `DueDay`, Fri `Overdue(1)`, next Tue `Overdue(2)` (Sunday skipped), Thu `Overdue(3)`, then none; due on a holiday → `DueDay` on the next working day; waiting since the day before due → no `DayBefore`; Monday due with Saturday working → `DayBefore` on Saturday;
    - `wa_param_cleans` (newlines, tabs, 5 spaces → 3, trims, 301 chars → 300 with "…", emoji kept);
    - `template_bodies_match_plan` (the 16 bodies, parameter counts equal the highest `{{n}}`, no body starts or ends with a variable);
    - `catalogue_rows_are_46` (capabilities; update `CATALOGUE_ROWS`).
  - providers: `ses_request_has_from_reply_to_headers_and_set`; `meta_body_has_url_button_and_language`; `fake_records_template_messages`.
  - db (`notify_schema.rs`, `live_events.rs`):
    - `outbox_row_only_when_committed` (an audit insert of a catalogue action in a rolled-back transaction leaves no outbox row; committed → one row with the project id from `data.project`, and from `target_id` for `studio_note.posted`);
    - `trigger_never_blocks_odd_data` (`data.project = "x"`, missing keys → the business insert succeeds);
    - `catalogue_actions_match_trigger_list`;
    - `live_audiences_table` (a client draft insert → one `client` row; a logged comment → `studio`; logged → open → `both`; a studio comment → `studio`; an internal version → `studio`; sharing it → `both`; a task update → `studio`; a notice insert → `user`; a member removal → `user access`);
    - `statement_trigger_collapses` (updating 20 tasks of one milestone in one statement → one row per audience and topic);
    - `horizon_never_skips_out_of_order_commits` (tx A inserts a hint and stays open; tx B inserts and commits; `live_read(from)` returns B only after A commits **or** returns neither and a horizon ≤ A's txid; after A commits, a read from the returned horizon returns A);
    - `live_read_reports_too_old`;
    - `xp_notifier_cannot_read_sessions_or_drafts` (select on `sessions`, `otp_challenges` refused; a `pending` and a `logged` comment invisible);
    - `xp_app_sees_only_own_notices_and_prefs`;
    - `capabilities_granted_to_builtins`.
  - notify (`recipients.rs`):
    - `principals_match_principal_loader` (every fixture user: Admin, Lead, Artist on and off the project, freelancer before and after the end date, deactivated user, client lead, client reviewer, removed member, invited member);
    - `resolve_rules_table` (each `Who` on the small fixture; `ClientDeciders` falls back to all; a project without client members → empty; actor excluded);
    - `alerts_dedupe_within_six_hours`.
- [ ] **Step 2: Run them.** `cargo test -p domain notify`, `cargo test -p providers`, `cargo test -p db --test it notify_schema:: live_events::`, `cargo test -p notify --test it recipients::`. Expected: FAIL (missing modules and objects).
- [ ] **Step 3: Implement** the migration, the domain module, the providers changes (update the existing `EmailMessage` literals with `..Default::default()`), `db::notify_side` (one definer-free read as `xp_notifier`, joining roles and memberships exactly as `principal_loader` does), `db::notices`, the crate skeleton, `recipients::resolve`, `alerts::raise`, the role scripts and `db::testing::notifier_pool()` (the `worker_pool` pattern with `set role xp_notifier`).
- [ ] **Step 4: Run** the tests above plus `cargo test -p db --test it` (the whole db suite: the new triggers fire on every existing write) and `cargo test -p api --test it` (same reason). Expected: PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(notify): foundation: outbox and live-hint triggers, notification schema, catalogue, quiet hours, reminder steps, templates, recipients by capability`.

### S1: The engine (Opus, lane D)

**Files:**
- Create: `crates/notify/src/{config.rs, senders.rs, outbox.rs, fanout.rs, deliver.rs, relevance.rs, facts.rs, links.rs, maintenance.rs, runner.rs}`; `crates/notify/tests/it/{fanout.rs, deliver.rs}`; `crates/api/src/test_support_notify.rs`; `web/tests/e2e/notify-review.spec.ts`.
- Modify: `crates/notify/src/{lib.rs, main.rs}`; `crates/domain/src/notify/wording.rs` (`ReviewReady`, `FeedbackArrived`, `Test`); `crates/api/src/{lib.rs, main.rs}` (register test endpoints; the API gets `NOTIFIER_DATABASE_URL` only under `test-endpoints`); `deploy/{docker-compose.yml, .env.example, api.Dockerfile}` (the `notifier` service, its env, the binary); `web/playwright.config.ts` (`NOTIFIER_DATABASE_URL` per worker).

**Interfaces:**
```rust
// notify/src/config.rs  (reads the same provider names as api::Config; never logs secrets)
pub struct NotifierConfig { pub database_url: String /*NOTIFIER_DATABASE_URL*/, pub app_origin: String,
    pub email_live: bool /*NOTIFY_EMAIL*/, pub whatsapp_live: bool /*NOTIFY_WHATSAPP*/, pub ses_notify_from: String,
    pub ses_notify_configuration_set: Option<String>, pub reply_to: Option<String> /*NOTIFY_REPLY_TO*/,
    pub whatsapp_language: String /*WHATSAPP_NOTIFY_LANGUAGE, default en*/, pub approved_templates: Vec<String>,
    pub daily_unique_limit: u32, pub send_concurrency: usize, pub email_per_second: u32,
    pub unsubscribe_key: [u8; 32] /*HMAC(OTP_HMAC_SECRET, "notify-unsubscribe")*/, pub heartbeat_file: PathBuf, /* providers … */ }
impl NotifierConfig { pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError>; }
// notify/src/senders.rs
pub struct Senders { pub email: Arc<dyn EmailSender>, pub whatsapp: Arc<dyn WhatsAppSender>,
                     pub email_live: bool, pub whatsapp_live: bool, pub stand_in_email: bool, pub stand_in_whatsapp: bool }
// notify/src/fanout.rs
pub struct FanoutReport { pub claimed: u32, pub notices: u32, pub sends: u32, pub skipped: u32, pub merged: u32 }
pub async fn fanout_once(db: &PgPool, cfg: &NotifierConfig, now: DateTime<Utc>, limit: i64) -> Result<FanoutReport, NotifyError>;
// notify/src/deliver.rs
pub struct DeliverReport { pub sent: u32, pub retried: u32, pub failed: u32, pub fell_back: u32, pub cancelled: u32, pub skipped: u32 }
pub async fn deliver_once(db: &PgPool, s: &Senders, cfg: &NotifierConfig, now: DateTime<Utc>, limit: i64) -> Result<DeliverReport, NotifyError>;
pub fn retry_delay(attempt: u32) -> Option<Duration>;      // 1→1 min, 2→5 min, 3→30 min, 4→2 h, 5→6 h, 6→None
pub async fn drain(db: &PgPool, s: &Senders, cfg: &NotifierConfig, now: DateTime<Utc>) -> Result<(FanoutReport, DeliverReport), NotifyError>;
// notify/src/relevance.rs
pub enum Relevance { True, Cancelled(&'static str) }       // "version_unshared" | "plan_answered" | "request_answered" | "no_longer_waiting" | "note_replaced" | "no_longer_assigned" | "recipient_gone" | "muted"
pub async fn still_true(conn: &mut PgConnection, send: &SendRow, now: DateTime<Utc>) -> Result<Relevance, sqlx::Error>;
// notify/src/links.rs
pub fn target(event: EventKey, facts: &EventFacts, side: Side) -> String;   // app paths; the history path is Plan 6's (contract)
pub fn notice_url(origin: &str, notice: NoticeId) -> String;              // {origin}/n/{id}
// notify/src/runner.rs
pub async fn run(cfg: NotifierConfig, senders: Senders, clock: Arc<dyn Clock>, shutdown: CancellationToken) -> Result<(), String>;
    // LISTEN xp_notify; loop: fanout → deliver; 5 s fallback tick; maintenance every 60 s; scheduler hooks (S4) every 60 s
```
```
xp-notifier [run]            the service (default)
xp-notifier healthcheck      exit 0 when the database answers and the heartbeat is < 90 s old
xp-notifier alert --kind <k> --title <t> --detail <d>   (Plan 8 contract; DB first, else ALERT_FALLBACK_EMAIL via SES)
POST /api/test/notify/drain {now?}      → {fanout, deliver}                           (test-endpoints)
GET  /api/test/notify/sent?to=<email|+phone>  → {emails:[…], whatsapp:[…]}          (test-endpoints)
```
- **Fan-out algorithm** (per claimed outbox row, one transaction):
  1. `route(source)` → events; for each, `facts::load(conn, event, row)` (returns `None` when the subject is gone: the row is done with nothing sent);
  2. `recipients::resolve(…)` with the actor and recorder excluded;
  3. `contacts(users)`; for each person: insert the notice (`compose(..., Side)`), then per channel of the spec: decide `skip_reason` (muted, opted out, no consent, no address, suppressed, channel off, email paused) **or** a send with `send_after = quiet::release_at(row.at, tz)` (bypass events: `row.at`), joining an open batch when the spec batches (rule 3 of Concurrency);
  4. a WhatsApp skip creates the email fallback at once (D7);
  5. mark the row done.
- [ ] **Step 1: Failing tests** (`notify/tests/it`):
  - `fanout.rs`: `review_ready_reaches_senders_and_approvers` (both channels, notice text, link `/n/{id}`); `feedback_arrived_once_per_round` (a round of 9 comments → one send per person per channel); `actor_is_never_notified`; `fanout_is_idempotent` (process the same row twice → same counts); `lost_lease_is_reclaimed`; `two_notifiers_one_result` (two tasks race on 50 rows); `muted_category_skips_channel_keeps_notice`; `held_until_nine_local` (created 22:00 IST for an LA client and an IST lead → two different `send_after`); `batch_merges_within_window` (3 `comment.assigned` within 10 min → one send, `batch_count = 3`, counted wording; a 4th after the window → a new send); `no_client_login_no_client_sends`.
  - `deliver.rs`: `sends_with_fake_and_records_provider_id`; `retry_schedule` (transient ×5 then success; transient ×6 → failed); `rejection_is_final`; `fallback_to_email_ignores_email_mute`; `opted_out_never_gets_whatsapp`; `no_consent_waits_for_notice` (email only); `relevance_cancels_stale_sends` (unshare during quiet hours; plan confirmed before release; recorded date change cancels the request message); `crash_mid_call_sends_at_most_twice` (lease expiry in `sending` → one retry, documented); `daily_unique_limit_falls_back_and_alerts_once`; `stand_in_on_public_origin_is_failed`; `channel_off_skips`; `payload_cleared_when_final`; `email_uses_notify_from_set_and_reply_to`.
  - api: `drain_endpoint_only_with_test_endpoints` (route absent in a default build: `openapi_lists_all_routes` unchanged).
- [ ] **Step 2: Run.** `cargo test -p notify --test it fanout:: deliver::`. Expected: FAIL.
- [ ] **Step 3: Implement** the engine, the runner and binary (the worker's heartbeat and signal handling), the compose service (`notifier`, image `xperienz-api`, `command: ["xp-notifier"]`, `NOTIFIER_DATABASE_URL` with `NOTIFIER_DB_PASSWORD`, the provider and notify env names of D13–D17, `depends_on: migrate`, healthcheck), `api.Dockerfile` (`cargo build --release --locked -p api -p notify --bins`; copy `xp-notifier`), `.env.example` (names and comments only), and the test endpoints.
- [ ] **Step 4: Playwright (write, do not run)** `notify-review.spec.ts`: `client_gets_review_ready_on_both_channels` (share through the review fixture, drain, read `/api/test/notify/sent`, assert the WhatsApp template `xp_review_ready` with the client's first name and the `/n/{id}` button suffix); `studio_gets_one_message_per_round`.
- [ ] **Step 5: Run** the S1 subsets, `cargo clippy -p notify -p api --all-targets -- -D warnings` (with and without `--features test-endpoints`), `scripts/check-compose.ps1`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(notify): outbox fan-out and delivery engine with quiet hours, batching, retries, fallback and the xp-notifier service`.

### S6: Live updates (Opus, lane E)

**Files:**
- Create: `crates/api/src/live/{mod.rs, hub.rs, filter.rs}`; `crates/api/src/routes/live.rs`; `crates/api/tests/it/live.rs`; `web/src/lib/live/*`; `web/tests/e2e/live-updates.spec.ts`.
- Modify: `crates/api/src/{lib.rs (mount `/api/live` outside the `TimeoutLayer`), state.rs (`live: Arc<Hub>`), main.rs (start the hub; stop it on shutdown), routes/mod.rs, openapi.rs}`; `web/src/routes/(app)/+layout.svelte` (`<LiveInvalidator />`, `<LiveStatus />`); `web/src/lib/review/store-core.ts` (a `wake()` input and the D24 fallback intervals); `web/src/lib/schedule/window.svelte.ts` (same); `web/src/routes/(app)/my-work/+page.svelte` (`onLive(['work','planning'], refresh)`); `deploy/Caddyfile` (`/api/live`: `reverse_proxy api:8080 { flush_interval -1 }`, excluded from `encode`).

**Interfaces:**
```rust
// api/src/live/mod.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Audience { Studio, Client, Both, User }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)] #[serde(rename_all = "snake_case")]
pub enum Topic { Project, Planning, Schedule, Versions, Comments, Review, History, Work, Notices, Access }
pub struct Hint { pub project: Option<ProjectId>, pub audience: Audience, pub user: Option<UserId>, pub topic: Topic, pub subject: Option<Uuid> }
pub struct Batch { pub from: u64, pub to: u64, pub hints: Vec<Hint> }
pub async fn read(db: &PgPool, from: u64, limit: i64) -> Result<ReadOutcome, sqlx::Error>;   // via app.live_read
pub enum ReadOutcome { Batch(Batch), TooOld }
// api/src/live/hub.rs
pub struct Hub { /* horizon: AtomicU64, tx: broadcast::Sender<Arc<Batch>> (capacity 256), streams: counters */ }
impl Hub { pub fn start(db: PgPool, listen_url: String, shutdown: CancellationToken) -> Arc<Hub>;
           pub fn subscribe(&self) -> broadcast::Receiver<Arc<Batch>>; pub fn horizon(&self) -> u64; }
// api/src/live/filter.rs   — the one decision
pub struct Subscription { pub user: UserId, pub side: Side, pub projects: HashSet<ProjectId>, pub schedule: bool }
pub fn subscription(p: &Principal) -> Subscription;                 // projects with project.view; schedule = schedule.view_all
pub fn visible(s: &Subscription, h: &Hint) -> bool;
    // User → h.user == s.user; Studio → s.side == Studio && project ∈ s.projects (or None && s.schedule for Schedule);
    // Client → s.side == Client && project ∈ s.projects; Both → project ∈ s.projects
```
```
GET /api/live[?after=h.<n>]   (Last-Event-ID also accepted)   Authed; text/event-stream; no request timeout
  retry: 3000
  event: hello   data {"cursor":"h.<n>"}
  id: h.<from>   event: change   data {"t":"<topic>","p":"<project>|null","s":"<subject>|null"}   (one per visible hint)
  id: h.<to>     event: sync     data {}
  : ping                                                     every 25 s
  event: reset | access | signed_out   data {}
401 signed_out (no session)   503 live_busy
```
```ts
// web/src/lib/live/topics.ts
export type Topic = 'project'|'planning'|'schedule'|'versions'|'comments'|'review'|'history'|'work'|'notices'|'access';
export interface LiveChange { t: Topic; p: string | null; s: string | null }
export function keysFor(c: LiveChange): string[];                 // D26 table
// web/src/lib/live/connection.svelte.ts
export const WATCHDOG_MS = 45_000; export const OFFLINE_NOTICE_MS = 30_000;
export function backoffMs(attempt: number, rand: () => number): number;   // 1000·2^n capped 30000, ±20%
export function startLive(h: { onChanges(c: LiveChange[]): void; onReset(): void; onAccess(): void; onSignedOut(): void })
  : { stop(): void; readonly status: 'live' | 'connecting' | 'offline' };
export function onLive(topics: Topic[], fn: (c: LiveChange[]) => void): () => void;   // for stores
```
- [ ] **Step 1: Failing tests.**
  - api `live.rs` (real server on a random port, `reqwest` streaming):
    - `client_stream_never_gets_studio_hints` (an artist uploads an internal version, the studio logs a comment, a studio comment is written, a task moves → the client stream gets only `sync` and pings; then the logged comment is recorded → a `comments` change arrives);
    - `studio_stream_never_gets_drafts` (a client writes and edits drafts → nothing on the studio stream; the send → `comments` and `review`);
    - `other_projects_are_filtered`; `notices_go_to_their_person_only`;
    - `resume_after_disconnect_misses_nothing` (drop the stream, make 5 changes, reconnect with the last `sync` cursor → all 5 hints arrive);
    - `stale_cursor_gets_reset`;
    - `removed_member_stream_closes_within_a_minute` (a removed client member: the `access` hint triggers an immediate re-check, the browser gets `event: access`, and later hints of that project no longer reach the stream; a deactivated user: `event: signed_out` and the stream closes; without the hint, the 60 s re-check does the same with the clock advanced);
    - `stream_has_no_request_timeout` (stays open past `REQUEST_TIMEOUT_SECS` with pings);
    - `eleventh_stream_closes_the_oldest`; `signed_out_without_session`.
  - vitest: `topics.test.ts` (every topic's keys; project-scoped keys carry the id); `connection.test.ts` (backoff sequence and jitter bounds; watchdog reopens after 45 s of silence with fake timers; `online` and `visibilitychange` reopen at once; reopen uses the last `sync` cursor; `reset` calls `onReset`; status turns `offline` after 30 s); `store.test.ts` (existing) extended: `poller_slows_when_live_and_speeds_up_when_offline`.
- [ ] **Step 2: Run.** `cargo test -p api --test it live::`, `npx vitest run src/lib/live src/lib/review src/lib/schedule`. Expected: FAIL.
- [ ] **Step 3: Implement** the hub (a dedicated `PgListener` on `xp_live`, a 2 s fallback tick, `read` until the horizon stops moving; a lagged receiver gets `reset`), the route (subscribe first, then catch-up from `after`, then the broadcast; re-auth every 60 s and on `access`), the Caddy block, and the browser module and its wiring.
- [ ] **Step 4: Playwright (write, do not run)** `live-updates.spec.ts`: `client_sees_new_version_without_reload` (two contexts: studio shares, client's review list shows it within 5 s, no reload); `studio_sees_sent_feedback_live`; `schedule_bar_moves_in_other_tab`; `offline_then_online_catches_up` (`context.setOffline(true)`, change, `setOffline(false)`, the change appears); `client_never_sees_logged_comment_live`.
- [ ] **Step 5: Run** the S6 subsets, `npm run check`, clippy. Expected: PASS.
- [ ] **Step 6: Commit** `feat(live): server-sent events with a gap-free horizon cursor, per-audience filtering, re-authorisation and browser recovery`.

### S5: In-app notices and notification settings (Sonnet, lane E)

**Files:**
- Create: `crates/api/src/routes/{notices.rs, notify_prefs.rs}`; `crates/api/tests/it/{notices.rs, notify_prefs.rs}`; `web/src/lib/notify/*`; `web/src/routes/(app)/notifications/{+page.server.ts, +page.svelte}`; `web/src/routes/(app)/settings/notifications/{+page.server.ts, +page.svelte}`; `web/src/routes/(app)/n/[id]/+page.server.ts`; `web/tests/e2e/notify-settings.spec.ts`.
- Modify: `crates/api/src/test_support_notify.rs` (notice seed); register files; `web/src/routes/(app)/+layout.svelte` (`<NoticeBell />` in `.who`, `<WhatsAppNotice />`, time-zone capture in `onMount`); `web/src/lib/admin/errors.ts`.

**Interfaces:**
```
GET  /api/me/notices?before=&limit=&category=   → {items:[{id, event, category, project_id?, title, body, batch_key?, created_at, read}], next?}
GET  /api/me/notices/unread                       → {count}
POST /api/me/notices/read {ids?:[id]}             → 204   (no ids = all; preview → 403 preview_read_only)
GET  /api/notify/link/{id}                         → {href} | 404   (marks read when mine)
GET  /api/me/notify                                → {categories:[{key, label, side, channels:{email?, whatsapp?}, keeps_one}],
                                                      whatsapp:{available, on, informed, unreachable}, email:{address?, suppressed?:{reason, at}},
                                                      time_zone:{tz, source}, quiet_hours:"21:00-09:00", reachable: bool}
PUT  /api/me/notify/prefs {category, channel, on} → 204 | 422 last_channel | unknown_category | channel_not_offered
PUT  /api/me/notify/whatsapp {on}                 → 204 (appends consent) | 422 no_phone
POST /api/me/notify/informed {whatsapp_on}         → 204 (the first-sign-in notice; records informed, and opted_out when off)
PUT  /api/me/time-zone {tz, source}                → 204 | 422 invalid_time_zone
POST /api/me/notify/test                           → 202 (outbox `test` row; rate 3 per hour per person → 429 too_many_tests)
```
- `/n/[id]/+page.server.ts` calls `/api/notify/link/{id}` and redirects (303) to `href`; a 404 shows the app's not-found page. Signed-out visitors are sent through sign-in by the existing `(app)` layout and return here.
- Settings page: a table of categories (rows) × Email / WhatsApp (switches; label "Email for Reviews", etc.), the WhatsApp master switch, time zone select (IANA list from `Intl.supportedValuesOf('timeZone')`, current marked "detected"), "Quiet hours 9 pm – 9 am (your time)" (text, not editable), the address status sentences, and **Send me a test message**. Phone width: the table becomes one card per category.
- [ ] **Step 1: Failing tests.**
  - api: `notices_are_mine_only`; `mark_read_one_and_all`; `preview_cannot_mark_read`; `link_needs_access_and_marks_read` (recipient → href and read; another studio user who can see the project → href, not read; a client of another project → 404); `prefs_roundtrip_and_last_channel` (turning off email for `recorded_for_you` while WhatsApp is off → `422 last_channel`); `digest_offered_only_with_capability`; `whatsapp_switch_appends_consent`; `time_zone_validated`; `test_message_rate_limited`.
  - vitest: `labels.test.ts` (every category key from the OpenAPI enum has a label and description); `prefs.test.ts` (which switches are disabled and why); `timezone.test.ts` (send only when different and not manual).
- [ ] **Step 2: Run.** `cargo test -p api --test it notices:: notify_prefs::`, `npx vitest run src/lib/notify`. Expected: FAIL.
- [ ] **Step 3: Implement** the routes over `db::notices`, the components and pages. The bell polls nothing: `invalidate('app:notices')` from S6 refreshes it (fallback: refetch on focus).
- [ ] **Step 4: Playwright (write, do not run)** `notify-settings.spec.ts`: `bell_shows_unread_and_marks_read` (seeded notices); `notice_link_lands_on_target`; `mute_email_for_reviews`; `cannot_turn_off_last_channel_for_recorded`; `whatsapp_notice_on_first_sign_in` (client with phone; "Turn off WhatsApp" records it); `settings_at_375_has_no_horizontal_scroll`; `forwarded_notice_link_asks_to_sign_in`.
- [ ] **Step 5: Run** the S5 subsets and `npm run check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(notify): in-app notices, notification settings, WhatsApp consent notice and time zones`.

### S2: The full event catalogue (Sonnet, lane D)

**Files:**
- Modify: `crates/notify/src/{facts.rs, links.rs, relevance.rs}`; `crates/domain/src/notify/wording.rs` (every event, client and studio forms, email text and HTML); `crates/notify/tests/it/catalogue.rs` (create).
- Create: `web/tests/e2e/notify-recorded.spec.ts`.

**Interfaces:** no new public types beyond the `EventFacts` variants. `email_html` is one template function `wording::email_html(title, body, button_label, url, footer) -> String` (single column, light background, orange `#E26F26` button, every fact HTML-escaped). Footer: "You get this because you're on {Project}. Change what you get: {settings URL} · Stop these emails: {one-click URL}".

- [ ] **Step 1: Failing tests** (`catalogue.rs`, one test per catalogue row, driving the **real write paths** through `db` functions on the small fixture, then `drain` with a fixed clock):
  - client: `plan_sent_to_confirmers`, `updated_plan_wording`, `date_change_request_to_deciders_with_reason`, `extra_round_decided_both_ways`, `round_not_counted_to_senders`, `review_reopened_to_senders`, `finals_released_to_downloaders`, `finals_withdrawn_says_took_back_with_reason`, `studio_note_only_when_marked_for_client` (audit `data.send_to_client`, Plan 6's shape), `milestone_done_in_app_only`;
  - recorded: `recorded_for_you_every_kind` (each history kind of the phrase table, recorded via its Plan 3B/4 route function → the exact sentence, via phrase and date; recipients = deciders, else all; the recorder excluded; **nothing** on a project without client login); `recorded_for_you_never_names_the_recorder`; `every_recordable_kind_has_a_phrase` (iterates `HistoryKind` values that can carry `on_behalf_id` under 0021/0022's honest check); `recorded_by_colleague_to_other_leads_only`;
  - studio: `client_approved_version_and_items`, `extra_round_requested_to_deciders`, `plan_confirmed_client_and_recorded_wording`, `date_change_answered_skips_client_approval_source`, `assigned_to_you_comment_milestone_task`, `dates_changed_batched_and_client_approval_wording`, `client_late_to_requesters`;
  - safety: `client_texts_carry_no_studio_data` (compose every client event with fixture facts; scan title, body, email text and WhatsApp params for the fixture's studio names, artist names, internal labels and a logged comment's body); `whatsapp_params_match_template_counts` (every W event's params length equals the template's); `html_escapes_facts` (a note `<script>` stays text).
- [ ] **Step 2: Run.** `cargo test -p notify --test it catalogue::`, `cargo test -p domain notify`. Expected: FAIL.
- [ ] **Step 3: Implement** facts loaders (one query per event, reading as `xp_notifier`), wording, links (review `/projects/{p}/versions/{v}`, plan `/projects/{p}#plan`, requests `/projects/{p}#requests`, history `/projects/{p}/history?entry={id}` (Plan 6 contract), delivery `/projects/{p}/delivery`, My work `/my-work`, schedule `/schedule?from=`, settings `/settings/notifications`), and the relevance rules of D11.
- [ ] **Step 4: Playwright (write, do not run)** `notify-recorded.spec.ts`: `lead_records_plan_client_gets_on_your_behalf` (record via `recordDecision()`, drain, the client's bell and the captured email carry the exact sentence and no studio name; the other Lead's bell says "{Recorder} recorded the client's confirmation…"; the recorder's bell has nothing); `withdrawn_final_notifies_downloaders`.
- [ ] **Step 5: Run** the S2 subsets and the whole `notify` suite. Expected: PASS.
- [ ] **Step 6: Commit** `feat(notify): every catalogue event with audience-exact wording, recorded-on-your-behalf messages and email layout`.

### S3: Webhooks, deliverability and the admin page (Sonnet, lane D)

**Files:**
- Create: `crates/notify/src/webhooks/{mod.rs, sns.rs, meta.rs, unsubscribe.rs}`; `crates/notify/src/maintenance.rs` additions (rate guard); `crates/api/src/routes/{hooks.rs, admin_notify.rs}`; `crates/api/tests/it/{hooks.rs, admin_notify.rs}`; `crates/notify/tests/it/webhooks.rs`; `crates/notify/tests/fixtures/{sns_*.json, meta_*.json}`; `web/src/routes/(app)/admin/notifications/{+page.server.ts, +page.svelte}`; `web/src/routes/unsubscribe/{+page.server.ts, +page.svelte}`; `web/tests/e2e/notify-admin.spec.ts`.
- Modify: register files; `web/src/lib/admin/{access.ts (the new admin page, `settings.manage` or `users.manage`), errors.ts}`.

**Interfaces:**
```rust
// notify/src/webhooks/sns.rs
pub enum SnsMessage { Confirm { subscribe_url: String }, Notification { message: String }, Unsubscribe }
pub trait CertFetcher: Send + Sync { async fn pem(&self, url: &str) -> Result<String, WebhookError>; }   // cached 24 h; host rule
pub async fn verify(body: &[u8], topic_arn: &str, certs: &dyn CertFetcher) -> Result<SnsMessage, WebhookError>;
pub enum SesEvent { Bounce { permanent: bool, recipients: Vec<String>, message_id: String },
                    Complaint { recipients: Vec<String>, message_id: String }, Delivery { message_id: String }, Other }
pub fn parse_ses(message: &str) -> Result<SesEvent, WebhookError>;
pub async fn apply_ses(conn: &mut PgConnection, e: &SesEvent, now: DateTime<Utc>) -> Result<(), sqlx::Error>;
// notify/src/webhooks/meta.rs
pub fn verify_signature(body: &[u8], header: Option<&str>, app_secret: &[u8]) -> bool;   // constant time
pub enum MetaEvent { Status { message_id: String, status: String, error_code: Option<i64> },
                     Inbound { from_e164: String, text: String } }
pub fn parse(body: &[u8]) -> Result<Vec<MetaEvent>, WebhookError>;
pub fn is_stop(text: &str) -> bool;
pub async fn apply_meta(conn: &mut PgConnection, e: &MetaEvent, now: DateTime<Utc>) -> Result<(), sqlx::Error>;
// notify/src/webhooks/unsubscribe.rs
pub fn token(key: &[u8; 32], user: UserId, category: Category, expires: NaiveDate) -> String;
pub fn check(key: &[u8; 32], token: &str, today: NaiveDate) -> Option<(UserId, Category)>;   // 60-day expiry
```
```
POST /api/hooks/ses                 SNS-signed; 204 | 403 | 413
GET  /api/hooks/whatsapp            hub.mode/verify_token/challenge → 200 challenge | 403
POST /api/hooks/whatsapp            X-Hub-Signature-256; 200 (always, after verification, so Meta does not retry valid bodies) | 403 | 413
POST /api/notify/unsubscribe?t=     one-click (RFC 8058) → 204 | 404 (bad/expired token)
GET  /api/admin/notify              settings.manage or users.manage → {email:{paused?, bounce_rate, complaint_rate, sends_30d},
                                     whatsapp:{unique_24h, limit, templates_approved}, failed_7d:[{event, channel, count}],
                                     people:[{user_id, name, email_suppressed?, whatsapp_opted_out, whatsapp_unreachable}]}   (people only with users.manage)
POST /api/admin/notify/email/resume settings.manage → 204 (audited `notify.email_resumed`)
```
- The API routes call the `notify` library (the API crate depends on `notify`). Webhook and unsubscribe writes have no signed-in user, so they go through the definer functions F created in 0028 section 8; S3 writes no SQL schema. Forwarding an inbound WhatsApp reply writes an outbox row through `app.notify_apply_provider_event` (kind `inbound`), and the notifier composes and sends the forward.
- [ ] **Step 1: Failing tests.**
  - `webhooks.rs`: `sns_accepts_signed_v1_and_v2` (fixtures signed by a test CA and key generated in the test; the fetcher serves its PEM under an `sns.ap-south-1.amazonaws.com` URL); `sns_rejects_forged` (bad signature, other topic, cert from another host, http URL, missing fields); `subscription_confirm_only_for_our_topic`; `bounce_suppresses_and_skips` (permanent → suppressed, queued email sends skipped; transient → recorded only); `complaint_suppresses`; `delivery_marks_delivered`; `meta_rejects_bad_signature`; `meta_failed_status_falls_back`; `unreachable_131026_skips_whatsapp_30_days`; `stop_reply_opts_out` (each STOP word, any case; consent row `stop_received`); `other_inbound_is_forwarded` (Q4 recipients; text escaped; no auto-reply sent); `unsubscribe_token_roundtrip_and_expiry`; `rate_guard_pauses_and_alerts` (200 sends, 10 bounces → paused, alert raised once, OTP path unaffected).
  - api: `hooks_need_no_session_and_reject_unsigned`; `admin_notify_needs_capability`; `people_list_needs_users_manage`; `resume_is_audited`.
- [ ] **Step 2: Run.** `cargo test -p notify --test it webhooks::`, `cargo test -p api --test it hooks:: admin_notify::`. Expected: FAIL.
- [ ] **Step 3: Implement.** The admin page shows the paused banner with **Resume notification email**, rates with plain sentences ("2 of 340 emails bounced in 30 days (0.6%)"), WhatsApp use against the limit, failures by event, and (with `users.manage`) people who cannot be reached. `/unsubscribe` shows one button "Stop {category} emails" posting the token; it never signs anyone in.
- [ ] **Step 4: Playwright (write, do not run)** `notify-admin.spec.ts`: `admin_sees_paused_email_and_resumes`; `unsubscribe_page_mutes_category`.
- [ ] **Step 5: Run** the S3 subsets, clippy, `npm run check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(notify): signed SES and WhatsApp webhooks, bounce and complaint suppression, STOP opt-out, one-click unsubscribe, admin notification page`.

### S4: Reminders, digest and double-booking scan (Sonnet, lane E)

**Files:**
- Create: `crates/notify/src/{waiting.rs, reminders.rs, digest.rs, clashes.rs}`; `crates/notify/tests/it/{reminders.rs, digest.rs}`; `web/tests/e2e/notify-reminders.spec.ts`.
- Modify: `crates/notify/src/runner.rs` (scheduler hooks); `crates/domain/src/notify/wording.rs` (reminder, digest, double-booked).

**Interfaces:**
```rust
// notify/src/waiting.rs
pub enum WaitingKind { Review, Plan, DateChange }
pub struct Waiting { pub kind: WaitingKind, pub project: ProjectId, pub subject: Uuid, pub since: NaiveDate, pub due: NaiveDate,
                     pub milestone: Option<String>, pub version_number: Option<i32> }
pub async fn client_waiting(conn: &mut PgConnection, today: NaiveDate) -> Result<Vec<Waiting>, sqlx::Error>;
    // projects with ≥ 1 active client member only; review: ReviewState::WithClient, due = feedback_due_on;
    // plan: status Sent, since = sent day; date change: pending, since = requested day; due = remind::default_due(since)
pub fn due_for(kind: WaitingKind, since: NaiveDate, feedback_due: Option<NaiveDate>, cal: &Calendar) -> NaiveDate;
// notify/src/reminders.rs
pub const SCAN_AT_IST: NaiveTime = 09:30;
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32 /*outbox rows*/, NotifyError>;   // idempotent per day
// notify/src/digest.rs
pub const DIGEST_AT_IST: NaiveTime = 09:00;
pub struct DigestSections { pub waiting: Vec<…>, pub overdue: Vec<…>, pub at_risk: Vec<…>, pub due_this_week: Vec<…>, pub recorded_yesterday: Vec<…> }
pub async fn sections_for(conn: &mut PgConnection, user: &Principal, today: NaiveDate) -> Result<DigestSections, sqlx::Error>;
pub fn is_empty(s: &DigestSections) -> bool;
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32, NotifyError>;   // working days only (Q6)
// notify/src/clashes.rs
pub const SCAN_AT_IST: NaiveTime = 09:15;
pub async fn scan(db: &PgPool, now: DateTime<Utc>) -> Result<u32, NotifyError>;  // domain::schedule::overbookings over today..+30 d
```
- Health, turn and overdue use `domain::planning` (`health`, `turn`, `turn_due`, `client_overdue_days`) over the same facts the Projects home uses; the digest never recomputes them differently.
- [ ] **Step 1: Failing tests.**
  - `reminders.rs`: `review_reminders_follow_the_steps` (fixed clock walked day by day across a Sunday and a holiday: exactly `DayBefore`, `DueDay`, `Overdue 1–3`, then silence); `plan_and_date_change_due_two_working_days_after` (Q1); `no_reminder_on_the_first_day`; `reminder_stops_when_done` (approved between scan and send → cancelled); `reminder_stops_when_recorded`; `never_without_client_login`; `scan_is_idempotent` (two scans, two notifiers → one row per step); `catch_up_after_restart` (notifier down at 09:30, up at 11:00 → today's reminders created once); `reminder_goes_to_people_who_can_act_else_all`.
  - `digest.rs`: `digest_sections_on_fixture` (each section's rows and their wording); `digest_skipped_when_empty`; `digest_only_to_capability_holders`; `digest_email_only`; `digest_working_days_only` (Q6); `recorded_yesterday_uses_ist_day`; `double_booked_once_per_interval_per_day`.
- [ ] **Step 2: Run.** `cargo test -p notify --test it reminders:: digest::`. Expected: FAIL.
- [ ] **Step 3: Implement.** The runner calls each scan every 60 s; a scan acts only at or after its IST time and only once per IST day (dedupe keys make repeats harmless). Digest email: one section per heading with at most 10 rows each ("and 4 more"), links to the projects; subject "Studio summary, Tue 2 Dec".
- [ ] **Step 4: Playwright (write, do not run)** `notify-reminders.spec.ts`: `client_reminder_lands_on_review` (fixture review due tomorrow; drain at 09:31 IST; the captured WhatsApp is `xp_reminder` with "due tomorrow"; its `/n/{id}` opens the review).
- [ ] **Step 5: Run** the S4 subsets and the whole `notify` suite. Expected: PASS.
- [ ] **Step 6: Commit** `feat(notify): reminders for client decisions, daily studio digest and double-booking notices`.

---

## The gate (one verification pass, three reviewers and QA, one fix round)

### G1: One verification run (Sonnet)

- [ ] On `plan-07-notifications` with every slice merged:
  - `cargo test --workspace --no-fail-fast` in the background with output to a file; read the tail;
  - `cargo clippy --workspace --all-targets -- -D warnings`, with and without `--features test-endpoints`;
  - `cd web && npm run check && npx vitest run && npx playwright test` (lane D offsets). **This is the first and only run of the Playwright specs written by the slices.**
  - Record the counts.
- [ ] Measure and record: commit → send p95 (fake senders, 200 events); commit → browser hint p95 (two Playwright contexts, 50 changes); hub memory with 200 idle streams.
- [ ] Apply 0028 to a **copy** of the dev database and check: `xp_notifier` exists with its grants; the two capabilities are on the built-in roles; custom roles untouched; a sample of existing writes still succeeds (the triggers).
- [ ] `docker compose -f deploy/docker-compose.yml config` validates with the new service (`scripts/check-compose.ps1`).

### G2: Three reviewers and one browser QA pass (in parallel; at most 3 heavy agents across Plans 6–8)

- [ ] **Reviewers (Opus, read-only)**, each with the spec, this plan, the Review Focus and the branch diff; each writes `.superpowers/sdd/review-plan-07/<lens>.md` with a verdict and IDs:
  - **S security:** client-safe wording and hints (Focus 1), webhook verification (6), `xp_notifier` grants and policies, definer functions (`search_path`, argument checks), unsubscribe tokens, `/n/{id}` access, live re-authorisation (8), secrets never logged, no recipient data in logs.
  - **C correctness:** the producer triggers under every existing write path, outbox and send claims, leases and fencing, idempotency, batching races, quiet hours and DST, reminder steps and calendars, the horizon cursor, hub lag and reset, retention (Focus 2, 3, 4, 7, 8).
  - **P product:** every owner decision met, every catalogue row's wording against this plan, the recorded-for-you sentence verbatim, settings clarity, the first-sign-in notice, the admin page sentences, the template drafts' fitness for Meta approval, phone layouts, WCAG of the bell, list and settings (Focus 5).
- [ ] **Browser QA (Sonnet)**, one tester; writes `.superpowers/sdd/plan-07-qa/REPORT.md` with steps, severity and screenshots: two browsers (studio and client) through a whole review round, a recorded decision, a plan and date change, finals released and withdrawn; the bell and list; settings at 1280 and 375 px; live updates with the network toggled offline and back; keyboard-only use of the bell and settings; captured messages read through `/api/test/notify/sent`.

### G3: One fix round (model by finding: Opus for engine, triggers, live; Sonnet for wording and web)

- [ ] Merge the reports, keeping duplicates merged and IDs kept.
- [ ] Fix every Critical and Important item **test-first**. Schema fixes go in **0029**.
- [ ] The fix round's own test run is the only re-verification: the touched modules, clippy, `npm run check`, and the touched Playwright specs.
- [ ] Minors are deferred with a line in the record. Anything that needs a product decision goes to the owner and is **not** decided silently.

### G4: Record, spec amendment, README (Sonnet)

- [ ] `docs/superpowers/plans/2026-12-01-plan-07-record.md`: what exists; D1–D32, the rulings and the owner's answers; measured latencies; QA and review results; deferred items; **never verified here**: real SES and WhatsApp sends (the owner's live smoke test), real phones switching networks, Meta template approval.
- [ ] Spec, marked "Changed (Plan 7)": §9 (the event catalogue, channels per event, reminders, quiet hours, digest, fallback rules, SES separation); §10 (live updates are SSE from the API fed by `live_events`; no Centrifugo; the notifier service and `xp_notifier`).
- [ ] README: the notifier service, the new env names (no values), the drain/sent test endpoints, and the owner's live smoke test.
- [ ] Commit `docs: Plan 7 record, spec amendment and README`. The orchestrator merges into `main` in the order set in Task 0.

---

## Living next to Plans 6 and 8 (shared files and the merge rule)

**Plan 7 owns all sending.** Plan 6 records intents; Plan 8's alerts call Plan 7's API. Neither plan sends a message or writes notification tables directly.

**Shared files** (each plan adds lines in its own block, headed `// Plan 6` / `// Plan 7` / `// Plan 8` or `# Plan 7` where comments exist):

| File | Plan 7 adds |
|---|---|
| `Cargo.toml` (workspace) | member `crates/notify`; deps `x509-cert`, `rsa`, `tokio-stream` |
| `crates/domain/src/{lib.rs, capability.rs, can.rs}` | `pub mod notify;`; 2 capability rows; `CATALOGUE_ROWS` |
| `crates/db/src/{lib.rs, roles.rs, testing.rs}` | 2 module lines; `Cap::AlertsReceive` in Lead's exclusion list; `notifier_pool()` |
| `crates/api/src/{lib.rs, routes/mod.rs, openapi.rs, state.rs, main.rs}` | route registration; `live` field and hub start |
| `crates/{db,api}/tests/it/main.rs`, `crates/api/tests/it/openapi.rs` | `mod` lines; route list |
| `web/src/routes/(app)/+layout.svelte` | `NoticeBell`, `WhatsAppNotice`, `LiveInvalidator`, `LiveStatus`, time-zone capture |
| `web/src/lib/admin/{errors.ts, access.ts}` | one "Plan 7" block; the notifications admin page |
| `web/src/lib/api/{openapi.json, schema.d.ts}` | **regenerated only** (`npm run gen:api` after every merge) |
| `deploy/{docker-compose.yml, .env.example, api.Dockerfile, Caddyfile}` | the `notifier` service and its env; the binary; the `/api/live` block |
| `deploy/{initdb/01-roles.sql, initdb-prod/01-roles.sh, roles/}`, `scripts/{test-db.ps1, dev-db.ps1}` | role `xp_notifier` |
| `web/playwright.config.ts` | `NOTIFIER_DATABASE_URL` per worker |
| `README.md` | one section |

**Merge rule:**
1. The second plan to merge keeps **both** sides of every shared file; no shared file is ever reverted.
2. `CATALOGUE_ROWS` = 44 + each plan's additions (Plan 7: +2). Capability keys never collide: Plan 7 owns `notify.*` and `alerts.receive`.
3. Generated files are regenerated, never hand-merged; `openapi_lists_all_routes` must pass after the merge.
4. Migrations never reference another parallel plan's objects (0028 references nothing from 0026/0027/0030/0031). Merge order into `main` follows Task 0 Step 1's migrator rule.
5. Signatures listed in the contracts below are frozen once F merges; a change needs a note to the other orchestrators and the second merge adapts the call sites.
6. After each merge into `main`, the merging orchestrator runs the touched crates' tests and `npm run check` once (not the full gate).

## Contracts with Plan 6 (client home) and Plan 8 (hardening)

### Plan 6 (client home and progress) → Plan 7
- **Studio note "Also send to the client":** Plan 6's notes route writes the existing audit action `studio_note.posted` with `data = {cleared, send_to_client: true|false, note_id}` (target `project`). Plan 7 sends `StudioNote` for `send_to_client = true` and `cleared = false`. Plan 6 sends nothing itself.
- **"Needs you" and reminders agree.** Both use the Plan 4 contract sources (reviews `WithClient`, Sent plans, pending date changes). Plan 7's `notify::waiting::client_waiting` is the reminder side. **Whichever plan merges second adds `needs_you_and_reminders_agree`** (the same fixture yields the same items per person); if Plan 6 exposes a pure function for the item rules, `waiting.rs` switches to it in that merge. An item recorded by the studio leaves both at once.
- **Project contact:** when Plan 6 provides the project contact (the Lead named on the client page), Plan 7 uses it as email `Reply-To` and as the recipient of forwarded WhatsApp replies (Q4) through one function, `notify::facts::project_contact(conn, project) -> Option<Contact>`; until then `NOTIFY_REPLY_TO`.
- **History link:** Plan 7 links recorded decisions to `/projects/{p}/history?entry={id}`. If Plan 6's "See all history" page uses another path, the second merge changes `notify::links::target` only.
- **Live:** Plan 6's pages declare `depends('app:home')`, `depends('app:project:' + id)`, `depends('app:history:' + id)`; Plan 7's invalidator refreshes them. Plan 6 does no polling of its own.
- **Recent decisions** shown by Plan 6 come from `project_history`; Plan 7's messages come from the same rows, so the wording of "On your behalf" entries matches (`via_phrase`, `agreed_on`, note).

### Plan 8 (hardening, audit viewer, export, deploy, CI, admin alerts) → Plan 7
- **Admin alerts reuse Plan 7's senders:**
  - In-process (API, worker, notifier, any Rust code with a DB connection): `notify::alerts::raise(conn, &AdminAlert { kind, dedupe_key, title, detail }, now) -> Result<bool, sqlx::Error>` (F). It writes an outbox row through `app.notify_raise_alert`, executable by `xp_app`, `xp_worker` and `xp_notifier`. Recipients: holders of `alerts.receive` (Admin). Channels: in-app, email and WhatsApp (`xp_admin_alert`). Dedupe: the same `dedupe_key` within 6 h is dropped. Quiet hours: **(Q3)**, default bypass.
  - Out of band (host cron, the backup container, a disk check): `xp-notifier alert --kind <k> --title <t> --detail <d>` (S1). It uses the database when reachable; otherwise it sends one email directly through SES to `ALERT_FALLBACK_EMAIL` (Plan 8 adds that env name).
  - `AlertKind` values Plan 8 uses: `SiteDown`, `DiskFull`, `BackupFailed`, `ManyDecisionsRecorded`. Plan 7 itself uses `EmailPaused`, `WhatsAppLimitNear`, `DeliveryFailing`. Plan 8 adds kinds only by appending to the enum (and the SQL check in its own migration, 0030).
  - **"Site down" cannot depend on the site:** Plan 8's external uptime check alerts by its own means; Plan 7's path covers everything detectable while the stack runs.
- **Deploy:** Plan 8's VPS deploy and CI run the `notifier` service, create `xp_notifier`, set the new env names, keep the `/api/live` Caddy block (no compression, `flush_interval -1`), and run `cargo test -p notify`. CI never sets `NOTIFY_EMAIL=on` or `NOTIFY_WHATSAPP=on`.
- **Audit viewer:** Plan 7 writes one audit action, `notify.email_resumed`. Personal notification settings are not audited (WhatsApp consent has its own append-only history). The viewer may filter `notify.*`.
- **Personal data export and deletion** include `notify_profiles`, `notify_prefs`, `whatsapp_consent`, `notifications`, `notify_sends` (metadata only; payloads are nulled when final).
- **Rate limits:** Plan 8 may add per-IP limits to `/api/hooks/*` and `/api/notify/unsubscribe`; Plan 7 enforces body size and signatures.
- **Monitoring:** the notifier's heartbeat healthcheck. The notifier and the hub each log one `tracing` line every 60 s with the oldest pending outbox age, queued and failed send counts, and the open stream count; Plan 8 decides how to export them.

## Owner actions (the owner does these; nothing here is automated)

1. **Submit the 16 WhatsApp templates** in the table above to Meta (WhatsApp Manager → Message templates), category Utility, language English, with the samples. The link button needs the final domain (Q5). List the approved names in `WHATSAPP_APPROVED_TEMPLATES`.
2. **SES:** create the configuration set named in `SES_NOTIFY_CONFIGURATION_SET`; verify the notification sending subdomain for `SES_NOTIFY_FROM` (DKIM); add an **SNS event destination** for Bounce, Complaint, Delivery, Reject and Rendering failure; create the SNS topic and an **HTTPS subscription** to `https://<APP_HOST>/api/hooks/ses` (the portal confirms it); put the topic ARN in `SES_SNS_TOPIC_ARN`. Confirm the account is out of the SES sandbox.
3. **WhatsApp:** in the Meta app, set the webhook URL `https://<APP_HOST>/api/hooks/whatsapp`, a verify token (`WHATSAPP_WEBHOOK_VERIFY_TOKEN`), subscribe to the `messages` field, and put the app secret in `WHATSAPP_APP_SECRET`. Check the number's messaging limit tier and quality rating.
4. **Billing (§16):** move the WhatsApp account to **INR billing before 31 Dec 2026** or messages stop in January 2027; utility templates are paid even inside the 24 h window since 1 Oct 2026.
5. **New env names** in `deploy/.env` (values never shared with agents): `NOTIFIER_DB_PASSWORD`, `NOTIFY_EMAIL`, `NOTIFY_WHATSAPP`, `SES_NOTIFY_FROM`, `SES_NOTIFY_CONFIGURATION_SET`, `SES_SNS_TOPIC_ARN`, `NOTIFY_REPLY_TO`, `WHATSAPP_APP_SECRET`, `WHATSAPP_WEBHOOK_VERIFY_TOKEN`, `WHATSAPP_NOTIFY_LANGUAGE`, `WHATSAPP_APPROVED_TEMPLATES`, optionally `WHATSAPP_DAILY_UNIQUE_LIMIT`, `NOTIFY_SEND_CONCURRENCY`, `SES_NOTIFY_MAX_PER_SECOND`.

## Manual live smoke test (the owner, once, before switching on in production)

Prerequisites: owner actions 1–5 done; a test client account on a test project with the owner's own second email and phone.
1. Set `NOTIFY_EMAIL=on` only; restart the notifier. **Settings → Send me a test message**: the email arrives from the notification address with a working "Open" link.
2. Set `NOTIFY_WHATSAPP=on`; restart. Send the test again: the WhatsApp template arrives; tapping "Open" lands on the settings page after sign-in.
3. Share a version to the test client: WhatsApp `xp_review_ready` and the email arrive; the link opens the review.
4. Record a plan confirmation for the test client: "Recorded on your behalf…" arrives with the note and no studio name.
5. From the test phone, reply **STOP**: the settings page shows WhatsApp off; the next share arrives by email only.
6. Add a project member with `bounce@simulator.amazonses.com` and share: the person shows as bounced on the admin page; repeat with `complaint@simulator.amazonses.com`.
7. Set the test client's time zone to one where it is night; share: nothing arrives until 9 am there (check the admin page's held count).
8. On a phone, open a review on Wi-Fi, switch to mobile data, have the studio post a share: the page updates within a minute without reloading.
9. Sign-in codes still arrive at once at night.

---

## Open questions for the owner (ask in one batch before F; recommendations in bold)

1. **Reminders need a due day. Reviews have one ("feedback due"); a sent plan and a date-change request don't.** **Recommendation: treat them as due 2 working days after the studio sends them** (so the client hears "due tomorrow" the next working day, then on the due day, then up to 3 times every 2 working days). The alternative is a due date the Lead types when sending, which adds a field to two dialogs. (D18)
2. **Who in the studio gets project messages?** **Recommendation: everyone who could act on them (both Leads and the Admins), each able to mute categories.** The alternative, only the project's contact Lead (Plan 6), is quieter for the co-founder but loses messages when that Lead is away. (D3)
3. **Admin alerts at night** (backups failing, disk full, many decisions recorded): **Recommendation: alerts ignore quiet hours** and go at once; everything else waits until 9 am. (D8)
4. **When a client replies to a WhatsApp message** (for example "If this isn't right, reply to the studio"), the reply reaches the portal's WhatsApp number, not a person. **Recommendation: forward each reply by email to the project's contact Lead (or the studio inbox `NOTIFY_REPLY_TO`) and show it in their notifications; send no automatic answer.** (D16)
5. **WhatsApp templates and the domain.** A template's "Open" button needs the final web address, and the domain is not chosen yet. **Recommendation: choose the domain first, then submit the templates with the button** (approval usually takes a day). The alternative is templates with the link written in the text, which look worse and must be re-submitted later to get a button.
6. **Daily summary on Sundays and holidays:** **Recommendation: send it on studio working days only** (the Admin-editable calendar), so nobody gets a Sunday summary of things nobody can act on until Monday. (D19)

## Self-review (done while writing)

- **Owner decisions covered:** both channels for everyone with both (D4, S1 `review_ready_reaches_senders_and_approvers`); mutes (D5, S5); WhatsApp opt-out always honoured (D6, S1, S3 `stop_reply_opts_out`); fallback to email (D7, S1 `fallback_to_email_ignores_email_mute`, S3 `meta_failed_status_falls_back`); reminder timing and stop rules and no client login (D18, F `reminder_steps_table`, S4); quiet hours with sign-in codes at once (D8, F `quiet_hours_table`, S1 `held_until_nine_local`, smoke step 9); daily 9 am IST digest, skipped when empty (D19, S4); keys by name only and live sending by config (D13, How we work, Owner actions); templates drafted early (template table, Task 0 Step 4).
- **30 Nov notes for Plan 7:** recorded decisions notify the client deciders or all, nothing without a login (catalogue, S2 `recorded_for_you_every_kind`); the exact wording and no recorder name (S2); source = history rows in the same transaction (D1, F `outbox_row_only_when_committed`); the other Leads told, the recorder not (S2 `recorded_by_colleague_to_other_leads_only`); reminders stop on record (D11, S4); live channels never carry logged comments or drafts (D22, S6); withdrawn finals (catalogue, S2).
- **Plan 4 and Plan 5 contracts:** `round.sent` one message per round; extra rounds to deciders and back to senders; approvals; `comment.assigned`; shares to senders; `review.reopened`; on-behalf decisions; live replaces the 20 s poll (S6); `source = schedule` events: assignments, dates changed batched per person per 10 min, double-booked to Leads once a day per interval, never the artist (catalogue, S4); live replaces the 60 s schedule refresh (S6).
- **Spec:** §9 event list and channels (catalogue), batching (D10), SES configuration-set separation (D14), bounce limits (D15, §16), WhatsApp limits and billing (D17, Owner actions); §10 outbox and idempotency (D1, D12), live updates with gap-free recovery (D21–D24, deviation from Centrifugo recorded for G4); §3 re-authorisation (D25); §14 network switches (D24, S6 Playwright, smoke step 8); §15 time zones (D9).
- **Type consistency:** `Channel`, `Category`, `EventKey`, `EventSpec`, `Quiet`, `SourceRef`, `Step`, `Template`, `Composed`, `WaMessage`, `EventFacts`, `Who`, `AdminAlert`, `AlertKind`, `Contact`, `Notice`, `Senders`, `NotifierConfig`, `FanoutReport`, `DeliverReport`, `Relevance`, `Hint`, `Batch`, `Topic`, `Audience`, `Subscription`, `Waiting`, `DigestSections` are defined once (F, S1, S6, S4) and used verbatim after. New error codes: `last_channel`, `unknown_category`, `channel_not_offered`, `no_phone`, `invalid_time_zone`, `too_many_tests`, `live_busy` (503).
- **Biggest risks to watch:** a trigger bug blocking business writes (D1's "interpret nothing" and F's whole-suite run); recipients drifting from `can()` (F parity test); a leak through client wording (S2 scan test) or live hints (S6); duplicates after crashes (D12, documented bound); Meta rejecting a template (Q5, owner action 1); the horizon held back by a long transaction (D23 timeout).
