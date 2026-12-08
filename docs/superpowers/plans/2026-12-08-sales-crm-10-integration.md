# Sales CRM — Waves 2 and 3: integration and switch-over Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans. This plan is run by the coordinator on branch `sales-crm`, after the lanes report. Steps use checkbox (`- [ ]`) syntax.

**Goal:** turn eight finished lanes into one working sales area, prove the journeys that cross lanes, and move the team off Twenty in one day.

**Architecture:** merge in a fixed order, regenerate generated files instead of hand-merging them, run everything once, review once, fix once. The switch-over is a rehearsed checklist with a way back.

**Tech Stack:** as the foundation.

**Spec:** `docs/superpowers/specs/2026-12-08-sales-crm-design.md` (all; §12 and §14 for this plan).

## Global Constraints

- Nothing is pushed, merged into `main`, or deployed without the owner's word. Each of those is asked for separately.
- No live provider is called until the owner has put that provider's details in place **and** said to run the real check.
- The secret scan runs before any push. `deploy/.env` is never read or printed.
- One fix round after review (approved gate of 30 Nov). A finding not fixed is written down as a ruling for the owner.

## Review Focus

1. A whole calling day end to end, in a real browser, as a rep (journey J1).
2. The studio side is untouched: every pre-existing test passes and a studio user sees no trace of sales unless granted.
3. A rep cannot reach another rep's person through any route, tab, search, Inbox row, recording link or export.
4. Speed with 100,000 people and 150,000 calls (design §14).
5. The switch-over can be stopped and undone at every step before "reps start".

---

## Part A — Wave 2: integration

### Task I1: Merge

- [ ] **Step 1:** For each lane in the order A, B, D, C, E, F, H, G: read its report (rulings, questions, new environment variables); `git merge --no-ff sales/<lane>` into `sales-crm`; on a conflict in `openapi.json` or `schema.d.ts`, take either side and then run `npm run gen:api`; on any other conflict, stop and find which lane broke the "own files only" rule.
- [ ] **Step 2:** After each merge: `cargo check --workspace --all-targets` and `cargo test -p api --test it sales::`. Expected: PASS before the next merge.
- [ ] **Step 3:** Add every lane's environment variables to `deploy/.env.example` (names and a comment, no values) and pass them to the `api` service in the compose file. Load lane G's exported email templates through lane E's endpoint in the demo data only.
- [ ] **Step 4:** `npm run gen:api`; `cargo test -p api --test it openapi perm_matrix`. Expected: `committed_contract_matches_the_server` and the permission matrix PASS. **Commit.**

### Task I2: Cross-lane wiring checks

These seams were stubs during Wave 1. Each gets one API test in `crates/api/tests/it/sales/journeys.rs`, written first and expected to pass without code changes; a failure means a seam was misused and is fixed in the lane's file.

- [ ] `a_missed_call_wrap_up_uses_the_real_retry_rule` (A + B): no-answer wrap-up → `next_try_at` two working days on, `tries` 1; the fourth → `parked`.
- [ ] `save_and_next_returns_the_next_person_of_today` (A + B).
- [ ] `a_browser_call_ends_in_one_wrap_up_and_one_timeline_entry` (C + A).
- [ ] `a_missed_incoming_call_shows_in_the_inbox_with_whatsapp_waiting_too` (C + D).
- [ ] `an_email_reply_and_a_whatsapp_reply_from_one_person_are_one_inbox_row` (E + D).
- [ ] `booking_a_meeting_from_the_wrap_up_sets_ms_once` (E + A): no double status entry.
- [ ] `an_import_feeds_tomorrows_top_up_by_list_priority` (F + B).
- [ ] `the_board_reflects_calls_from_browser_and_phone` (C + A + H).
- [ ] `onboarding_after_a_meeting_counts_in_the_numbers` (H + A).
- [ ] `the_number_health_written_by_whatsapp_shows_on_the_board` (D + H).
- [ ] `a_covering_rep_can_call_and_message_a_covered_person_and_not_others` (B + C + D).
- [ ] Lane G Task G5 (WhatsApp messages and recordings) is built now.

### Task I3: Full verification

