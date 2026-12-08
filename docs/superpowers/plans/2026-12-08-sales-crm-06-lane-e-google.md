# Sales CRM — Lane E: Google (email and meetings) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** each rep connects their Google account once; after that they email leads from their own address inside the CRM, replies come back into it, and a meeting with a Meet link is booked in two clicks.

**Architecture:** a per-rep Google connection (OAuth with offline access; tokens encrypted at rest). Gmail and Calendar sit behind two small adapters with fakes. A background check per connected rep reads only the mailbox changes since last time and keeps only messages to or from a known sales person.

**Tech Stack:** as the foundation; `aes-gcm` for token encryption; Google's REST APIs through `reqwest` (no Google SDK).

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §8.5, §8.8.

**Read before starting:** `crates/auth/src/google.rs` and `crates/api/src/routes/google.rs` (the existing sign-in flow: state cookie, `hd` check, fake verifier in tests — follow the same patterns). Old CRM for behaviour only: `E:\Xplorazzi\agency-twenty\agency-twenty\agency-app\src\logic-functions\{email-sent-at,email-replied-at,compose-guard}.ts`, `src\lib\email-templates\*`. Never open any `.env`.

## Global Constraints

- Overview rules 1–12. Own files only.
- Scopes asked, and no others: `https://www.googleapis.com/auth/gmail.send`, `https://www.googleapis.com/auth/gmail.readonly`, `https://www.googleapis.com/auth/calendar.events`.
- The Google account that is connected must have the same email as the signed-in portal user; anything else is refused.
- **Only mail to or from a known sales person's address is stored.** Everything else in the mailbox is skipped without being written or logged.
- Refresh and access tokens are stored only encrypted (AES-256-GCM, key from `SALES_TOKEN_KEY`, 32 bytes base64). They never appear in logs, errors, API answers or test output. With no key set, Connect is unavailable and says "Email is not set up yet".
- A person who opted out of email, or whose address bounced, cannot be emailed.
- Nothing is sent automatically. Every email and invitation is a rep's click.
- Environment variables (read in `sales_deps/google.rs`): `SALES_TOKEN_KEY`; the existing `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` are reused through `Config` (read-only).

## Owned files

`crates/db/migrations/0060_sales_google.sql` · `crates/providers/src/{google_oauth,gmail,gcal}.rs` · `crates/domain/src/sales/google/**` · `crates/db/src/sales/google/**` · `crates/api/src/routes/sales/google.rs` · `crates/api/src/sales_jobs/google.rs` · `crates/api/src/sales_deps/google.rs` · `crates/api/tests/it/sales/{google_connect,email,meetings,routes_e}.rs` · `web/src/lib/sales/google/**` · `web/tests/e2e/sales-email-meetings.spec.ts` · `docs/ops/google-setup-for-sales.md`

## Review Focus

1. Google revokes the connection (password change, admin action): sending says "Reconnect Google" and nothing is lost; the mailbox check stops instead of failing forever.
2. A reply arrives in a thread the rep started outside the CRM: it is stored only if the other side is a known sales person; a thread with a colleague cc'd stores the lead's messages, not unrelated ones.
3. The mailbox history marker has expired (rep away for weeks): the check falls back to a bounded search (messages with known addresses in the last 14 days) instead of reading the mailbox.
4. A meeting moved or cancelled in Google Calendar itself, not in the CRM: the CRM keeps its own time and does not claim to know (no two-way sync at launch); the person page says "Check your calendar if this was changed there."
5. Booking for a person in another time zone: the event is at the right instant, the copy text shows both local times.

---

### Task E1: Connect Google

**Files:** `0060_sales_google.sql`, `crates/providers/src/google_oauth.rs`, `crates/domain/src/sales/google/{mod,crypto}.rs`, `crates/db/src/sales/google/{mod,connections}.rs`, `google.rs` (routes), `sales_deps/google.rs`, test `google_connect.rs`, `routes_e.rs`

