# Sales CRM — Wave 0: foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (one agent, in order; the tasks share files). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** lay down everything two or more lanes share, so eight lanes can then build at once without touching the same file.

**Architecture:** a `sales` module in each crate (`domain`, `db`, `api`) and a `sales` folder in the web app. Shared tables, shared functions and every cross-lane seam are created here, with working defaults or clearly marked stubs. Sales access is a second grant beside the studio role. Sales background work runs in the API process on its own small job table.

**Tech Stack:** Rust (Axum, sqlx, utoipa), Postgres 18 with forced row-level security, SvelteKit / Svelte 5, the portal's UI kit, vitest, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md`. Map of the whole build: `2026-12-08-sales-crm-00-overview.md`.

## Global Constraints

- No new container; no change to the media job queue (`app.jobs`, `JobKind`), the media workers or the notifier's database role.
- The studio side's behaviour must not change: every existing test passes untouched, except the three listed in Task 1 that learn about the new field or role keys.
- Every sales table has `studio_id`, forced row-level security, a permissive policy for `xp_migrator` (ruling R3 in `0002_rls.sql`) and explicit grants to `xp_app`.
- Anything a caller may not see answers `404`.
- Capability keys are permanent once written: `sales.use`, `sales.see_all`, `sales.assign`, `sales.import`, `sales.settings`, `sales.numbers`, `sales.recordings_all`, `sales.calling_admin`.
- Phone numbers are stored as E.164 text (`+919876501234`).
- Times are `timestamptz`; a calendar day with no time is `date`.
- Migration numbers used here: `0051`–`0055`. Lanes own `0056`–`0062`.

## Rulings (where this plan settles something the design left open)

- **Sales jobs get their own table, `app.sales_jobs`, not new kinds in `app.jobs`.** The design says "its own small pool on the existing Postgres job queue". The existing queue's kinds are a closed list in SQL and in `JobKind`, claimed by a database role with media-only rights and shown on the media jobs admin page. A separate table with the same lease rules means no media code changes and no sales lane can break rendering. Cost if wrong: two tables to watch instead of one; merging them later is a migration.
- **Cover for leave is per person, not per rep.** A covering rep sees only the covered rep's people who fall due in the cover dates, through `app.sales_extra_person_ids()`. Showing the whole book would break "reps cannot see each other's contacts".
- **Audit events** (`db::audit`, as the portal does today) are written for: owner changes and settings changes (inside the shared functions here), cover and hand-over (lane B), recording plays and calling-user changes (lane C), import start and undo (lane F), exports and onboarding (lane H).

## Review Focus

1. A person who holds **both** a studio role and a sales role: studio checks use the studio role only, sales checks use either grant; a preview session stays read-only for sales too.
2. A **sales-only** user (no studio membership): signs in, lands on `/sales/today`, and every studio route still answers `404`.
3. A rep calling `GET` on another rep's person or company by id gets `404`, including through the generic helpers (`owner_of_phone`, `set_status`).
4. The job runner: a job that panics or times out is retried with back-off and does not stop the loop; two API instances never run the same job (rolling update).
5. An unassigned company (`owner_id` null) is visible to the sales lead and Admin and to nobody else.

---

## Contracts (frozen after this wave; lanes read this section)

### C1. Sales access

- `app.roles` gains `area text not null default 'studio' check (area in ('studio','sales'))`. Built-in keys gain `sales_rep`, `sales_lead` (both `side = 'studio'`, `project_scope = 'all'`, `area = 'sales'`).
- `app.sales_grants (user_id uuid primary key, studio_id, role_id, created_at)`; the role must have `area = 'sales'`. `app.studio_memberships.role_id` must point at a role with `area = 'studio'` (trigger).
- Built-in bundles: **Sales rep** = `sales.use`. **Sales lead** = all eight. **Admin** (studio built-in) also receives all eight.
- `domain::Principal` gains `pub sales_role: Option<RoleGrant>`. `Cap::is_sales()` is true for keys starting `sales.`.
- `domain::can(p, cap, None)` for a sales cap: false for `Side::Client`; false when previewing and the cap is mutating; otherwise true when the studio role **or** the sales role holds it. For a non-sales cap nothing changes.
- A studio-side user with a sales grant and **no** studio membership loads as `Principal { studio_role: None, sales_role: Some(..), .. }`.
- `GET /api/me` gains `sales_caps: string[]` (empty when none).
- API extractor `crate::routes::sales::SalesUser(pub Principal)`: rejects with `404` unless `can(p, Cap::SalesUse, None)`.
- SQL helpers (security definer, same style as `app.visible_project_ids()`):
  - `app.sales_sees_all() returns boolean` — the context user holds `sales.see_all` through either grant.
  - `app.sales_visible_owner_ids() returns setof uuid` — the context user's own id when they hold `sales.use`.
  - `app.sales_extra_person_ids() returns setof uuid` — empty here. Lane B replaces its body (people a rep is covering for a colleague who is away). No other lane touches it.
