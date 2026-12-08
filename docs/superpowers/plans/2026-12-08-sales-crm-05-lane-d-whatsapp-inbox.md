# Sales CRM — Lane D: WhatsApp and the Inbox Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** a rep chats with a lead on the company WhatsApp number from the person's page, and every reply (WhatsApp, email, missed call) waits in one Inbox until it is handled.

**Architecture:** the portal already receives Meta's webhook for this number and forwards replies to the studio. This lane adds a second destination: a message from a sales person's number is stored in a sales thread and raises the Inbox. Sending goes straight to Meta through the existing adapter, extended with free text. The Inbox is a read over the foundation's per-person flags.

**Tech Stack:** as the foundation.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §8.4, §8.6, §13.1.

**Read before starting:** portal — `crates/api/src/routes/hooks.rs`, `crates/notify/src/webhooks/meta.rs`, `crates/providers/src/whatsapp.rs`, `crates/db/migrations/0029_notifications_fixes.sql` (`notify_apply_provider_event`). Old CRM — `E:\Xplorazzi\agency-twenty\agency-twenty\docs\features\{whatsapp,inbox}\{spec,decisions}.md`, `agency-app\src\lib\whatsapp\{rules,store,meta,graph}.ts` and `whatsapp.test.ts`, `agency-app\src\lib\inbox\*`. Never open any `.env`.

## Global Constraints

- Overview rules 1–12. Besides its own files, **this lane alone** may edit the four portal files named above; the portal's existing behaviour for portal users must stay exactly as it is (its tests pass unchanged).
- **Owner's decision (8 Dec): no limits on sales sends.** Sales sends do not go through the notifier's outbox and do not count against `WHATSAPP_DAILY_UNIQUE_LIMIT`. Meta's own limit still applies; its refusal is shown to the rep in plain words.
- Free text only within 24 hours of the person's last incoming message; otherwise an approved template.
- STOP words opt out (portal behaviour kept) and also set `whatsapp_opt_out` on a matching sales person; an opted-out or do-not-contact person cannot be sent to.
- Opening a thread never marks it handled. A successful send on a channel, or Done, does.
- A message from a number that is neither a sales person nor a portal user is forwarded to the studio as today and creates nothing.
- Notifications carry no names (old decision D-005).
- Which number sales sends from is one setting: `sales_deps/whatsapp.rs` reads the optional `SALES_WHATSAPP_PHONE_NUMBER_ID` and falls back to the portal's own number, so moving sales to its own number later is a setup change.

## Owned files

`crates/db/migrations/0059_sales_whatsapp.sql` · `crates/domain/src/sales/chat/**` · `crates/db/src/sales/chat/**` · `crates/api/src/routes/sales/{whatsapp,inbox}.rs` · `crates/api/src/sales_jobs/whatsapp.rs` · `crates/api/src/sales_deps/whatsapp.rs` · `crates/providers/src/whatsapp.rs` · `crates/notify/src/webhooks/meta.rs` · `crates/api/src/routes/hooks.rs` · `crates/api/tests/it/sales/{whatsapp,inbox,routes_d}.rs` · `web/src/lib/sales/whatsapp/**` · `web/src/routes/(app)/sales/inbox/**` · `web/tests/e2e/sales-inbox.spec.ts`

## Review Focus

