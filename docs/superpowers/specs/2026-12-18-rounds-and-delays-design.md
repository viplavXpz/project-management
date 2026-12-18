# Review rounds per step, and delays: design

18 Dec 2026. Status: approved by the owner on 18 Dec, with the recommended answer to each
question below.
Mockup: `ux-review/rounds-delays-18-dec/mock.html`.

## The owner's answers (18 Dec)

1. **A**: 3 rounds shared across the project is the default on Create and in the helper.
2. **A**: the studio's lateness on agreed dates goes to the client as one grouped request, which
   they approve with one press; a Lead may record an answer the client gave on a call.
3. **A**: the client is always told about a pause, by email and an "On hold" line.
4. **A**: Lead Artists, Admins and staff artists on the projects they run, with the existing
   rights (`date_change.request` to move dates, `project.edit` to pause).

## The questions as they were asked

1. **What Create pre-selects.** Every project gets a rounds mode and a number. Which one is
   pre-selected, and is the one the AI helper assumes when nobody says?
   - A. **3 rounds shared across the project**, as today. *(Recommended: nobody who skips the
     field sees a change, and it is one constant to change later, `draft::USUAL`.)*
   - B. 2 rounds on each review step.
   - C. 3 rounds on each review step.
2. **The studio is late and the client already agreed the dates.** You asked for "a Lead
   confirms, then the client gets an email". For the studio's own lateness that would move dates
   the client agreed without asking them. Since Plan 3, agreed dates move only with the client's
   yes.
   - A. **The press asks the client.** It sends all the new dates as one request, and the client
     approves them with one press. If the client already agreed by phone, the Lead records that
     instead (Plan 3B). *(Recommended: it keeps the rule clients rely on, and it is still one
     press for the Lead.)*
   - B. Move the dates and tell the client, as for client lateness.
3. **Is the client told when a project is paused?**
   - A. **Always.** They get an email and an "On hold" line, with an optional reason.
     *(Recommended: their reminders stop and their dates move on resume, so they must know.
     Telling them is also what allows their agreed dates to move on resume without a request.)*
   - B. The Lead chooses each time. If the client was not told, the resume falls back to a date
     request (see question 2).
   - C. Never.
4. **Who confirms a date move and pauses a project?**
   - A. **Whoever may ask for date changes on the project today (`date_change.request`):** Lead
     Artists, Admins, and staff artists on the projects they run (9 Dec decision). *(Recommended:
     it follows "artists run their own projects".)*
   - B. Only Lead Artists and Admins. This needs a new right.

The rest of this doc follows those answers.

## Where I push back

- **No switching the rounds mode once a round exists.** The `extra` mark on a round is stored
  when it is sent, and an extra-round request was approved or declined under the old rule.
  Recounting under a new rule would show "4 of 3 used" next to "extra round declined" for the
  same send. Changing the **number** stays allowed at any time, as today, and so does "mark as
  not counted". Those two cover the real need: "give them one more".
- **The studio's lateness needs the client's yes** (question 2).
- **The client never reads "You are 3 days late".** The client's pages already follow a rule:
  never show a lateness count for something the client still has to do (`client/words.ts`). The
  suggestion banner with the count is for the studio only. The client's email states the dates
  plainly and without blame.
- **No new WhatsApp messages in this release.** Every new WhatsApp message needs a template that
  Meta approves first, and you submit those. These events go by email and in the app. The one
  exception reuses an approved template: a date request reuses `xp_date_change_request`.
- **Per-step numbers ("Modelling 1, Hero film 3") are not part of this.** It is one number per
  project in both modes. A per-step override can be added later as a nullable
  `milestones.round_limit` without migrating anything.

## 1. Review rounds

### Today (read from the code)

- `projects.round_limit` (0006, default 3) is the only limit.
- A **round** is one press of Send feedback that carries comments, or one round the studio
  records for the client (`app.rounds`, 0022). Sends that only approve or check things are not
  rounds (D4).
- Late comments join the latest open round until the studio starts on it, and make no new round
  (owner answer 1).
- The count is **project-wide**: `db::rounds::used_and_limit` counts every `counted` round of
  the project.
- At or past the limit, a send becomes an **extra-round request**. A Lead Artist accepts or
  declines it (`extra_round.decide`). A client role without `extra_round.request` cannot send it
  (`extra_round_needs_lead`). Nothing is paid; it is a yes or no. A declined round, or one
  marked "not counted", stops counting.