**Interfaces:**
- Produces:
  - Table `sales_google_connections (user_id primary key, studio_id, email, scopes text[], refresh_token_enc bytea, access_token_enc bytea null, access_expires_at timestamptz null, history_id text null, state 'connected'|'needs_reconnect', last_error text null, connected_at, checked_at null)`. Row visible to its own user only (and to nobody through a list).
  - `pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8>` (random 12-byte nonce prefixed) and `pub fn open(key, sealed) -> Result<Vec<u8>, CryptoError>`.
  - `trait GoogleOAuth { fn consent_url(&self, state: &str, login_hint: &str, redirect: &str) -> String; async fn exchange(&self, code: &str, redirect: &str) -> Result<Tokens, OAuthError>; async fn refresh(&self, refresh_token: &str) -> Result<Tokens, OAuthError>; async fn revoke(&self, token: &str) -> Result<(), OAuthError>; }` with `FakeGoogleOAuth`.
  - `pub async fn access_token(state: &AppState, conn, user: UserId) -> Result<String, GoogleAuthError>` — refreshes when within 2 minutes of expiry; on `invalid_grant` sets `needs_reconnect`. Used by E2 and E3.
  - `GET /api/sales/google` → `{ state: "not_set_up"|"not_connected"|"connected"|"needs_reconnect", email? }`; `GET /api/sales/google/connect` → `302` to Google (`access_type=offline`, `prompt=consent`, `include_granted_scopes=false`, state cookie as in sign-in); `GET /api/sales/google/callback` → stores, enqueues the first `google.mailbox_check`, redirects to `/sales/settings#email`; `DELETE /api/sales/google` → revoke and delete.