- Row policy on `sales_people`: `studio_id = (select app.current_studio_id()) and ((select app.sales_sees_all()) or owner_id in (select app.sales_visible_owner_ids()) or id in (select app.sales_extra_person_ids()))`.
- Row policy on `sales_companies`: the same owner test, or `exists (select 1 from app.sales_people p where p.company_id = sales_companies.id)` (a company is visible when one of its people is).
- Child tables (phones, timeline, calls, lane tables keyed by person) use `exists (select 1 from app.sales_people p where p.id = person_id)`.

### C2. Shared tables (migration `0052`–`0054`)

All ids `uuid default uuidv7()`. `twenty_id text null`, unique per studio, on every table lane G fills.

- **`sales_lists`** (id, studio_id, name, priority int default 100, source `'apollo'|'sheet'|'twenty'|'manual'`, created_at; unique (studio_id, name)).
- **`sales_companies`** (id, studio_id, name, website, location, country char(2) null, segment, sub_segment, owner_id uuid null → users, client_company_id uuid null → `app.client_companies`, notes text, twenty_id, created_at, updated_at). Index (studio_id, owner_id); trigram index on `lower(name)`.
- **`sales_people`** (id, studio_id, company_id null, owner_id null, name, job_title, email citext null, linkedin_url, location, country char(2) null, time_zone text null, status text not null default `'UNKNOWN'`, lane text not null default `'working'`, follow_up_on date null, follow_up_time time null, meeting_at timestamptz null, meeting_remarks text, lost_reason text null, lead_date date, data_source, lead_category, list_id null → sales_lists, apollo_id text null, do_not_contact bool default false, whatsapp_opt_out bool default false, email_opt_out bool default false, email_bounced bool default false, **retry:** tries int default 0, last_try_at timestamptz null, next_try_at timestamptz null, parked_at timestamptz null, **inbox:** needs_whatsapp_at, needs_email_at, needs_call_at timestamptz null, needs_preview text null, **activity:** last_call_at timestamptz null, last_activity_at timestamptz null, twenty_id, created_at, updated_at).
  - `owner_id` always equals the company's owner when `company_id` is set (kept by `assign_company`, C4).
  - Indexes: (studio_id, owner_id, lane, follow_up_on); (studio_id, owner_id, next_try_at) where `parked_at is null`; (studio_id, owner_id) where any `needs_*` is set; (studio_id, status); (studio_id, list_id); trigram on `lower(name)`; unique (studio_id, lower(email)) is **not** enforced (imports decide).
- **`sales_phones`** (id, studio_id, person_id, e164 text, is_main bool, raw text null, valid bool default true, created_at). One main per person (partial unique index). Index (studio_id, e164).
- **`sales_statuses`** (studio_id, code text, label, lane `'working'|'meeting'|'closed'`, colour, needs_follow_up bool, position int, quick_button bool, hidden bool; primary key (studio_id, code)). Seeded per studio with the 21 codes of design §6.2; `needs_follow_up` true for CB, MB, FP, FU; `quick_button` true for CB, MS, DC, NI, FOK, FP.
- **`sales_timeline`** (id, studio_id, person_id, at timestamptz, actor_id uuid null, kind text check in (`'note','status','owner','import','meeting','whatsapp','email','call','onboarded'`), summary text, data jsonb default '{}', ref_id uuid null, twenty_id). Index (person_id, at desc).
- **`sales_calls`** (id, studio_id, person_id null, rep_id, direction `'out'|'in'`, source `'browser'|'phone'`, number_e164, result text null check in (`'answered','no_answer','busy','declined','failed','missed'`), started_at, answered_at null, ended_at null, duration_s int null, talk_s int null, provider text null, provider_call_id text null, provider_raw jsonb null, wrapped_up_at timestamptz null, timeline_id uuid null, transcript text null, ai_suggestion jsonb null, twenty_id). Unique (studio_id, provider, provider_call_id). Index (studio_id, rep_id, started_at); (person_id, started_at desc).
- **`sales_attachments`** (id, studio_id, kind `'recording'|'brochure'|'whatsapp_media'|'email_attachment'`, object_key text, file_name, content_type, bytes bigint, person_id null, ref_id null, created_by null, created_at, twenty_id). Object keys: `sales/{studio_id}/{kind}/{id}`.
- **`sales_settings`** (studio_id, key text, value jsonb, updated_by, updated_at; primary key (studio_id, key)). Each lane owns its keys and their defaults in code.
- **`sales_rep_settings`** (studio_id, user_id, key text, value jsonb, updated_at; primary key (user_id, key)).
- **`sales_jobs`** (id, studio_id, kind text check (kind ~ '^[a-z_]+\.[a-z_]+$'), payload jsonb, idempotency_key text, status `'queued'|'running'|'succeeded'|'failed'|'dead'`, run_after timestamptz, attempts int, max_attempts int, lease_token uuid null, lease_expires_at timestamptz null, last_error text null, created_at, updated_at, finished_at; unique (studio_id, idempotency_key)). Same lease rules as `app.jobs` (`0016_jobs.sql`).
- **Live:** `app.live_events` accepts topics `sales_today`, `sales_inbox`, `sales_person`, `sales_calls`, `sales_board` and audience `sales_all` (migration `0055`).