- Where it shows: the client's project page and review room ("1 of 3 feedback rounds used",
  `roundsLine` and `roundsNear`), the record dialog ("This becomes round 2 of 3"), the studio
  Details panel ("Review rounds included"), and the client help page.

**So existing projects are in the "shared across the whole project" mode.** The migration gives
them that value, and nothing about them changes.

### The two modes

| | Shared across the project (`project`) | On each review step (`milestone`) |
|---|---|---|
| What N means | N rounds for the whole project | N rounds on every review or delivery step |
| What is counted | counted rounds of the project | counted rounds of that step (`rounds.milestone_id`) |
| Extra round when | the project's count reaches N | that step's count reaches N |
| Client reads | "2 of 3 feedback rounds used" | on each step: "Look: 1 of 2 feedback rounds used" |

- **Which steps count.** Clients send feedback on review and delivery steps, since review
  versions can be shared on either (`media::can_share`). Internal steps never have rounds.
- A step's rounds are counted across all its versions. If a Lead reopens a review, its rounds
  still count on the same step.
- Everything else stays as it is: what a round is, joining an open round, extra-round requests
  and who decides them, "not counted", 0 meaning "every send needs a yes", and the 0 to 20
  range.
- **Changing the mode** is allowed until the project's first round is sent or recorded. After
  that it is refused with `round_mode_locked`, and the Details panel shows the setting as text:
  "Set when the first round was sent". The number can still change.

### Code changes

- `domain::review::next_send` stays as it is. `db::rounds::used_and_limit(conn, project,
  milestone)` reads `round_mode` and counts per project or per step. Its callers (send, record
  and `next_round`) already know the step.
- `counts`, `round_counts` and the project views return `round_mode`. In step mode, each
  client-facing milestone view gets `rounds_used`, `rounds_extra` and `round_limit`.
- Words: `roundsLine` and `roundsNear` take the mode and the step. `recordNotice` says "This
  becomes round 2 of 2 on Look". The help answer reads "You get 2 feedback rounds on each review
  step".

## 2. Create, the draft and the AI helper

- **Create screen (`SettingsPart.svelte`).** "Review rounds" becomes a choice between two
  options: *Shared across the project* and *On each review step*, with the number beside it.
  The summary line reads "3 feedback rounds for the whole project", or "2 feedback rounds on
  each review step (4 steps, 8 in all)". Each review and delivery row in `PlanRows` shows a
  quiet "2 rounds" chip in step mode.
- **Draft API.** `ProjectDraft`, `DraftSettings` and `Usual` get `round_mode`
  (`"project" | "milestone"`). If the draft leaves it out, the server fills in the usual value
  and lists `round_mode` in `assumed`. A bad value is the blocking issue `invalid_round_mode` at
  field `round_mode`. `helper_fields` adds it. Create (`routes::projects` and the draft create)
  writes it.
- **The AI helper.** The `draft_project` tool schema (`draft/model.rs`) gets `round_mode`, an
  enum with the description "Whether the review rounds are shared across the project or given
  to each review step, only when the person said." The prompt adds one line: "two rounds per
  stage" or "per review" means `milestone`, and "3 rounds in total" means `project`.
  `resolve.rs` carries it through. The studio facts the helper reads say what the usual is.
