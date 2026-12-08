# Sales CRM — Lane C: calling Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** a rep calls a person from the browser through Exotel, the call is recorded and logged by itself, and incoming calls reach the right rep.

**Architecture:** one `CallProvider` adapter (Exotel behind it, a fake for tests). The server starts every call; the browser only registers a softphone, answers its own leg and hangs up. Call results come from the provider's own record, fetched by background jobs, never from the rep's tab. This is a port of the old CRM's working design.

**Tech Stack:** as the foundation; Exotel's browser SDK served as a static file and loaded on demand; Web Locks for "one tab is the phone".

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §8.1, §8.3, §8.7, §13.1.

**Read before starting (old CRM, proven behaviour — port the logic and its tests, do not reinvent):**
`E:\Xplorazzi\agency-twenty\agency-twenty\docs\features\browser-calling\{spec,decisions,findings,phase3-spike-steps}.md`, `docs\superpowers\specs\2026-11-30-calling-{ux,phase2-3}-design.md`, `agency-app\src\lib\voip\*.ts` (`icore.ts` start call, `voice-api.ts` call record, `call-status.ts`, `sip.ts` + `sip-secret.ts` softphone login, `recording-copy.ts`, `inbound.ts`, `caller-claim.ts`, `unknown-caller.ts`, `numbers.ts`), `twenty\packages\twenty-front\src\modules\voip\**` (dock, card, incoming card), `twenty\packages\twenty-front\public\xplorazzi\voip\` (the SDK and sounds). **Never open any `.env`; `.env.example` is allowed.**

## Global Constraints

- Overview rules 1–12. Own files only.
- An accidental click never rings a customer: a call starts only from the menu item (or Enter on it), never from a row click.
- Nothing polls while idle. The SDK and call code load only for a rep with calling switched on.
- Exotel callbacks are unsigned: compare the `key` query in constant time (`subtle`), then re-read the call from Exotel before trusting anything.
- The rep's softphone login is read from Exotel per request and never stored (old decision D-010).
- Browser calling is offered only for country codes in the setting `calling.countries` (default `["+91"]`).
- Environment variables (read in `sales_deps/calls.rs`, names as in the old CRM): `EXOTEL_VOIP_ACCOUNT_SID`, `_CUSTOMER_ID`, `_CUSTOMER_SECRET`, `_API_KEY`, `_API_TOKEN`, `_APP_ID`, `_APP_SECRET`, `_VIRTUAL_NUMBER`, `_WEBHOOK_KEY`, optional `_BASE_URL`, `_WSS_HOST`, `_VOICE_BASE_URL`. With none set, calling is off and the default "Call from my phone" stays.

## Owned files

`crates/db/migrations/0058_sales_calling.sql` · `crates/providers/src/calls.rs` · `crates/domain/src/sales/calling/**` · `crates/db/src/sales/calling/**` · `crates/api/src/routes/sales/calls.rs` · `crates/api/src/sales_jobs/calls.rs` · `crates/api/src/sales_deps/calls.rs` · `crates/api/tests/it/sales/{calls,recordings,incoming,routes_c}.rs` · `web/src/lib/sales/calls/**` · `web/static/vendor/exotel/**` · `web/tests/e2e/sales-calling.spec.ts`

## Review Focus

1. The rep closes the tab mid-call: the call still gets its result, duration and recording, and waits as "1 call to wrap up" at next sign-in.
2. Exotel answers the start request slowly or twice: one call row, one ring.
3. A callback arrives before the start response, after the call is final, or twice: the call never moves backwards and nothing is duplicated.
4. The recording is not ready for 15 minutes, or never: the call shows "Recording on its way", then "No recording", and the job stops retrying.
5. Two tabs, or a second device: exactly one is the phone; the other says so and can still start a call that rings the first.

---

### Task C1: Provider adapter and call rules

**Files:** `crates/providers/src/calls.rs`, `crates/domain/src/sales/calling/{mod,result,checks}.rs`, `crates/api/src/sales_deps/calls.rs`

**Interfaces:**
- Produces:
```rust
#[async_trait] pub trait CallProvider: Send + Sync {
    async fn start_call(&self, req: &StartCall) -> Result<Started, CallError>;            // { rep_user: String, to_e164: String, our_call_id: Uuid } -> { provider_call_id: Option<String>, raw: Value }
    async fn call_details(&self, provider_call_id: &str) -> Result<CallDetails, CallError>; // { status, duration_s, start, end, recording_url: Option<String>, from, to, direction }
    async fn fetch_recording(&self, url: &str) -> Result<RecordingBytes, CallError>;        // streamed, capped at 50 MB
    async fn softphone_login(&self, rep_user: &str) -> Result<SoftphoneLogin, CallError>;   // what the SDK needs; never logged
    async fn provision_user(&self, email: &str, name: &str) -> Result<ProvisionedUser, CallError>; // phone device off, browser on (D-013)
}
pub struct ExotelCalls { /* from env */ }   pub struct FakeCalls { /* scripted results, records every request */ }
pub enum CallError { NotConfigured, Refused(String) /* shown to the rep in plain words */, Transient(String) }
// domain::sales::calling
pub fn result_from(details: &CallDetails) -> Option<CallOutcome>;   // None while not final; maps provider statuses to answered|no_answer|busy|declined|failed
pub fn may_call(person: &PersonRow, phone: &PhoneRow, countries: &[String], rep: &RepCalling) -> Result<(), WhyNot>;
pub enum WhyNot { DoNotContact, InvalidNumber, CountryNotEnabled, CallingOff, CallInProgress, WrapUpPending }
```
- [ ] **Step 1: Failing unit tests:** port `call-result.test.ts` and `voip.test.ts` cases into `result.rs` (each provider status → outcome; talk time 0 with status completed → `no_answer`; times without a zone handled as the old code does); `checks.rs`: one test per `WhyNot`, and `+971…` refused with `CountryNotEnabled` under the default setting; adapter request-shape tests against a local mock server (`wiremock`, already a dev dependency if present, else hand-rolled Axum on a random port): start call posts the documented body; a 403 trial-account answer becomes `Refused("Exotel refused the call: the account is not fully activated.")`.
- [ ] **Step 2: Run** `cargo test -p domain sales::calling && cargo test -p providers calls` — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS. **Commit.**

### Task C2: Outgoing calls

**Files:** `0058_sales_calling.sql`, `crates/db/src/sales/calling/{mod,softphones}.rs`, `calls.rs` (routes), `sales_jobs/calls.rs`, test `calls.rs`, `routes_c.rs`

**Interfaces:**
- Consumes: C4 `calls::{start,finish}`, `person`, `jobs::enqueue`, `live::hint_user`, `settings`.
- Produces:
  - Tables: `sales_softphones (user_id primary key, studio_id, provider_user text, enabled bool, ready_until timestamptz null, updated_at)`; `sales_call_events (id, studio_id, provider_call_id, received_at, body jsonb)`.
  - `POST /api/sales/calls { person_id, phone_id }` → `201 { call_id }` | `409 { code: <WhyNot in snake case>, message }` | `502 { code: "provider_refused", message }`. Idempotent for 10 seconds on (rep, phone).
  - `GET /api/sales/calls/{id}` → `{ id, person_id, state: "starting"|"ringing"|"ended", result, duration_s, talk_s, wrapped_up }`.
  - `POST /api/sales/calls/{id}/ended` (the browser saw hang-up) → enqueues `calling.sync_result` now and again in 30 s.
  - `GET /api/sales/calls/pending-wrap-up` → the caller's calls with a result and no `wrapped_up_at`.
  - `GET /api/sales/calling/config` → `{ enabled, login }` for the signed-in rep only (`404` when calling is off for them).
  - Calling setup (`sales.calling_admin`): `GET /api/sales/calling/users` → every rep with `{ enabled, provisioned }`; `POST /api/sales/calling/users/{user_id}/provision`; `PUT /api/sales/calling/users/{user_id} { enabled }`; `GET|PUT /api/sales/settings/calling` → `{ countries, retention_months, ring }`. Each change writes an audit event.
  - `POST /api/sales/calling/ready { ready: bool }` — sent by the dock when the SDK registers or unregisters (sets `ready_until` = now + 10 min, or null).
  - `POST /api/hooks/calls/exotel?key=…` (open route; add to the lane's open-route list in `routes_c.rs`) → stores the body in `sales_call_events`, enqueues `calling.sync_result`.
  - Job `calling.sync_result { call_id }`: `call_details` → `result_from` → `calls::finish` → `hint_user(rep, sales_calls, call_id)`; not final → `Retry` (10 s, 30 s, 2 min, 10 min, then `failed` result); enqueues `calling.copy_recording` when a recording URL is present.
- [ ] **Step 1: Failing API tests** (`calls.rs`, with `FakeCalls`): `a_ready_rep_starts_a_call_and_a_row_exists`; `only_a_calling_admin_can_provision_or_switch_a_rep_on`; `every_why_not_answers_409_with_its_code`; `a_second_click_within_ten_seconds_is_the_same_call`; `the_result_arrives_without_the_browser` (no `/ended` call; the hook alone finishes it); `a_late_or_repeated_callback_changes_nothing`; `a_wrong_key_is_404_and_stores_nothing`; `config_returns_the_login_only_to_its_owner`; `another_reps_call_is_404`; `pending_wrap_up_lists_finished_unwrapped_calls`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::calls` — PASS. **Commit.**