### C3. Domain types (`crates/domain/src/sales/`)

```rust
// ids.rs
pub struct SalesPersonId(pub Uuid); pub struct SalesCompanyId(pub Uuid);
pub struct SalesCallId(pub Uuid);   pub struct SalesListId(pub Uuid);

// status.rs
pub enum Lane { Working, Meeting, Closed }
pub struct StatusDef { pub code: String, pub label: String, pub lane: Lane, pub needs_follow_up: bool, pub quick_button: bool, pub hidden: bool, pub position: i32 }
pub struct SetStatus { pub code: String, pub follow_up_on: Option<NaiveDate>, pub follow_up_time: Option<NaiveTime>, pub meeting_at: Option<DateTime<Utc>>, pub meeting_remarks: Option<String>, pub lost_reason: Option<String> }
pub enum StatusError { UnknownStatus, FollowUpDateRequired, MeetingTimeRequired }
/// Rules of design §6.2: a follow-up date is kept only when `needs_follow_up`; MS needs `meeting_at`;
/// a closed lane clears follow-up and retry. Returns the fields to write.
pub fn apply_status(def: &StatusDef, req: &SetStatus) -> Result<StatusWrite, StatusError>;
/// May the tool set NR after an unanswered call? Only when the person is at UNKNOWN, NR, NC or FU.
pub fn may_auto_no_response(current: &str) -> bool;

// phone.rs
pub struct Phone { pub e164: String, pub country: Option<[u8; 2]> }
pub fn parse_phone(raw: &str, default_country: Option<&str>) -> Result<Phone, PhoneError>;
/// IANA zone for a country code (most populous zone when several), e.g. "IN" -> "Asia/Kolkata".
pub fn zone_for_country(country: &str) -> Option<&'static str>;

// timeline.rs
pub enum EntryKind { Note, Status, Owner, Import, Meeting, WhatsApp, Email, Call, Onboarded }
pub struct NewEntry { pub person: SalesPersonId, pub at: DateTime<Utc>, pub actor: Option<UserId>, pub kind: EntryKind, pub summary: String, pub data: serde_json::Value, pub ref_id: Option<Uuid> }

// inbox.rs
pub enum Channel { WhatsApp, Email, Call }

// live.rs
pub enum SalesTopic { Today, Inbox, Person, Calls, Board }   // stored as sales_today, sales_inbox, sales_person, sales_calls, sales_board

// wrapup.rs  (request body of C5.1; validation lives with lane A)
pub struct WrapUp { pub call_id: Option<SalesCallId>, pub source: CallSource /* Browser | Phone */, pub connected: bool, pub number_e164: Option<String>, pub status: Option<SetStatus>, pub remark: Option<String> }

// settings.rs
pub trait SettingKey { const KEY: &'static str; type Value: Serialize + DeserializeOwned + Default; }
// Two keys are read by more than one lane, so they are defined here:
/// Rep setting "day.rep". Written by lane B's screens; read by lanes B and H.
pub struct RepDay { pub target: u32 /* 50 */, pub working_days: Vec<u8> /* 1=Mon..7; default 1..=5 */, pub time_zone: String /* "Asia/Kolkata" */ }
/// Studio setting "lead.lost_reasons". Edited in lane H's settings; read by lane A's status picker.
/// Default: Budget, Timing, Went elsewhere, No need, No reply, Other.
pub struct LostReasons(pub Vec<String>);
/// Studio setting "chat.number_health". Written by lane D's daily check; read by lane H's board.
pub struct NumberHealth { pub rating: Option<String> /* "GREEN" | "YELLOW" | "RED" */, pub checked_at: Option<DateTime<Utc>> }
```

### C4. Shared database functions (`crates/db/src/sales/`)

Every function takes `&mut PgConnection` inside a `with_user` transaction, so row-level security applies.

Row structs mirror their table's columns one to one: `PersonRow`, `CompanyRow`, `PhoneRow`, `CallRow`, `EntryRow`, `AttachmentRow`, `ListRow`. Inputs: `NewCall { studio, person: Option<SalesPersonId>, rep, direction, source, number_e164, provider: Option<String>, provider_call_id: Option<String>, started_at }`; `CallResult { result, answered_at, ended_at, duration_s, talk_s, provider_raw }`; `NewAttachment { studio, kind, file_name, content_type, bytes, person, ref_id, created_by }`; `JobCtx { studio: StudioId, payload: serde_json::Value, attempt: i32, now: DateTime<Utc> }`.

