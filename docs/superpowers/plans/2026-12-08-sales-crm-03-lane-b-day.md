# Sales CRM — Lane B: the rep's day Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (one agent, this lane only) with superpowers:test-driven-development. Read `2026-12-08-sales-crm-00-overview.md` (rules) and the Contracts section of `2026-12-08-sales-crm-01-foundation.md` first. Steps use checkbox (`- [ ]`) syntax.

**Goal:** each rep opens Today and finds the right people in the right order; unanswered leads come back by the retry rule; fresh leads share themselves out; leave is covered.

**Architecture:** the Today list is computed on read from follow-up dates, retry dates and ownership; nothing is stored per day except a small top-up log. All rules are pure functions in `domain::sales::day`, taking "now" as an argument (never the database clock), with SQL only fetching candidates.

**Tech Stack:** as the foundation; `chrono-tz` for rep and person time zones.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` §7.1, §7.3, §9.1, §9.2, §9.3.

## Global Constraints

- Overview rules 1–12. Own files only.
- **No SQL uses `now()` or `current_date` for a business rule.** "Now" comes from `state.clock`. (A test on this portal broke in December for exactly this reason.)
- Working days come from the rep's `RepDay.working_days` and the studio's holidays (`db::calendar`).
- Defaults (all settings): retry 4 tries, 2 working days apart, alternate half-day; working hours 09:00–18:00 in the person's zone; target 50 different people.

## Owned files

`crates/db/migrations/0057_sales_day.sql` · `crates/domain/src/sales/day/**` · `crates/db/src/sales/day/**` (including replacing the bodies of `record_attempt` and `next_in_today`) · `crates/api/src/routes/sales/day.rs` · `crates/api/src/sales_jobs/day.rs` · `crates/api/tests/it/sales/{today,retry,topup,cover,routes_b}.rs` · `web/src/lib/sales/day/**` · `web/src/routes/(app)/sales/{today,parked}/**` · `web/tests/e2e/sales-today.spec.ts`

## Review Focus

1. A rep in another time zone: "today", "late" and the 06:00 top-up follow the rep's zone; a person's "inside working hours" follows the person's zone.
2. The top-up running twice at once (job plus a rep opening Today): no lead is given to two reps, and nobody gets more than the target.
3. The pool running short: leads are split evenly between reps, not all to whoever ran first.
4. A person parked after the last try, then called from the person page and answered: they leave Parked and the count resets.
5. A rep who is away gets no fresh leads; their covered follow-ups return to them with nothing lost when the cover ends.

---

### Task B1: Settings and the retry rule

**Files:** `crates/domain/src/sales/day/{mod,settings,retry}.rs`, `crates/db/src/sales/day/{mod,retry}.rs`, `day.rs` (routes), tests `retry.rs`, `routes_b.rs`

**Interfaces:**
- Consumes: C3 `SettingKey`, `RepDay`; C4 `settings::*`.
- Produces:
  - Setting keys: `day.retry` → `RetryRule { max_tries: u8 /*4*/, gap_working_days: u8 /*2*/, alternate_half_day: bool /*true*/ }`; `day.hours` → `Hours { start: NaiveTime /*09:00*/, end: NaiveTime /*18:00*/ }`; rep key `day.takes` → `Takes { countries: Vec<String>, segments: Vec<String>, list_ids: Vec<Uuid> }` (empty = no limit); rep key `day.away` → `Vec<Away { from: NaiveDate, to: NaiveDate }>`.
  - `pub fn next_try(rule: &RetryRule, tries_after: u8, tried_at: DateTime<Utc>, person_zone: Tz, hours: &Hours, is_working_day: impl Fn(NaiveDate) -> bool) -> Retry` where `enum Retry { At(DateTime<Utc>), Park }`. Half-day rule: a try before 13:00 person-local is followed by one at 14:30; otherwise at 10:30.
  - Real bodies for `record_attempt` and `next_in_today` (C4 seams).
  - `GET|PUT /api/sales/settings/day` (`sales.settings`); `GET /api/sales/reps` (`sales.see_all`) → reps with `RepDay`, `Takes`, `Away`; `PUT /api/sales/reps/{id}/day` (`sales.settings`).
  - `GET /api/sales/parked?cursor&limit` (`sales.assign`); `POST /api/sales/parked/bring-back { person_ids, to?: user_id }` (tries 0, `parked_at` null, on tomorrow's list); `POST /api/sales/parked/close { person_ids, status }`.

- [ ] **Step 1: Failing unit tests** (`retry.rs`):
  - `first_miss_on_monday_morning_comes_back_wednesday_afternoon`: tried Mon 10:00 IST, rule default → `At(Wed 14:30 IST)`.
  - `afternoon_miss_comes_back_in_the_morning`: Mon 16:00 → Wed 10:30.
  - `weekend_and_holiday_are_skipped`: Thu 10:00 → Mon 14:30; with Mon a holiday → Tue 14:30.
  - `the_last_try_parks`: `tries_after == 4` → `Park`.
  - `a_person_in_dubai_uses_dubai_time`: 14:30 `Asia/Dubai`.
  - `without_alternation_it_keeps_the_same_time_of_day`.
- [ ] **Step 2: Run** `cargo test -p domain sales::day::retry` — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS.
- [ ] **Step 5: Failing API tests** (`retry.rs`): `a_miss_sets_the_next_try_and_a_fourth_miss_parks` (calling `record_attempt` directly; the same through the wrap-up endpoint is an integration test in Wave 2); `an_answered_call_resets_tries_and_unparks`; `changing_the_rule_applies_to_the_next_miss_only`; `bring_back_resets_and_can_move_to_another_rep`; `a_rep_cannot_open_parked`.
- [ ] **Step 6: Run** — FAIL. **Step 7: Implement.** **Step 8: Run** `cargo test -p api --test it sales::retry` — PASS. **Commit.**

### Task B2: Today

**Files:** `crates/domain/src/sales/day/today.rs`, `crates/db/src/sales/day/today.rs`, `day.rs`, test `today.rs`

**Interfaces:**
- Produces: `GET /api/sales/today?rep_id` → `Today { rep_id, called_today: u32, target: u32, sections: [{ key: "due"|"timed"|"retry"|"fresh", label, total, items: TodayItem[] }] }`, `TodayItem { person_id, name, company_name, status, reason: String /* "2 days late" | "today" | "3:30 pm" | "attempt 3 of 4" | "new" */, local_time: String, inside_hours: bool, main_phone }`. `rep_id` other than the caller needs `sales.see_all`. Each section returns at most 100 items plus its `total`.
  - Sections: **due** — `follow_up_on <= today(rep)` and (`follow_up_time` null or the day is before today); late first, oldest first. **timed** — `follow_up_on = today` with a time, by time. **retry** — `next_try_at` before the end of today, not parked, by `next_try_at`. **fresh** — owned, lane working, status UNKNOWN or FU, `tries = 0`, never called, no follow-up; by list priority then `lead_date`.
  - Within a section, `inside_hours` people first; order otherwise kept.
  - `called_today` = distinct people with a call by this rep since the start of today in the rep's zone.
  - `next_in_today` = the next `person_id` after `after` in section order, skipping people called since the list was last built.
- Consumes: `RepDay`, `Hours`, `sales_lists.priority`.

- [ ] **Step 1: Failing unit tests** (`today.rs`): `reason_text` for each case (`"2 days late"`, `"1 day late"`, `"today"`, `"3:30 pm"`, `"attempt 3 of 4"`, `"new"`); `inside_hours_first_keeps_order_otherwise`; `today_for_a_rep_in_london_at_01_00_ist_is_still_yesterday`.
- [ ] **Step 2: Failing API tests:** `sections_hold_the_right_people_in_order` (fixture: 2 late, 1 due today, 2 timed, 3 retry, 4 fresh, 2 closed, 1 parked, 1 other rep's → totals 3, 2, 3, 4 and exact order); `a_closed_or_parked_person_is_never_listed`; `called_today_counts_a_person_once`; `the_lead_can_read_a_reps_today_and_a_rep_cannot_read_anothers`; `next_in_today_walks_due_then_timed_then_retry_then_fresh`; `a_section_is_capped_at_100_with_the_true_total`; `today_answers_under_300_ms_with_5000_owned_people` (an index is used: assert with `EXPLAIN` that no sequential scan on `sales_people` appears).
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::today` — PASS. **Commit.**