### Task C3: Recordings

**Files:** `crates/db/src/sales/calling/recordings.rs`, `calls.rs`, `sales_jobs/calls.rs`, test `recordings.rs`

**Interfaces:**
- Consumes: C4 `attachments::create`, `state.storage`, the audit log (`db::audit`).
- Produces: job `calling.copy_recording { call_id, url }` (stream to storage under the attachment's key; `Retry` at 1, 5, 15, 60 min, then the call's `provider_raw.recording = "failed"`); `GET /api/sales/calls/{id}/recording` → `{ url }` (signed, 5 minutes) for the call's rep or a holder of `sales.recordings_all`, writing an audit event `sales.recording.played`; `GET /api/sales/people/{id}/calls?cursor` → rows with `recording: "ready"|"waiting"|"none"`; setting `calling.retention_months` (default 12) and daily job `calling.purge_recordings` (deletes the object and the attachment row, keeps the call).
- [ ] **Step 1: Failing API tests:** `a_recording_is_copied_and_playable_by_its_rep`; `another_rep_cannot_play_it_and_the_lead_can`; `playing_writes_an_audit_event`; `a_recording_that_never_arrives_ends_as_none`; `recordings_older_than_the_setting_are_deleted_and_the_call_stays` (clock moved 13 months).
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::recordings` — PASS. **Commit.**

### Task C4: Incoming calls

**Files:** `crates/domain/src/sales/calling/inbound.rs`, `crates/db/src/sales/calling/inbound.rs`, `calls.rs`, test `incoming.rs`; a written guide `docs/ops/exotel-incoming-flow.md`

**Interfaces:**
- Consumes: C4 `owner_of_phone`, `inbox::raise(.., Channel::Call, ..)`, `sales_reps`.
- Produces:
  - `pub fn ring_plan(owner: Option<RepCalling>, ready: &[RepCalling], settings: &RingSettings) -> Vec<RingStep>` — owner's browser (20 s) → up to 3 other ready reps one at a time (15 s each) → owner's mobile → end. Unknown or unassigned caller starts at the second step. Setting `calling.ring` holds the three numbers.
  - `GET /api/hooks/calls/exotel/route?key=…&from=…` → the plan in the shape Exotel's flow needs (see `inbound.ts` and `phase3-spike-steps.md`).
  - On a finished incoming call (hook → `calling.sync_result`): answered → a `sales_calls` row for the rep who took it, waiting for wrap-up; not answered and longer than 5 s → known person: `inbox::raise`; unknown number: create an unassigned person "Unknown caller +91…" with that phone and raise.
  - Live hint `sales_calls` to a rep whose browser is being rung, carrying the call id; `GET /api/sales/calls/{id}/caller` → `{ name, company_name, status, last_note }` for the card.
- [ ] **Step 0: Trial first (half a day, written up in the report).** With the fake only, build the route endpoint. Then, **only if the owner has put real Exotel details in place and says go**, follow `phase3-spike-steps.md` to see whether Exotel rings a browser for an incoming call. If it cannot: `ring_plan` drops the browser steps (owner's mobile first), calls are logged with `source = 'phone'`, and everything else in this task stands. Record which it is as a Ruling.
- [ ] **Step 1: Failing tests:** unit `ring_plan` (owner ready; owner not ready; no owner; nobody ready → mobile only); API `a_known_caller_rings_the_owner_first`; `a_missed_known_call_lands_in_that_reps_inbox`; `a_missed_unknown_call_creates_an_unassigned_lead_once` (a second miss from the same number raises again, no second person); `a_two_second_ring_is_ignored`; `an_answered_incoming_call_waits_for_wrap_up`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement** and write the Exotel dashboard steps. **Step 4: Run** `cargo test -p api --test it sales::incoming` — PASS. **Commit.**

### Task C5: Dock, call card, calls tab and calling settings (web)

**Files:** `web/src/lib/sales/calls/{PhoneDock,CallCard,IncomingCard,CallsTab,CallingSettings,menu.ts,phone.svelte.ts,leader.ts,sdk.ts}.svelte|ts`, `web/static/vendor/exotel/*` (copied from the old CRM's public folder)

**Interfaces:**
- Consumes: C6 `wrapUp`, `MenuItem`, `PersonRef`, `PhoneRef`; the endpoints above; live topic `sales_calls`.
- Produces: `callItem(person, phone)` (replaces the foundation default): "Call" when the rep is Ready and `may_call` passes; disabled with the reason otherwise; "Call from my phone" when calling is off for the rep, the country is not enabled, or the screen is a phone. `PhoneDock`: Offline · Ready · On call · "This tab is not your phone". `CallCard`: Connecting → Calling → On call mm:ss, Mute, Keypad, Hang up; on end it calls `/ended`, shows "Checking result…" up to 10 s, then `wrapUp.open({ personId, callId, connected, source: 'browser' })` with `connected: null` when still unknown. On load, `pending-wrap-up` reopens any waiting card. `CallsTab { personId }`: time, rep, direction, result, duration, player. `CallingSettings` (`sales.calling_admin`): reps with a switch, "Set up" (provision), enabled countries, retention months, ring order numbers.
- [ ] **Step 1: Failing unit tests:** `menu.test.ts` — the item for each state (Ready, offline, other tab, do-not-contact, `+971` number, phone-width screen); `leader.test.ts` — with a fake `navigator.locks`, exactly one of two tabs becomes the phone, and the second takes over when the first releases; `phone.test.ts` — state machine: idle → starting → ringing → on call → ended → wrap-up; an incoming ring within 45 s of pressing Call with a matching call id is answered by itself, any other rings with Answer and Decline.
- [ ] **Step 2: Run** `npx vitest run src/lib/sales/calls` — FAIL. **Step 3: Implement** (the SDK is imported with a dynamic `import()` only after `config.enabled`). **Step 4: Run** vitest, `npm run check` — PASS.
- [ ] **Step 5: Write** `sales-calling.spec.ts` (fake provider scripted through a dev endpoint in the lane's own routes): Call from the menu → card → hang up → wrap-up card opens with "No answer" `@integration`; a rep without calling sees "Call from my phone" and no dock; an incoming ring shows the caller's name; the Calls tab plays a recording; a second tab says it is not the phone. **Commit.**

### Done when

`cargo test -p domain sales::calling`, `cargo test -p providers calls`, `cargo test -p api --test it sales::calls sales::recordings sales::incoming`, `npx vitest run src/lib/sales/calls`, `npm run check` pass; the spec and `docs/ops/exotel-incoming-flow.md` are written; the report says whether the incoming trial ran and its result, and lists the environment variables.