```rust
// access.rs
pub async fn sales_reps(conn, studio: StudioId) -> Result<Vec<RepRef>>;          // users holding sales.use, with name, time zone
// people.rs
pub async fn person(conn, id: SalesPersonId) -> Result<Option<PersonRow>>;       // None when not visible
pub async fn owner_of_phone(conn_as_system, studio: StudioId, e164: &str) -> Result<Option<PhoneOwner>>; // { person, company, owner: Option<UserId>, name, company_name }
pub async fn set_status(conn, actor: UserId, person: SalesPersonId, req: &SetStatus, now) -> Result<StatusChange, SetStatusError>; // writes person fields + a Status timeline entry + live hint
pub async fn assign_company(conn, actor: Option<UserId>, company: SalesCompanyId, to: Option<UserId>, now) -> Result<()>;        // company + all its people; Owner timeline entries; live hints
pub async fn assign_person(conn, actor: Option<UserId>, person: SalesPersonId, to: Option<UserId>, now) -> Result<()>;           // for a person with no company; with a company it assigns the company
// timeline.rs
pub async fn add(conn, studio: StudioId, e: &NewEntry) -> Result<Uuid>;          // also bumps people.last_activity_at
pub async fn page(conn, person: SalesPersonId, before: Option<DateTime<Utc>>, limit: i64) -> Result<Vec<EntryRow>>;
// calls.rs
pub async fn start(conn, new: &NewCall) -> Result<SalesCallId>;
pub async fn finish(conn, id: SalesCallId, result: &CallResult) -> Result<()>;   // idempotent; never moves a finished call backwards
pub async fn mark_wrapped_up(conn, id: SalesCallId, timeline_id: Uuid, now) -> Result<()>;
// inbox.rs
pub async fn raise(conn, person: SalesPersonId, ch: Channel, at, preview: &str) -> Result<()>;        // sets needs_*_at if null or older; live hint sales_inbox
pub async fn clear(conn, person: SalesPersonId, ch: Channel, seen_at: DateTime<Utc>) -> Result<bool>; // compare-and-swap: clears only if needs_*_at <= seen_at
// settings.rs
pub async fn get<K: SettingKey>(conn, studio: StudioId) -> Result<K::Value>;     // Default when absent
pub async fn put<K: SettingKey>(conn, studio: StudioId, actor: UserId, v: &K::Value) -> Result<()>;
pub async fn rep_get<K: SettingKey>(conn, user: UserId) -> Result<K::Value>;
pub async fn rep_put<K: SettingKey>(conn, studio: StudioId, user: UserId, v: &K::Value) -> Result<()>;
// jobs.rs
pub async fn enqueue(conn, studio: StudioId, kind: &str, payload: &serde_json::Value, idempotency_key: &str, run_after: DateTime<Utc>) -> Result<()>;
// attachments.rs
pub async fn create(conn, new: &NewAttachment) -> Result<AttachmentRow>;          // returns the object key to write to
// live.rs
pub async fn hint_user(conn, studio: StudioId, user: UserId, topic: SalesTopic, subject: Option<Uuid>) -> Result<()>;
pub async fn hint_all(conn, studio: StudioId, topic: SalesTopic, subject: Option<Uuid>) -> Result<()>;   // audience sales_all: holders of sales.see_all
```

**Seams owned by a lane, laid here as stubs with a working default** (the lane replaces the body, never the signature):

```rust
// crates/db/src/sales/day/mod.rs  — owner: lane B
pub struct AttemptOutcome { pub tries: i32, pub next_try_at: Option<DateTime<Utc>>, pub parked: bool }
/// Called by the wrap-up after every call. Default here: connected resets tries to 0; not connected adds 1, no retry date.
pub async fn record_attempt(conn, studio: StudioId, person: SalesPersonId, connected: bool, now) -> Result<AttemptOutcome>;
/// The person after `after` in the rep's Today order. Default here: None.
pub async fn next_in_today(conn, studio: StudioId, rep: UserId, after: SalesPersonId, now) -> Result<Option<SalesPersonId>>;
```

### C5. API seams (`crates/api/src/routes/sales/`)