- [ ] **Step 1:** `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; the full Rust suite; `npx vitest run`; `npm run check`. Expected: all clean. Every pre-existing test passes unchanged except the three named in the foundation plan.
- [ ] **Step 2:** The full Playwright suite, including every lane's spec and the `@integration` ones. Expected: PASS. Known unrelated flaky tests are listed by name in the report, not hidden.
- [ ] **Step 3: Journeys in a real browser** (coordinator, with screenshots at desktop and phone width):
  - **J1 A rep's day:** sign in → Today → Start calling → no answer → one click → next person → answered → CB tomorrow → Send brochure → Book meeting → copy text → Inbox reply → answer on WhatsApp → target counter moved.
  - **J2 The lead's morning:** Team board → a flagged rep → their day read-only → Parked → bring back → Imports → spreadsheet → review → list priority → Numbers by list → CSV.
  - **J3 Leave:** set a rep away with cover → covering rep's Today shows the due people → cover ends.
  - **J4 Won:** MS → DC → Onboard → an Admin sees the notice and the draft project.
  - **J5 Outsiders:** a studio artist, a client and a signed-out visitor each try `/sales/*` and get the not-found page or sign-in.
- [ ] **Step 4: Speed** on a database seeded by a script with 100,000 people, 12,000 companies, 150,000 calls, 10 reps: Today under 1 s; next person under 300 ms; People search under 300 ms; Inbox count under 100 ms; Numbers for 90 days under 1 s. Record the measured numbers. A miss is fixed with an index or a query change in the owning lane's file.
- [ ] **Step 5: Memory:** run the API container under its present limit (`API_MEM_LIMIT`, 512 MB) with a 20,000-row import, ten mailbox checks and recording copies running; it must not be killed. If it cannot fit, report the measured need to the owner before changing any limit.

### Task I4: Review, one fix round, hand-over

- [ ] **Step 1:** Three fresh reviewers in parallel on the whole `sales-crm` diff, each with this plan's Review Focus and every lane's Review Focus: **security** (permissions, row-level security, webhooks, token handling, recordings, exports), **correctness** (dates and time zones, races, idempotency, retries), **product** (design §1–§12 point by point, wording, the old CRM's approved behaviour).
- [ ] **Step 2:** One browser QA pass over J1–J5 by a fresh agent, phone and desktop, with axe.
- [ ] **Step 3:** Re-grade the findings by what a rep, the lead or a client would actually get. Fix Critical and Important ones, each with a test that failed first. Minor ones are listed, not fixed.
- [ ] **Step 4:** Report to the owner: what is built, measured speed and memory, rulings, deferred minors, and what is needed from them for Part B. Ask separately for: push `sales-crm`; then merge into `main`.

## Part B — Wave 3: switch-over

Needs from the owner (design §15): Exotel details, the Google project set up (`docs/ops/google-setup-for-sales.md`), the Apollo key, a fresh Twenty backup and file access, WhatsApp templates approved, the rep list.

### Task S1: Real-provider checks (each only on the owner's go)

- [ ] Exotel: one real outgoing call to the owner's own mobile from a test rep; result, duration and recording arrive. Then the incoming trial of lane C Task C4 Step 0, and the Exotel flow set from `docs/ops/exotel-incoming-flow.md`.
- [ ] Google: the owner connects their own account; one email to themselves; a reply comes back into the CRM; one meeting with a Meet link.
- [ ] WhatsApp: one template to the owner's own number; the reply lands in the thread and Inbox; a portal sign-in code still arrives on WhatsApp.
- [ ] Apollo: list the lists; preview one (no import).

### Task S2: Rehearsal

- [ ] Restore the fresh Twenty backup into a throwaway database; run `twenty-copy` into a **staging copy** of the portal database, then `twenty-copy verify`. Expected: verify passes.
- [ ] Give the sales lead (or the owner) the list of split companies and unmatched reps to settle.
- [ ] Time the copy. Walk J1 on the copied data as one real rep's account.

### Task S3: The day (owner present; each step has a way back)

- [ ] 1. Reps are set up beforehand: sales role, Connect Google, calling switched on, one test call each.
- [ ] 2. Announce the freeze. Make Twenty read-only (the owner does this on the Twenty server).
- [ ] 3. Take the final backup; run `twenty-copy --twenty-wins`; run `verify`. **Way back:** reopen Twenty; nothing in the portal is in use yet.
- [ ] 4. Point the Meta webhook and the Exotel call flow at the portal. **Way back:** point them at Twenty again.
- [ ] 5. Run the first top-up; the sales lead looks at the Team board and one rep's Today.
- [ ] 6. Reps start on the portal. From here the way back is no longer free: new calls and notes exist only in the portal.
- [ ] 7. End of day: check Parked, Inbox, the job list for failures, recordings arriving. Twenty stays read-only for a few weeks; switching it off is the owner's call.