1. One phone number that is both a portal client and a sales person: the reply reaches the studio **and** the sales thread, once each.
2. Meta delivers the same message twice, or a status before the message: one stored message, correct status.
3. Two reps press Claim on the same unknown caller at once: one wins, the other is told.
4. A reply arrives between the rep reading and pressing Done: Done does not clear the newer reply.
5. A lead sends 50 messages in an hour: all are stored for the thread (the portal's 20-an-hour drop applies to studio forwarding only).

---

### Task D1: Sending and the thread

**Files:** `0059_sales_whatsapp.sql`, `crates/providers/src/whatsapp.rs`, `crates/domain/src/sales/chat/{mod,window,templates}.rs`, `crates/db/src/sales/chat/{mod,messages,templates}.rs`, `whatsapp.rs` (routes), test `whatsapp.rs`, `routes_d.rs`

**Interfaces:**
- Consumes: C4 `person`, `timeline::add`, `inbox::clear`, `attachments::create`, `settings`.
- Produces:
  - Tables: `sales_wa_messages (id, studio_id, person_id, direction 'in'|'out', body text, template text null, attachment_id null, wa_message_id text unique, status 'queued'|'sent'|'delivered'|'read'|'failed', error text null, sent_by null, at timestamptz, twenty_id text null)`; `sales_wa_templates (id, studio_id, name, language, preview text, params text[] /* "first_name" | "company" | "rep_name" */, active bool)`, seeded with `intro` and `cgi_call_followup`.
  - `WhatsAppSender` gains `async fn send_text(&self, to_e164: &str, body: &str) -> Result<SentId>` and `async fn media(&self, media_id: &str) -> Result<MediaBytes>`; the fake records both.
  - `pub fn window(last_inbound: Option<DateTime<Utc>>, now) -> Window { Open { minutes_left: i64 } | TemplateRequired }`; `pub fn fill(params: &[String], person, rep) -> Vec<String>` (missing first name → "there").
  - `GET /api/sales/whatsapp/{person_id}?before&limit` → `{ messages, window, opted_out, can_send, templates }`.
  - `POST /api/sales/whatsapp/{person_id}/send { text } | { template }` with an `Idempotency-Key` header → `201 { message }` | `409 { code: "template_required" | "opted_out" | "do_not_contact" | "no_main_number" }` | `502 { code: "provider_refused", message }`.
  - `GET|PUT /api/sales/whatsapp/templates` (`sales.settings`).
  - A send writes a timeline entry kind `WhatsApp` only for the first outgoing message of a day per person (the thread holds the rest), and clears the WhatsApp Inbox flag with `seen_at = now`.
- [ ] **Step 1: Failing unit tests:** port the window and STOP cases from `whatsapp.test.ts` into `window.rs`; `fill` cases; adapter body shape for `send_text`.
- [ ] **Step 2: Failing API tests:** `free_text_inside_the_window_is_sent_and_stored`; `outside_the_window_text_is_refused_and_a_template_goes`; `an_opted_out_person_cannot_be_sent_to`; `the_same_idempotency_key_sends_once`; `a_provider_refusal_is_shown_and_stored_as_failed`; `sales_sends_do_not_touch_the_notifier_counters`; `another_reps_thread_is_404`.
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p providers whatsapp && cargo test -p api --test it sales::whatsapp` — PASS. **Commit.**

### Task D2: Incoming messages on the shared number

**Files:** `crates/notify/src/webhooks/meta.rs`, `crates/api/src/routes/hooks.rs`, `0059` (a wrapper around the portal's rate drop so it applies to studio forwarding only), `crates/db/src/sales/chat/inbound.rs`, `sales_jobs/whatsapp.rs`

**Interfaces:**
- Consumes: C4 `owner_of_phone`, `inbox::raise(.., Channel::WhatsApp, ..)`, `hint_user`.
- Produces: `pub async fn sales_inbound(tx, studio, event: &MetaEvent, now) -> Result<SalesHandled>` called from the webhook handler **before** the existing portal handling, which then runs unchanged; delivery and read statuses update `sales_wa_messages.status` by `wa_message_id`; media messages enqueue `chat.fetch_media { message_id, media_id }` (stores an attachment, body "(picture)" / "(document)" until it arrives); job `chat.number_health` (daily: reads the number's quality rating from Meta and writes the setting `NumberHealth`).
- [ ] **Step 1: Failing API tests** (posting signed webhook bodies as the existing `hooks.rs` tests do): `a_reply_from_a_sales_person_lands_in_the_thread_and_raises_the_inbox`; `a_reply_from_a_portal_user_is_forwarded_as_before_and_makes_no_sales_message`; `a_number_that_is_both_does_both_once`; `an_unknown_number_is_forwarded_and_creates_nothing`; `stop_opts_out_the_sales_person_and_does_not_raise_the_inbox`; `a_duplicate_delivery_stores_one_message`; `fifty_messages_in_an_hour_are_all_in_the_thread`; `delivered_and_read_statuses_update_the_out_message`; `a_picture_becomes_an_attachment`. Plus: the existing `hooks` test module passes untouched.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::whatsapp hooks && cargo test -p notify` — PASS. **Commit.**

### Task D3: Inbox API

**Files:** `crates/domain/src/sales/chat/inbox.rs`, `crates/db/src/sales/chat/inbox.rs`, `inbox.rs` (routes), test `inbox.rs`

**Interfaces:**
- Produces:
  - `GET /api/sales/inbox?filter=mine|unassigned|all&channel=whatsapp|email|call&cursor` → `{ items: [{ person_id, name, company_name, owner_id, channels: [{ channel, at }], waiting_since, preview }], next_cursor }`, oldest waiting first. `all` needs `sales.see_all`; a rep's default view is mine plus unassigned.
  - `GET /api/sales/inbox/count` → `{ count }` (ignores the channel filter).
  - `POST /api/sales/inbox/{person_id}/done { seen_at }` → clears every flag not newer than `seen_at`; returns `{ undo_token }` valid 8 s. `POST /api/sales/inbox/undo { undo_token }` restores the flags only if still clear and no newer message arrived.
  - `POST /api/sales/inbox/{person_id}/claim` → assigns an unassigned person (and company) to the caller; `409 { code: "already_claimed" }` if someone else got there. Sending or Done on an unassigned row answers `409 { code: "claim_first" }`.
  - Every change sends `hint_user` to the owner and `hint_all` on topic `sales_inbox`.
- [ ] **Step 1: Failing API tests:** `rows_are_oldest_first_and_carry_every_waiting_channel`; `a_rep_sees_mine_and_unassigned_only`; `count_ignores_the_channel_filter`; `done_clears_and_undo_restores`; `done_does_not_clear_a_newer_reply`; `undo_after_a_new_reply_restores_nothing_twice`; `two_claims_at_once_one_wins`; `sending_to_an_unassigned_row_needs_a_claim`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::inbox` — PASS. **Commit.**

### Task D4: WhatsApp tab, menu item, Inbox page, settings (web)

**Files:** `web/src/lib/sales/whatsapp/{WhatsAppTab,Thread,Composer,TemplatePicker,WhatsAppSettings,InboxList,InboxPane,MissedCallPane,menu.ts,notify.ts}.svelte|ts`, route `inbox/+page`

**Interfaces:**
- Consumes: C6 `MenuItem`; live topics `sales_inbox`, `sales_person`; `EmailTab` (lane E stub) for the email pane; `callItem` (lane C) for "Call back" in the missed-call pane.
- Produces: `whatsappItem(person, phone)` → "WhatsApp" on the main number (opens the person on the WhatsApp tab with the box focused; outside the window the template picker opens); on other numbers disabled with "WhatsApp uses the main number"; disabled with the reason when opted out. `WhatsAppTab { personId }`: thread newest at the bottom, the window line ("You can write freely for 3 h 12 min" / "Send a template to start"), composer, ticks for sent · delivered · read, failed with the reason and Retry. Inbox page: list on the left, pane on the right (WhatsApp thread, email thread, or missed call with "Call back"); on a phone the list **or** the pane with a back control. Navigation badge with the count; while a tab is focused: badge, title "Inbox (3)", toast; in a background tab: a browser notification "Inbox · New reply". `WhatsAppSettings`: templates, and the number's health line.
- [ ] **Step 1: Failing unit tests:** `menu.test.ts` (main number, other number, opted out); `notify.test.ts` (title text; no name ever appears in a notification); `Composer.test.ts` (text box hidden and template picker shown when `window` is `TemplateRequired`; Send disabled while sending; Enter sends, Shift+Enter makes a new line).
- [ ] **Step 2: Run** `npx vitest run src/lib/sales/whatsapp` — FAIL. **Step 3: Implement.** **Step 4: Run** vitest, `npm run check` — PASS.
- [ ] **Step 5: Write** `sales-inbox.spec.ts`: an incoming message (posted to the webhook with the test secret) appears in Inbox without a reload and the badge goes up; replying clears the row; Done then Undo; Claim on an unknown caller; phone width shows list then pane; axe clean. **Commit.**

### Done when

`cargo test -p domain sales::chat`, `cargo test -p providers whatsapp`, `cargo test -p notify`, `cargo test -p api --test it sales::whatsapp sales::inbox hooks`, `npx vitest run src/lib/sales/whatsapp`, `npm run check` pass; the spec is written; the report lists rulings and confirms the portal's own WhatsApp tests are unchanged.