1. `POST /api/sales/people/{id}/wrap-up` — body `WrapUp` (C3) — `200 { next_person_id: uuid | null, tries: int, next_try_at: string | null, parked: bool }`. Owner: lane A. Stub here answers `501`.
2. Router and docs per lane, laid here empty: `people.rs` (A), `settings.rs` (A), `day.rs` (B), `calls.rs` (C), `whatsapp.rs` (D), `inbox.rs` (D), `google.rs` (E), `imports.rs` (F), `lead.rs` (H). Each exports `pub fn router() -> Router<AppState>` and `pub struct Doc` (utoipa). `routes/sales/mod.rs` merges them; `lib.rs` and `openapi.rs` each gain one line here and are then frozen.
3. Path prefixes (settings live under `/api/sales/settings/<name>`, each name owned by one lane: `statuses` A, `day` B, `calling` C, `lead` H): A `/api/sales/people`, `/api/sales/companies`, `/api/sales/statuses`, `/api/sales/assign`; B `/api/sales/today`, `/api/sales/parked`, `/api/sales/reps`, `/api/sales/cover`; C `/api/sales/calls`, `/api/sales/calling`, `/api/hooks/calls`; D `/api/sales/whatsapp`, `/api/sales/inbox`; E `/api/sales/google`, `/api/sales/email`, `/api/sales/meetings`; F `/api/sales/imports`, `/api/sales/lists`; H `/api/sales/board`, `/api/sales/numbers`, `/api/sales/onboard`.
4. Job handlers: `crates/api/src/sales_jobs/{day,calls,whatsapp,google,imports,lead}.rs`, each `pub fn handlers() -> Vec<(&'static str, Handler)>`, laid here returning an empty list. `type Handler = fn(AppState, JobCtx) -> BoxFuture<'static, Result<(), JobError>>`; `JobError::{Retry(String), Dead(String)}`. Job kinds are `<lane>.<name>`.
5. Provider settings: `AppState.sales: Arc<SalesDeps>` with one field per lane (`calls`, `whatsapp`, `google`, `apollo`), each a struct defined in the lane's own file under `crates/api/src/sales_deps/` with `from_env() -> Self` (the lane reads its own environment variables there, so `config.rs` is never edited) and `fake() -> Self`. Laid here as empty structs. A lane lists its variables in its report; the coordinator adds them to `deploy/.env.example` and the compose file in Wave 2.
6. Test fixture endpoint (dev builds only, like `test_support.rs`): `POST /api/dev/sales/fixture` → creates a studio world with a lead, two reps, two lists, companies and people; returns their ids and emails.

### C6. Web seams (`web/src/`)

- Routes, laid here as a page saying "Coming soon" with the page's title: `(app)/sales/+layout.svelte`, `today/` (B), `parked/` (B), `people/`, `people/[id]/`, `companies/`, `companies/[id]/`, `settings/` (A), `inbox/` (D), `imports/` (F), `team/`, `numbers/` (H).
- `lib/sales/nav.ts` — `salesLinks(me, path)`: Today, Inbox, People, Companies for `sales.use`; plus Team, Numbers (`sales.numbers`), Imports (`sales.import`), Parked (`sales.assign`), Settings (`sales.settings`). `lib/nav.ts`: `landing()` returns `'sales'` for a user with sales caps and no studio caps; `mainLinks` adds "Sales" for anyone with sales caps. The `(app)/+page.server.ts` redirect sends `'sales'` to `/sales/today`.
- `lib/sales/wrapup.svelte.ts` — `wrapUp.open({ personId, callId?, connected?, source })`, `wrapUp.pending`, `wrapUp.close()`. State only.
- Component stubs with fixed props (owner lane in brackets); each renders nothing, or the default named:
  - `lib/sales/people/WrapUpHost.svelte` [A] — mounted in the sales layout.
  - `lib/sales/people/PhoneMenu.svelte` [A] `{ person: PersonRef, phone: PhoneRef }`.
  - `lib/sales/calls/menu.ts` [C] `callItem(person, phone): MenuItem` — default: "Call from my phone", which opens `tel:` and then `wrapUp.open({ source: 'phone' })`.
  - `lib/sales/whatsapp/menu.ts` [D] `whatsappItem(person, phone): MenuItem | null` — default null.
  - `lib/sales/calls/PhoneDock.svelte` [C], `lib/sales/day/Reminders.svelte` [B] — mounted in the layout.
  - Person tabs: `lib/sales/calls/CallsTab.svelte` [C], `lib/sales/whatsapp/WhatsAppTab.svelte` [D], `lib/sales/google/EmailTab.svelte` [E], each `{ personId: string }`.
  - `lib/sales/google/BookMeeting.svelte` [E] `{ personId, onbooked?: (m: { at: string }) => void }`; `lib/sales/google/SendBrochure.svelte` [E] `{ personId }`; `lib/sales/lead/OnboardButton.svelte` [H] `{ companyId }`.
  - Settings sections, each `{}`: `lib/sales/people/StatusSettings.svelte` [A], `day/DaySettings.svelte` [B], `calls/CallingSettings.svelte` [C], `whatsapp/WhatsAppSettings.svelte` [D], `google/EmailSettings.svelte` [E], `lead/LeadSettings.svelte` [H].
  - `type MenuItem = { label: string; hint?: string; disabled?: boolean; reason?: string; run: () => void }`; `PersonRef = { id, name, company_name, do_not_contact, whatsapp_opt_out }`; `PhoneRef = { id, e164, is_main, valid }` in `lib/sales/types.ts`.
- `web/tests/e2e/sales-helpers.ts`: `salesFixture(request, body?)`, `signInAs` re-export.

### C7. Frozen shared files after this wave