- **Helper cards.** The new-project line card and the project-settings card can carry the mode.
  The settings card is refused with plain words ("The rounds are already counted on this
  project; you can change the number") once a round exists.
- **Details panel.** It gets the same choice, under the same lock.

## 3. Delays

### What exists today and is reused

- `client_delay_flags`. A late feedback answer creates one automatically (`source = 'auto'`,
  one per version). It is studio-only, and `settled_at` means "dates stay".
- `studio_notes.expected_on` (0102) gives the client the line "We now expect it by Thu 17 Dec".
- `date_change_requests` is the only way an agreed date moves: the studio asks and the client
  approves. Plan 3B lets a Lead record a decision the client gave elsewhere.
- `planning::missed_agreed` and `client_late` decide when the client reads "Running late", and
  `Health` gives the studio "late" and "at risk".
- The reminder scan (`notify::reminders`) runs once a day after 09:30 IST, on working days only.

### When something counts as late

Each suggestion is **worked out when it is read**, from the same facts the health line uses, so
it is always current. Nothing is stored until somebody decides.

| Case | Late when | Days late |
|---|---|---|
| **Client late** | a shared review version is with the client past its feedback day (`review_due_on`), or the late answer has now arrived (the auto delay flag exists and is not settled) | working days from the feedback day to the day it arrived, or to today while still waiting |
| **Studio late** | a client-facing step is not done past its due day (agreed date, else planned), the client does not hold it, and the plan was sent at least once (the same test as `Health::Late`) | the Lead enters the new date, which is pre-filled from the studio note's `expected_on`, else the next working day |
| **Paused** | see section 4 | working days paused |

- Days are **working days** on the studio calendar, and holidays are skipped, as everywhere else
  in the portal. The examples in this doc assume 26 Jan, Republic Day, is a studio holiday.
- Days inside a pause never count.
- A client who has not confirmed a **sent plan** in time gets no shift suggestion, because no
  dates are agreed yet. The Lead gets a warning only: "edit the dates and send the plan again".
- **When.** On read for the banner. The **daily scan** (the reminder scan, same time and
  catch-up rules) writes the internal warnings once per item (§3.5).
- **While the client is still late**, the banner shows the growing count and suggests waiting:
  "Dates will be suggested when the feedback arrives." It also has a *Move now* button. A later
  arrival can then suggest the days that remain (days already moved are subtracted).

### What the suggestion offers

> **Brightleaf's feedback on Look came 3 working days late** (due Mon 4 Jan, arrived Thu 7 Jan).
> Move Look and the 3 steps after it by 3 working days? Delivery Fri 22 Jan → **Thu 28 Jan**.
> [Move dates] [Move only steps before delivery] [Keep dates] · See the moves

- **Which steps move.** The late step, if it is not done, and **every open step after it**,
  internal ones included, together with their tasks. All move by the same working days.
  - Done steps never move.
  - A step that has started keeps its start date and moves its end date.
  - Moving everything by the same amount keeps the client order (`dates_out_of_order` cannot
    happen).
- **Move dates** (the main button) moves delivery too.
- **Move only steps before delivery** keeps the delivery date. It is offered only when every
  moved step still ends before delivery. Otherwise it shows as disabled, with the reason:
  "Hero film would land after delivery".
- **Keep dates** settles it: the studio absorbs the delay. The flag is settled and the banner
  goes.
- **See the moves** lists every step with its old and new date. "Change by hand" links to the
  schedule.
- **Refused, with one line saying why:**
  - while the plan is with the client (`plan_sent`);
  - while a date change for a step in range waits for the client (`date_change_pending`);
  - on an archived or paused project.
- **Concurrency.** The press sends the days and the dates it showed. Under the project lock it
  compares them, and if anything changed it answers 409 with the fresh suggestion.

### Who sees it and who confirms

- The banner appears on the studio project page, and as one item on the studio home: "Move
  dates? Lumen film".
- It is shown only to holders of `date_change.request` on the project (question 4). Artists
  without it and freelancers see nothing new.
- Clients never see the suggestion.

### Agreed dates

- **Client late, or a pause the client was told about:** the Lead's press moves `planned_end`
  and `agreed_date` together, inside `allowing_agreed_change`. This is a **new reason** the
  agreed-date rule accepts. It is recorded as a `date_shifts` row and a client history row, so
  the client can always see why a date moved.
- **Studio late:** the press **asks the client** (question 2). It creates one
  `date_change_request` per agreed step in range, tied together by a `group_id`. The client gets
  one email and approves or declines them all with one press. Plan 3B's "record the client's
  answer" works on the group too, for "they agreed on the call". Steps that only have planned
  dates move when the client approves.
- If the plan was never sent, the client has seen no dates. Steps move directly, and no email
  goes.

### What the client sees and is emailed

All emails are in the current layout (`email_html_signed`), signed by the project's studio
person, with a facts box and an **Open project** button. In the app, each one becomes a notice and
a line in the project history. No WhatsApp messages (see the push-backs).

**Dates moved (client late).** Subject: *New dates for Lumen film*
> Thanks for your feedback on Look. It reached us on Thu 7 Jan, after the planned Mon 4 Jan, so
> we have moved the remaining dates by 3 working days to give the team the full time.
> **Hero film:** Wed 20 Jan · **Delivery:** Thu 28 Jan
> Reply to this email if these dates don't work for you.

**New dates to approve (studio late).** Subject: *Lumen film: a new date for Hero film*
> We need a little more time on Hero film to get it right. We'd like to move it to Tue 19 Jan,
> and the steps after it by 2 working days.
> **Hero film:** Tue 19 Jan (was Fri 15 Jan) · **Delivery:** Wed 27 Jan (was Fri 22 Jan)
> Please approve the new dates, or tell us if they don't work for you.

- It is tactful: "a little more time", with no excuse invented. The Lead's own reason, if
  given, replaces the first sentence.

**On hold.** Subject: *Lumen film is on hold*
> We've put Lumen film on hold from Mon 11 Jan. *[Lead's reason, if given: "Waiting for the new
> packaging artwork."]* While it's on hold you won't get reminders, and when we pick it up again
> we'll move the dates by the time it was paused and let you know.

**Back on.** Subject: *Lumen film is back on*
> We've picked Lumen film up again today. It was on hold for 10 working days, so the dates have
> moved by the same.
> **Hero film:** Mon 1 Feb · **Delivery:** Mon 8 Feb

**In the app.**
- On hold: the project shows the line "On hold since Mon 11 Jan", in amber, never red. Due days
  on the client's *Needs you* list read "no rush while on hold".
- History rows: "Dates moved by 3 working days after feedback on Look", "On hold from Mon 11 Jan",
  "Back on, dates moved by 10 working days".

### Internal warnings (studio, in the app and by email, category "Delays")

| When | Who | Text |
|---|---|---|
| 1 working day before a client-facing due day, with nothing shared or released for it | the step's people and the date-move holders | "Hero film is due tomorrow and nothing is with the client yet." |
| The first working day a client-facing step is late | date-move holders | "Hero film is 1 day late. Move dates?" |
| Client feedback goes past its feedback day (first day only) | date-move holders | "Brightleaf's feedback on Look is late. Dates will be suggested when it arrives." |
| A late answer arrives | as today, `ClientLate` | now with "Move dates?" |
| A sent plan waits past its day | date-move holders | "Brightleaf hasn't confirmed the plan. Edit the dates and send it again if needed." |

- Each warning is written once, with dedupe key `delay:{kind}:{subject}`.
- The digest gets a "Dates to move" count.
- Paused projects send no warnings.
- The existing `ClientDelays` category keeps its key, and its label becomes "Delays".

## 4. Pause

- **Who:** `project.edit` holders on the project, which follows question 4. A project cannot be
  paused if it is archived, delivered, or already paused.
- **Pause dialog:** an optional reason (up to 200 characters; the client sees it) and the line
  "Brightleaf will get an email" (question 3).
- **What stops:**
  - reminders to the client (the scan skips paused projects);
  - client-late and studio-late clocks (pause days are never counted);
  - feedback due days (frozen and shown as "on hold");
  - the internal warnings;
  - "late" and "at risk" on studio home and in health (the stage shows *On hold*).
- **What still works:** everything else. People can upload, share, comment, send feedback and
  approve. If the client sends feedback during a pause, it is never late.
- **Resume dialog:**
  > Paused Mon 11 Jan to today: 10 working days. Move every open step by 10 working days?
  > Delivery Fri 22 Jan → Mon 8 Feb.
  > [Resume and move dates] [Resume, keep dates]
  - It moves every open step and its tasks, the agreed dates under the pause reason, and open
    feedback days (`versions.feedback_due_on`).
  - Reminders count again from the resume day.
  - It is refused while a date change waits for the client, with the line "Answer or withdraw it
    first". *Resume, keep dates* is always possible.
  - A pause of 0 working days moves nothing.
- Dates never move by themselves. A pause has no automatic end.

## 5. Audit and history

| Audit action | Data | Client history row |
|---|---|---|
| `project.updated` (exists) | `round_mode` added to its data | (none) |
| `dates.shifted` | `cause` (client_late, studio_late or pause), `subject`, `days`, `scope` (from_here or before_delivery), `moves[]` {milestone, from, to, agreed_from, agreed_to} | `dates_shifted` |
| `dates.kept` | `cause`, `subject`, `days`, `note` | (none) |
| `date_change.requested` (exists) | adds `group` and `cause: studio_late` | as today |
| `project.paused` | `reason`, `told` | `project_paused` |
| `project.resumed` | `days`, `moved` | `project_resumed` |

- Every row carries `via_assistant` when the helper's card was used.
- `app.notify_audit_actions()` and `catalogue::AUDIT_ACTIONS` get the three new actions.
- New events: client-side `DatesMoved`, `ProjectPaused` and `ProjectResumed`, and studio-side
  `LateWarning`.

## 6. Migrations (expand-only, from 0125)

- **0125_round_mode.sql**
  - `projects.round_mode text not null default 'project' check (round_mode in
    ('project','milestone'))`, with column grants (insert and update for `xp_app`, select as the
    other project columns).
  - A trigger, `app.guard_round_mode`, refuses a change once the project has any round.
- **0126_project_pauses.sql**
  - Table `app.project_pauses`: id, studio_id, project_id, paused_on date, paused_at, paused_by,
    reason (up to 200 characters, nullable), client_told bool, resumed_on, resumed_at,
    resumed_by, working_days int, dates_moved bool.
  - A unique index allows one open pause per project.
  - RLS: studio members of the project can read; the client can read their project's rows
    (reason and days only, by column grants). Inserts and updates go through `xp_app` under the
    project lock.
- **0127_date_shifts.sql**
  - Table `app.date_shifts`: id, studio_id, project_id, cause, subject_kind and subject_id,
    days, scope, outcome (moved, kept or asked), moves jsonb, delay_flag_id null, pause_id null,
    decided_by, decided_at, note. It is studio-only.
  - `date_change_requests.group_id uuid null`, with an index.
- **0128_delay_notices.sql**
  - Widens the `project_history.kind` check: the same list plus three kinds. Old code stays
    valid.
  - Widens `app.notify_audit_actions()`.

Nothing is dropped or renamed, and nothing old is rewritten.

## 7. Tests (targeted, per the fast-checks rule)

- **domain**
  - Per-step counting, and `next_send` per step.
  - The working-day shift with holidays (26 Jan) and pause days.
  - The suggestion: which steps, the before-delivery check, and days already moved subtracted.
  - The mode lock.
- **db (it)**
  - A send at a step's limit becomes extra while another step is still included.
  - A shared-mode project behaves exactly as before.
  - The `guard_round_mode` trigger.
  - A shift moves agreed dates only under the new reason.
  - Refusals: `plan_sent`, `date_change_pending`, paused.
  - Group approve and decline.
  - Pause and resume move feedback days.
  - RLS: the client reads pauses but never `date_shifts`.
- **notify**
  - Snapshots of the four client emails and the warnings.
  - The reminder scan skips paused projects.
  - Warning dedupe.
- **api**
  - Rights: `date_change.request` and `project.edit`.
  - 409 when the shown dates have changed.
  - The isolation list gets the new fields.
  - The draft: `round_mode` assumed, invalid, and from the helper.
- **web unit**
  - `roundsLine` and `roundsNear` in both modes.
  - The settings summary line.
  - The banner text.
- **One Playwright tour**
  - Create in step mode, then confirm a late-feedback move, then pause and resume.

## As built (18 Dec)

Built on `claude/rounds-delays` as designed, with these differences:

- The client's emails about moved dates, a pause and a resume come from their history rows
  (0028's history trigger), so `app.notify_audit_actions()` is unchanged; 0128 only widens the
  history kinds and their insert policy. The audit actions `dates.shifted`, `dates.kept`,
  `dates.asked`, `project.paused` and `project.resumed` are recorded as designed.
- The studio is late on dates nobody agreed yet: those steps move at once, worded for the client
  as "We have updated the plan", never as their late feedback. When agreed dates are asked for,
  nothing moves until the client approves; then every step, internal ones included, moves with its
  tasks by the same working days. Declined, every step stays where it was.
- The client is told only of days that move in what they read, under the names they read: while a
  sent plan is being changed, steps, names and dates they were not sent yet stay out of the email
  and their history.
- A shift does not set template dates nobody chose: "Send plan" still asks for them.
- The new date the studio picks may not be in the past (`expected_on_past`).
- A client reads the pause's day and reason; who paused is not granted to the application role.
- In the extra-round email of a project with rounds on each step, the round is the step's own
  ordinal ("round 3 of 2" never appears).
- A declined ask is suggested again: the studio is still late. An ask by itself decides nothing.
- "They agreed already" asks for the day and the words; the client reads both.
- On resume an open feedback day always moves by the paused days, also when the dates are kept: the
  client's clock stood still. A waiting plan or date question counts again from the resume day.
- The "on hold" email and line no longer promise that the dates will move: the studio may resume and
  keep them. They say "We'll let you know when we pick it up again, and which dates change."
- The studio home already had a row for a late answer, with its own "ask for a new date". It now
  reads "Move dates?" and leads to the suggestion, so there is one way to act. Late work of the
  studio keeps its row. The daily summary names each such row instead of adding a count.
- Warnings are written only in the first two working days after something went late, so the first
  scan after the release does not announce old lateness.
- Not built: the rounds mode on the helper's new-project card (that card is no longer offered; the
  draft carries the mode), and a fresh suggestion inside the 409 (the page reads it again).
- On hold, nothing reads late anywhere: milestone rows, the review room, Home, the project list, the
  schedule's health, My work ("On hold", under Coming up) and emails. The client's answer while on
  hold is never recorded as late.