### Task B3: Sharing out fresh leads

**Files:** `crates/db/migrations/0057_sales_day.sql`, `crates/domain/src/sales/day/topup.rs`, `crates/db/src/sales/day/topup.rs`, `crates/api/src/sales_jobs/day.rs`, test `topup.rs`

**Interfaces:**
- Produces: table `sales_topups (studio_id, rep_id, day date, given int, ran_at; primary key (rep_id, day))`; job kinds `day.top_up` (payload `{ rep_id, day }`, idempotency key `day.top_up:{rep}:{day}`) and `day.schedule` (once a day per studio: enqueues each rep's `day.top_up` for 06:00 in the rep's zone on their next working day, and re-enqueues itself); `POST /api/sales/today/top-up` (the caller's own; refused with `429` within 10 minutes of the last).
  - `pub fn plan(reps: &[RepNeed], pool: &[PoolLead]) -> Vec<(RepId, CompanyOrPerson)>`: `need = target − (due + timed + retry + fresh already owned)`, floor 0; leads handed out round-robin, one company at a time, respecting each rep's `Takes`; a lead whose company already has an owner goes to that owner and does not count against anyone's need.
  - Pool = people with no owner, lane working, status UNKNOWN or FU, not do-not-contact, with a valid main phone; ordered by list priority, then `lead_date`, then id.
  - Assignment uses `assign_company` / `assign_person` (C4), with `actor = None` and timeline summary "Shared out for today".
- Consumes: `Away`, `RepDay`, `Takes`.

- [ ] **Step 1: Failing unit tests** (`topup.rs`): `need_is_target_minus_what_is_already_due`; `round_robin_is_even_when_the_pool_is_short` (2 reps needing 10 each, 6 leads → 3 and 3); `takes_limits_are_respected` (a rep taking only `AE` gets no `IN` lead); `a_company_goes_whole_to_one_rep` (3 people at one company count as 3 towards that rep's need); `a_lead_at_an_owned_company_goes_to_its_owner`; `higher_priority_list_first`.
- [ ] **Step 2: Failing API tests:** `the_morning_job_fills_each_rep_to_target`; `running_it_twice_gives_nothing_more`; `two_runs_at_once_never_share_a_lead` (two tasks racing; every lead has one owner; row lock on `sales_topups` plus `for update skip locked` on the pool); `an_away_rep_gets_nothing`; `a_non_working_day_gets_nothing`; `on_demand_top_up_is_limited_to_once_in_ten_minutes`.
- [ ] **Step 3: Run** — FAIL. **Step 4: Implement.** **Step 5: Run** `cargo test -p api --test it sales::topup` — PASS. **Commit.**

### Task B4: Leave and leavers

**Files:** same migration, `crates/db/src/sales/day/cover.rs`, `day.rs`, `sales_jobs/day.rs`, test `cover.rs`

**Interfaces:**
- Produces: table `sales_cover (id, studio_id, covered_rep, covering_rep, from_on, to_on, active bool, created_by, created_at)`; the migration **replaces the body of `app.sales_extra_person_ids()`**: people owned by a `covered_rep` of an `active` cover whose `covering_rep` is the context user, with lane not closed and (`follow_up_on <= to_on` or `next_try_at::date <= to_on`). Job `day.cover_tick` (daily, with the clock's date) sets `active` for covers whose dates include today and clears the rest.
  - `POST /api/sales/cover { covered_rep, covering_rep, from_on, to_on }`, `DELETE /api/sales/cover/{id}`, `GET /api/sales/cover` (`sales.assign`). Creating a cover also writes the same dates into the covered rep's `day.away`.
  - `POST /api/sales/reps/{id}/hand-over { to: [user_id] }` (`sales.assign`): every company (and lone person) of the rep is reassigned, split evenly by number of people, whole companies only.
  - Today for the covering rep: covered people appear in their sections with `reason` suffixed " · covering for <name>".

- [ ] **Step 1: Failing API tests:** `during_cover_the_covering_rep_sees_and_can_wrap_up_the_due_people_only` (not the covered rep's undue people); `ownership_does_not_change_and_after_the_cover_they_are_gone_again`; `the_tick_uses_the_clock_not_the_database_time`; `hand_over_splits_evenly_and_keeps_companies_whole`; `a_rep_cannot_create_a_cover`.
- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test -p api --test it sales::cover` — PASS. **Commit.**

### Task B5: Today, Parked, reminders and day settings (web)

**Files:** `web/src/lib/sales/day/{TodayList,TodayHeader,ParkedList,DaySettings,RepTable,CoverDialog,Reminders,reminders.ts}.svelte|ts`, routes `today/+page`, `parked/+page`

**Interfaces:** Consumes `GET /api/sales/today`, the live topic `sales_today` (refetch on a hint), UI kit. Produces `Reminders` (C6): from today's `timed` items it shows a toast "Call-back in 5 minutes" 5 minutes before each time, and, when permission was granted, a browser notification with the same words and no names.

- [ ] **Step 1: Failing unit tests:** `reminders.test.ts` — `due(items, now)` returns the items whose time is 5 minutes away or less and not yet shown; never repeats one; a time already past by more than 15 minutes is skipped. `TodayHeader.test.ts` — "18 of 50 called today"; at target "50 of 50 called today. Target reached."
- [ ] **Step 2: Run** — FAIL. **Step 3: Build** Today as design §7.1 (boxed sections with counts, dimmed rows outside hours with "outside working hours", "Start calling" opens the first person, `?rep=` read-only view for the lead with a banner "You are viewing Asha's day"), Parked (select all, Bring back to…, Close as…), `DaySettings` (retry rule, working hours), `RepTable` (target, days, time zone, takes, away, Cover…, Hand over…).
- [ ] **Step 4: Run** `npx vitest run src/lib/sales/day`, `npm run check` — PASS. **Step 5: Write** `sales-today.spec.ts`: sections and counts match the fixture; a wrap-up elsewhere updates the header without a reload `@integration`; the lead's read-only view; Parked bring-back; phone width; axe clean. **Commit.**

### Done when

`cargo test -p domain sales::day`, `cargo test -p api --test it sales::today sales::retry sales::topup sales::cover`, `npx vitest run src/lib/sales/day`, `npm run check` pass; the spec is written; the report lists rulings.