`crates/domain/src/{capability.rs,can.rs,principal.rs}`, `crates/domain/src/sales/{mod,ids,status,phone,timeline,inbox,wrapup,settings}.rs`, `crates/db/src/principal_loader.rs`, `crates/db/src/sales/{mod,access,people,timeline,calls,inbox,settings,jobs,attachments,live,testing}.rs`, migrations `0051`–`0055`, `crates/api/src/{lib.rs,state.rs,openapi.rs,main.rs}`, `crates/api/src/routes/{mod.rs,me.rs}`, `crates/api/src/routes/sales/mod.rs`, `crates/api/src/sales_jobs/mod.rs`, `crates/api/src/test_support_sales.rs`, `web/src/lib/nav.ts`, `web/src/lib/sales/{nav.ts,types.ts,wrapup.svelte.ts}`, `web/src/routes/(app)/sales/+layout.svelte`, `web/tests/e2e/sales-helpers.ts`.

---

## Tasks

### Task 1: Sales access (roles, grant, principal, `can`)

**Files:**
- Create: `crates/db/migrations/0051_sales_access.sql`
- Modify: `crates/domain/src/capability.rs`, `crates/domain/src/can.rs`, `crates/domain/src/principal.rs`, `crates/db/src/principal_loader.rs`, `crates/api/src/routes/me.rs`, `crates/api/src/routes/admin_roles.rs` (list and edit studio-area roles only), every place that builds a `Principal` literal (`crates/api/src/live/filter.rs`, `crates/api/src/routes/invitations.rs`, `crates/db/src/notify_side.rs`, tests)
- Test: `crates/domain/src/can.rs` (unit), `crates/api/tests/it/sales/access.rs`, and register `mod sales;` in `crates/api/tests/it/main.rs`

**Interfaces:** Produces C1.

- [ ] **Step 1: Write the failing unit tests** in `can.rs`:
  - `sales_cap_passes_through_either_grant`: studio role without it + sales role with `SalesUse` → `can(.., SalesUse, None)` is true; neither → false.
  - `sales_cap_never_for_a_client`: `Side::Client` → false.
  - `preview_cannot_use_a_mutating_sales_cap`: `preview_of: Some(_)` + `SalesAssign` → false; `SalesNumbers` (read) → true.
  - `a_sales_role_grants_no_studio_cap`: sales role holding nothing studio → `can(.., ProjectCreate, None)` false and `can(.., ProjectView, Some(id))` false.
- [ ] **Step 2: Run** `cargo test -p domain can::` — expected: FAIL to compile (`sales_role`, `SalesUse` unknown).
- [ ] **Step 3: Implement** the eight catalogue rows (group `"Sales"`, `StudioOnly`, mutating true except `sales.use`, `sales.see_all`, `sales.numbers`, `sales.recordings_all`; `studio_global` true), `Cap::is_sales`, `Principal.sales_role`, and the `can` branch of C1.
- [ ] **Step 4: Run** `cargo test -p domain` — expected: PASS.
- [ ] **Step 5: Write the migration** `0051`: `roles.area`; the two built-in keys and their seed for every studio (and in the studio-creation function); `sales_grants` with RLS (visible within the studio), the migrator policy and grants; the area triggers; all eight keys added to every Admin built-in role; `app.sales_sees_all()` and `app.sales_visible_owner_ids()`.
- [ ] **Step 6: Write the failing API tests** `sales/access.rs`:
  - `me_lists_sales_caps`: a rep → `sales_caps == ["sales.use"]`, `studio_caps == []`; a studio Lead with no grant → `sales_caps == []`; Admin → all eight.
  - `a_sales_only_user_signs_in_and_sees_no_studio`: Google sign-in for a user with only a sales grant succeeds; `GET /api/projects` → `404` or an empty list exactly as an unassigned artist gets today; `GET /api/schedule` → `404`.
  - `both_roles_work_side_by_side`: a studio Lead given the Sales lead grant keeps every studio answer and gains the sales caps.
  - `a_sales_role_cannot_be_a_studio_membership`: inserting a membership with a sales-area role fails.
- [ ] **Step 7: Run** `cargo test -p api --test it sales::access` — expected: FAIL.
- [ ] **Step 8: Implement** the loader (`sales_role` for studio-side users; a sales-only user loads), `MeResponse.sales_caps`, and keep `admin_roles` to `area = 'studio'`.
- [ ] **Step 9: Run** the full `cargo test -p api --test it` and `cargo test -p db -p notify`. Expected: PASS. Only these existing tests may need a mechanical update: the built-in role key list, the capability catalogue count, `MeResponse` snapshot.
- [ ] **Step 10: Commit** `feat(sales): sales grant, roles and capabilities`.

### Task 2: Shared tables and their functions