- [ ] **Step 1: Failing unit tests:** `seal_then_open_round_trips`; `open_with_a_wrong_key_fails`; `two_seals_of_the_same_text_differ`; `a_tampered_blob_fails`.
- [ ] **Step 2: Failing API tests:** `connect_redirects_with_exactly_the_three_scopes`; `callback_with_a_different_google_account_is_refused_and_stores_nothing`; `callback_stores_encrypted_tokens` (the row's bytes do not contain the fake token text); `a_wrong_state_is_refused`; `status_never_returns_a_token`; `disconnect_revokes_and_deletes`; `a_refresh_refused_by_google_marks_needs_reconnect`; `without_a_key_connect_is_not_set_up`.
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p domain sales::google && cargo test -p api --test it sales::google_connect` — PASS. **Commit.**

### Task E2: Email — sending, templates, brochure, replies

**Files:** `crates/providers/src/gmail.rs`, `crates/domain/src/sales/google/{mail,templates}.rs`, `crates/db/src/sales/google/{threads,templates}.rs`, `google.rs`, `sales_jobs/google.rs`, test `email.rs`

**Interfaces:**
- Consumes: `access_token` (E1); C4 `person`, `timeline::add`, `inbox::{raise,clear}` with `Channel::Email`, `attachments`, `jobs::enqueue`.
- Produces:
  - Tables: `sales_email_threads (id, studio_id, person_id, rep_id, gmail_thread_id, subject, last_at; unique (rep_id, gmail_thread_id, person_id))`; `sales_email_messages (id, thread_id, direction 'in'|'out', gmail_message_id text, from_addr, to_addrs text[], at, snippet, body_text, has_attachments bool; unique (thread_id, gmail_message_id))`; `sales_email_templates (id, studio_id, kind 'email'|'brochure', name, subject, body, attachment_id null, link null, active bool)`, seeded with one brochure template "Xperienz brochure" (subject and body are placeholders the sales lead edits; no attachment until one is uploaded).
  - `trait Mailbox { async fn send(&self, token: &str, mail: &OutMail) -> Result<SentMail, MailError>; async fn changes_since(&self, token: &str, history_id: &str) -> Result<Changes, MailError> /* HistoryExpired is a variant */; async fn search(&self, token: &str, query: &str, max: u32) -> Result<Vec<MsgRef>, MailError>; async fn message(&self, token: &str, id: &str) -> Result<InMail, MailError>; async fn profile(&self, token: &str) -> Result<Profile, MailError>; }` with `FakeMailbox`.
  - `pub fn render(template: &Template, person, company, rep) -> Rendered` — tokens `{{first_name|there}}`, `{{company}}`, `{{rep_name}}`; unknown tokens are left visible and reported so the composer can warn.
  - `pub fn is_bounce(mail: &InMail) -> Option<String /* bounced address */>`.
  - `GET /api/sales/email/{person_id}` → `{ can_send, why_not?, threads: [{ id, subject, messages }], templates }`; `POST /api/sales/email/{person_id}/send { subject, body, thread_id?, template_id? }` (with `Idempotency-Key`) → `201`; `409 { code: "not_connected" | "needs_reconnect" | "opted_out" | "bounced" | "no_email" }`; `POST /api/sales/email/{person_id}/brochure { template_id }`; `GET|PUT /api/sales/email/templates` and `POST /api/sales/email/templates/{id}/attachment` (`sales.settings`; PDF only, at most 15 MB).
  - A send stores the message, adds a timeline entry kind `Email` ("Email sent: <subject>" or "Brochure sent: <name>"), and clears the email Inbox flag.
  - Job `google.mailbox_check { user_id }`, idempotency key per user and 3-minute slot, re-enqueues itself 3 minutes later while `state = 'connected'`: `changes_since` → for each new message, keep it only when the other party's address belongs to a sales person **owned by this rep**; store; an incoming one raises the Inbox and adds a timeline entry "Email reply: <subject>"; a bounce sets `email_bounced` and adds "Email bounced"; `HistoryExpired` → `search("newer_than:14d (from:a OR to:a …)")` in batches of 50 addresses.
- [ ] **Step 1: Failing unit tests:** `render` (fallback, missing token reported); `is_bounce` (mailer-daemon sample → the address; a normal reply → None); `relevant(mail, known_addresses)` (lead in To; lead in From; only a colleague → false).
- [ ] **Step 2: Failing API tests:** `send_goes_from_the_reps_own_address_and_is_stored`; `a_reply_in_the_thread_is_picked_up_and_raises_the_inbox`; `mail_with_no_known_person_is_never_stored` (table row count unchanged, nothing in logs captured by the test); `another_reps_lead_in_my_mailbox_is_not_stored_for_me`; `a_bounce_blocks_further_sending`; `an_opted_out_person_cannot_be_emailed`; `brochure_sends_the_template_with_its_attachment_and_writes_the_timeline`; `the_same_idempotency_key_sends_once`; `an_expired_history_marker_falls_back_to_a_bounded_search`; `needs_reconnect_stops_the_check_and_says_so_on_send`.
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::email` — PASS. **Commit.**

### Task E3: Meetings

**Files:** `crates/providers/src/gcal.rs`, `crates/domain/src/sales/google/meetings.rs`, `crates/db/src/sales/google/meetings.rs`, `google.rs`, test `meetings.rs`

**Interfaces:**
- Consumes: `access_token`; C4 `set_status` (MS with `meeting_at`), `timeline::add`, `sales_reps`.
- Produces:
  - Table `sales_meetings (id, studio_id, person_id, rep_id, at timestamptz, minutes int, attendees jsonb, meet_url text, calendar_event_id text, state 'booked'|'cancelled', created_at)`.
  - `trait Calendar { async fn create(&self, token: &str, ev: &NewEvent) -> Result<CreatedEvent /* { id, meet_url } */, CalError>; async fn update(&self, token: &str, id: &str, ev: &NewEvent) -> Result<(), CalError>; async fn cancel(&self, token: &str, id: &str) -> Result<(), CalError>; }` with `FakeCalendar`. `create` asks for a Meet link (`conferenceData.createRequest`, `conferenceDataVersion=1`) and sends invitations (`sendUpdates=all`).
  - `pub fn copy_text(person_first_name, at, rep_zone, person_zone, meet_url, rep_name) -> String` — e.g. "Hi Anita, confirming our call on Thu 11 Dec at 3:30 pm IST (2:00 pm your time). Join here: <link>. — Asha, Xperienz".
  - `POST /api/sales/meetings { person_id, at, minutes, team_user_ids: [] }` → `201 { id, meet_url, copy_text }`; `409` as E2 when not connected, plus `{ code: "no_email" }` when the person has no address (the meeting is still created without inviting them when `invite_person: false` is sent); `PATCH /api/sales/meetings/{id} { at?, minutes? }`; `DELETE /api/sales/meetings/{id}`; `GET /api/sales/meetings?person_id`.
  - Booking sets MS with the meeting time and adds a timeline entry kind `Meeting`; cancelling adds "Meeting cancelled" and leaves the status for the rep to change.
- [ ] **Step 1: Failing unit tests:** `copy_text` in the same zone (one time shown) and across zones (both shown); a half-hour-offset zone.
- [ ] **Step 2: Failing API tests:** `booking_creates_the_event_with_a_meet_link_and_invites_everyone`; `booking_sets_ms_and_the_meeting_time`; `moving_updates_the_event_and_the_person`; `cancelling_cancels_the_event_and_keeps_the_status`; `not_connected_is_refused_and_nothing_changes`; `another_reps_person_is_404`.
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::meetings` — PASS. **Commit.**

### Task E4: Web and the owner's setup guide

**Files:** `web/src/lib/sales/google/{ConnectGoogle,EmailTab,EmailComposer,SendBrochure,BookMeeting,MeetingLine,EmailSettings}.svelte`, `docs/ops/google-setup-for-sales.md`

**Interfaces:** Consumes the endpoints above and C6 prop contracts. Produces `EmailTab { personId }` (threads, composer with a template select, the "Connect Google" prompt when not connected); `SendBrochure { personId }` (one click when there is one brochure template, a small menu when several; toast "Brochure sent to Anita" with the address); `BookMeeting { personId, onbooked }` (dialog: date, time, length 30 / 45 / 60, team members, then a result view with the Meet link and the copy text with a Copy button); `EmailSettings` (connection state for the signed-in person; templates and brochure upload for `sales.settings`).

- [ ] **Step 1: Failing unit tests:** `EmailComposer.test.ts` (choosing a template fills subject and body; an unknown token shows a warning line; Send disabled with the reason when `can_send` is false); `BookMeeting.test.ts` (the default time is the next half hour inside the person's working hours; the result view shows the copy text; `onbooked` is called once).
- [ ] **Step 2: Run** `npx vitest run src/lib/sales/google` — FAIL. **Step 3: Implement.** **Step 4: Run** vitest, `npm run check` — PASS.
- [ ] **Step 5: Write** `docs/ops/google-setup-for-sales.md` for the owner: in Google Cloud Console set the consent screen to **Internal**; enable the Gmail API and the Google Calendar API; add the three scopes; add the redirect address `https://<portal address>/api/sales/google/callback`; confirm every rep's address is in the same Google Workspace; generate `SALES_TOKEN_KEY` with the one-line command given there and put it in `deploy/.env` yourself.
- [ ] **Step 6: Write** `sales-email-meetings.spec.ts` (fakes): connect; send an email from a template; a reply appears in Inbox `@integration`; send the brochure from the wrap-up card `@integration`; book a meeting and copy the text; phone width; axe clean. **Commit.**

### Done when

`cargo test -p domain sales::google`, `cargo test -p providers`, `cargo test -p api --test it sales::google_connect sales::email sales::meetings`, `npx vitest run src/lib/sales/google`, `npm run check` pass; the spec and the setup guide are written; the report lists rulings and the environment variable.