**Files:**
- Create: `crates/db/migrations/0052_sales_core.sql`, `0053_sales_activity.sql`, `0054_sales_support.sql`, `crates/domain/src/sales/{mod,ids,status,phone,timeline,inbox,wrapup,settings}.rs`, `crates/db/src/sales/{mod,access,people,timeline,calls,inbox,settings,attachments,testing}.rs`, `crates/db/src/sales/day/mod.rs` (stub of C4), an empty `mod.rs` for each lane in `crates/domain/src/sales/{crm,day,calling,chat,google,imports,lead}/` and `crates/db/src/sales/{crm,calling,chat,google,imports,lead}/` (lane A = `crm`, B = `day`, C = `calling`, D = `chat`, E = `google`, F = `imports`, H = `lead`), all declared in the two `mod.rs` files here so no lane edits them
- Modify: `crates/domain/src/lib.rs`, `crates/db/src/lib.rs` (one `pub mod sales;` each); **all dependencies the lanes will need are added here, so no lane edits a `Cargo.toml` or causes a `Cargo.lock` conflict:** `phonenumber`, `chrono-tz` (domain); `aes-gcm`, `calamine`, `csv`, `hmac`, `sha2`, `subtle`, `base64`, `reqwest` with `json` and `multipart` (api and providers, where not already present). Also the workspace member `crates/twenty-copy` as an empty binary crate for lane G
- Test: unit tests in `status.rs`, `phone.rs`; `crates/db/tests/it/sales_core.rs`

**Interfaces:** Consumes C1. Produces C2, C3, C4.

- [ ] **Step 1: Write the failing unit tests:**
  - `status.rs`: `follow_up_kept_only_for_follow_up_statuses` (CB with a date keeps it; NI with a date drops it); `cb_without_a_date_is_refused` (`FollowUpDateRequired`); `ms_needs_a_meeting_time`; `closed_lane_clears_follow_up_and_retry`; `auto_no_response_only_from_early_statuses` (true for UNKNOWN, NR, NC, FU; false for CB, MS, DC, CO, NI).
  - `phone.rs`: `"98765 01234"` with default `IN` → `+919876501234`, country `IN`; `"+44 7911 123456"` → `+447911123456`, `GB`; `"+4407911123456"` → same; `"12345"` → `Err(Invalid)`; `zone_for_country("IN") == Some("Asia/Kolkata")`, `("US") == Some("America/New_York")`, `("AE") == Some("Asia/Dubai")`.
- [ ] **Step 2: Run** `cargo test -p domain sales::` — expected: FAIL.
- [ ] **Step 3: Implement** the domain types and rules of C3.
- [ ] **Step 4: Write the migrations** exactly as C2, with RLS, migrator policy, grants and indexes; seed `sales_statuses` for every studio and in the studio-creation function.
- [ ] **Step 5: Write the failing database tests** `sales_core.rs` (as `xp_app` inside `with_user`):
  - `a_rep_sees_only_their_own`: rep A reads 0 of rep B's companies, people, phones, timeline rows and calls; the lead reads all; an artist reads none.
  - `unassigned_is_for_the_lead_only`.
  - `assign_company_moves_everyone`: company + 3 people change owner, 3 Owner timeline entries, rep A now reads 0, rep B reads 3.
  - `set_status_writes_fields_timeline_and_refuses_bad_input`.
  - `owner_of_phone_finds_the_main_and_extra_numbers`.
  - `inbox_raise_keeps_the_oldest_and_clear_is_compare_and_swap`: raise at t1, raise at t2 → still t1; clear with seen_at t0 → false; with t2 → true.
  - `call_finish_is_idempotent_and_never_goes_backwards`.
  - `settings_default_then_round_trip`.
- [ ] **Step 6: Run** `cargo test -p db --test it sales_core` — expected: FAIL. **Implement** C4. **Run** — expected: PASS.
- [ ] **Step 7: Add** `db::sales::testing`: `world(pool) -> SalesWorld { studio, admin, lead, rep_a, rep_b, list_hot, list_cold }`, `company(conn, owner, name)`, `person(conn, company, name, status, phone)`, `call(conn, person, rep, result, at)`.
- [ ] **Step 8: Commit** `feat(sales): shared tables and functions`.

### Task 3: Sales job runner and live topics

**Files:**
- Create: `crates/db/migrations/0055_sales_jobs_live.sql`, `crates/db/src/sales/{jobs,live}.rs`, `crates/api/src/sales_jobs/mod.rs` plus the six empty handler files of C5.4
- Modify: `crates/api/src/main.rs` (spawn `sales_jobs::run(state.clone())` beside `share_runner::run`; stop on shutdown), `crates/api/src/live/{mod.rs,filter.rs}` (new topics; `sales_all` audience visible to a subscription whose principal holds `sales.see_all`; `Audience::User` unchanged)
- Test: `crates/api/tests/it/sales/jobs.rs`, unit tests in `live/filter.rs`

**Interfaces:** Produces C4 `jobs`, `live`; C5.4.

- [ ] **Step 1: Failing tests:**
  - `jobs.rs`: `a_job_runs_once_and_succeeds`; `the_same_idempotency_key_enqueues_once`; `retry_backs_off_then_goes_dead` (a test handler returning `Retry` → attempts grow, `run_after` moves by 30 s, 2 min, 8 min, then `dead` at `max_attempts` 4); `a_lost_lease_is_claimed_again`; `two_runners_never_run_the_same_job` (two `run_once` calls racing on one job → handler ran once); `an_unknown_kind_goes_dead_with_a_reason`.
  - `filter.rs`: `sales_all_reaches_the_lead_and_not_a_rep`; `a_sales_user_hint_reaches_only_that_user`; `studio_hints_do_not_reach_a_sales_only_user`.
- [ ] **Step 2: Run** — expected: FAIL. **Step 3: Implement.** The runner: `pub async fn run(state)` loops `run_once(&state, &handlers, 2 /*concurrency*/)`, sleeping 2 s when idle, woken early by `pg_notify('sales_jobs')` sent from `enqueue`; a per-job timeout of 5 minutes; a panic in a handler is caught and counted as `Retry`. `pub async fn run_once(..) -> usize` is what tests call.
- [ ] **Step 4: Run** `cargo test -p api --test it sales::jobs live` — expected: PASS. **Commit** `feat(sales): job runner and live topics`.

### Task 4: API shell, fixture endpoint and test lists

**Files:**
- Create: `crates/api/src/routes/sales/{mod,people,settings,day,calls,whatsapp,inbox,google,imports,lead}.rs`, `crates/api/src/sales_deps/{mod,calls,whatsapp,google,apollo}.rs`, `crates/api/src/test_support_sales.rs`, `crates/api/tests/it/sales/{mod,routes_a,routes_b,routes_c,routes_d,routes_e,routes_f,routes_h}.rs` (each `pub const ROUTES: &[(&str, &[&str])] = &[];` and `pub const OPEN: &[(&str, &str)] = &[];` for provider callbacks that answer without a session; `perm_matrix.rs` reads the `OPEN` lists too)
- Modify: `crates/api/src/lib.rs`, `state.rs`, `openapi.rs`, `routes/mod.rs` (one line each), `crates/api/tests/it/openapi.rs` (`openapi_lists_all_routes` also expects every entry of the eight `ROUTES` lists), `crates/api/tests/it/perm_matrix.rs` (sales routes: anonymous `401`; an artist and a client `404` on every `/api/sales/*` operation; a rep `404` on a person owned by another rep for every `/api/sales/people/{id}*` operation)
- Test: `crates/api/tests/it/sales/shell.rs`

**Interfaces:** Produces C5.

- [ ] **Step 1: Failing tests** `shell.rs`: `wrap_up_stub_answers_501_for_a_rep_and_404_for_an_artist`; `fixture_makes_a_world` (lead, two reps, 2 lists, 6 companies, 20 people, each with a main phone; emails returned).
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement** the shells of C5 and the `SalesUser` extractor. **Step 4: Run** the whole `cargo test -p api --test it` — PASS. **Commit** `feat(sales): API shell and fixtures`.

### Task 5: Web shell and stubs

**Files:**
- Create: everything listed in C6
- Modify: `web/src/lib/nav.ts`, `web/src/lib/nav.test.ts`, `web/src/routes/(app)/+page.server.ts`, `web/src/lib/api/{openapi.json,schema.d.ts}` (regenerated)
- Test: `web/src/lib/nav.test.ts`, `web/src/lib/sales/nav.test.ts`, `web/src/lib/sales/wrapup.test.ts`, `web/tests/e2e/sales-shell.spec.ts`

**Interfaces:** Consumes C1 (`sales_caps`). Produces C6.

- [ ] **Step 1: Failing unit tests:**
  - `nav.test.ts`: `a_sales_only_user_lands_on_sales` (`landing` → `'sales'`); `a_lead_with_sales_caps_sees_a_Sales_link_after_Schedule`; `a_studio_user_without_sales_caps_sees_no_Sales_link`.
  - `sales/nav.test.ts`: a rep sees exactly Today, Inbox, People, Companies; the lead also Team, Numbers, Imports, Parked, Settings, in that order.
  - `wrapup.test.ts`: `open` sets `pending`; a second `open` for another person while one is pending is refused (returns false); the same person is allowed (Call again).
- [ ] **Step 2: Run** `npx vitest run src/lib/nav.test.ts src/lib/sales` — FAIL. **Step 3: Implement** C6 with the UI kit's `Tabs`, `PageHeader`, `EmptyState`. **Step 4: Run** `npx vitest run` and `npm run check` — PASS, 0 errors.
- [ ] **Step 5: Write** `sales-shell.spec.ts` (run in Wave 2): a rep signs in and lands on `/sales/today`; the tabs are the four; `/schedule` shows the not-found page; a studio artist opening `/sales/today` gets the not-found page; no axe violations on the shell at desktop and phone width.
- [ ] **Step 6: Commit** `feat(sales): web shell and seams`.

### Task 6: Hand-off check

- [ ] **Step 1:** Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, the full Rust suite, `npx vitest run`, `npm run check`, `scripts/ci-secret-scan.ps1`. Expected: all clean.
- [ ] **Step 2:** Confirm every file in C7 exists and every stub in C4–C6 compiles and is imported where the contract says (grep each name).
- [ ] **Step 3:** Fast-forward the eight lane worktrees to this commit and create the lane branches of the overview.
- [ ] **Step 4:** One fresh reviewer (Opus) reads the diff against this plan's Contracts and Review Focus. Fix what it finds, once. Then Wave 1 starts.
