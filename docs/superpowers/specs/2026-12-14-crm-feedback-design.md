# CRM feedback, 14 December: design

Status: draft for the owner's approval. Branch `claude/crm-feedback`, off `main` at `f4b40e8` (the
version running live).

## Why

Satyendra, a sales rep, tested the live CRM on 14 December and sent seven points. Four are faults
in what is live (3 to 6). Three are gaps in how a rep works (1, 2, 7):

- He plans the next step on almost every lead, at any stage, and today he can only give it a date.
  Example: he finds someone on LinkedIn, emails them, adds the lead, and wants it back in two days
  as "email again, waiting for a reply".
- Anything entered by mistake cannot be fixed.
- On the lead page, the note box and the call's Answered / No answer choice look unrelated.

Success: a rep can plan, log, fix and follow up a lead without a workaround, and nothing on the
lead page shows a fault he has to report.

## Goals

1. A **next action** on each lead: what (Call, Email or WhatsApp), when, and what we are waiting for.
2. People **edit and delete their own** history entries, like Slack. No time limit.
3. "WhatsApp instead" lands on the WhatsApp tab.
4. "Call from my phone" can be cancelled without logging a call; a real second call is never
   refused as a duplicate.
5. Send brochure says up front when there is nothing to send, and where to fix it.
6. Book meeting says why Google refused, and the log keeps Google's reason.
7. The call's result, the outcome and the note are one card.

## Non-goals

- Several open actions per lead (one next action at a time; approach A below).
- Editing or deleting other people's entries, for anyone, the sales lead and Admins included.
- Editing emails or WhatsApp messages that went out, meetings, imports, owner moves or onboarding.
- Enabling Google Calendar for the portal's Google Cloud project, and uploading the brochure PDF:
  the owner does these outside the code.

## Anti-goals (a failure even if it works)

- A deleted or changed outcome leaves the lead's tries, retry, follow-up, status or the Numbers
  wrong.
- A rep loses what he typed (the outcome form's rules for unsaved work stay).
- Someone can change an entry that is not theirs.
- The lead page grows a second place that decides when a lead comes back to Today.

## Approaches

For the next action, the owner chose **A**.

- **A. On the follow-up (chosen).** Two fields beside the existing follow-up date and time: the
  action and what we are waiting for. Today already sorts by the follow-up date, so it keeps one
  source of truth. One next action per lead; when it is done, the rep sets the next one.
- **B. A list of tasks per lead.** Several open actions, a new Today section. Rejected: far more
  work, and two places deciding when a lead comes back.

## The parts

### 1. Next action

**Data.** `app.sales_people` gains:
- `follow_up_action text null`, one of `call`, `email`, `whatsapp`; null reads as `call` (every
  follow-up today is a call).
- `waiting_for text null`, at most 200 characters.

Both are set together with `follow_up_on` and cleared whenever `follow_up_on` is cleared. Every
status write that sets the follow-up today sets them too (the outcome form, the wrap-up, the
status change, bulk follow-up changes in the tables, imports leave them null).

**A status change keeps the next action by default (the owner's rule).** Today a status that
needs no follow-up wipes the follow-up date. From now on:
- A status that needs a follow-up: its follow-up row starts filled with the lead's current next
  action, so it stays unless the rep changes it.
- A status that needs none, on a lead with a next action: the form says so in one line and offers
  to remove it, kept by default. "Next action stays: Email on Thu 18 Dec · waiting for a reply.
  [Remove it]". The same line in the outcome card, the status menu and the phone sheet.
- A closed status: the same line, but set to remove by default, since a closed lead never comes
  back to Today.
- Bulk status changes in the tables keep the next action, except for closed statuses, which clear
  it; the bulk confirm line says which.
- The server follows what the form sends: the status write only touches the follow-up fields when
  told to keep, set or clear them.

**The list.** A studio setting `lead.waiting_for` beside `lead.lost_reasons`, edited in the same
place in Sales settings. Default:
- A reply to my email
- Meeting date confirmation
- Brief or references
- Costing approval or PO
- Files or documents

The rep may also choose **Other** and type a few words.

**Where it is set.**
- The outcome form's follow-up row gains **Do** (Call, Email, WhatsApp; Call chosen) and
  **Waiting for** (optional).
- A new **Set next action** on the lead page, beside Next step and in the "…" menu: day, time,
  Do, Waiting for. It changes only the follow-up fields, never the status. Offered on any lead
  that is not closed and not parked. It writes one history entry, "Next action: Email on Thu 18
  Dec · waiting for a reply".
- The add-a-lead form: an optional next action.

**Where it shows.**
- The lead page's Next step: "Email on Thu 18 Dec · waiting for a reply".
- Today: the row says the action and what we wait for; its main button follows the action. Call
  calls (as now). Email opens the lead on the Email tab with the follow-up template filled in.
  WhatsApp opens the WhatsApp tab with the box ready.
- The calling queue: Email and WhatsApp leads stay in their place in the queue. Opening one never
  dials it by itself; its main button is the action's (Email or WhatsApp), with Call still there.
  Save and next steps on as now.
- The People table: a "Next action" column and a "Waiting for" filter.

**Follow-up template.** Email templates in Sales settings get a "Use for follow-ups" tick, at most
one at a time. An Email action opens the composer with it; with none ticked, an empty composer.

**When an Email or WhatsApp action is done.** Sending one email or message from the lead page, to
a lead whose next action is of that kind and due today or earlier, clears it (a send of the other
kind, or before the day, leaves it), and the page asks "What next?" with the next-action
picker (dismissable; the lead then has no next action, as after any call with no follow-up).

### 2. Edit and delete your own entries

Only entries whose author is the signed-in person. No time limit. Nobody edits or deletes other
people's entries.

| Entry | Edit | Delete |
|---|---|---|
| Note | Its text | Yes |
| Call outcome or logged outcome, the **latest** one on the lead | Note, Answered / No answer, status, next action | Yes, and it is undone |
| An older outcome | Its note only | No |
| Next action entry | No (set a new next action) | No |
| Email, WhatsApp, meeting, import, owner, onboarded | No | No |

- **Undo.** From this release, each outcome entry keeps a snapshot of what it changed: the status,
  lane, follow-up fields, meeting fields, lost reason, tries, next try and parked time from just
  before it. Deleting, or changing the status or result of, the latest outcome puts that snapshot
  back, then (for a change) applies the new choice as a fresh outcome would.
- **When undo is not offered** (Edit of the note still is): the entry has no snapshot (saved
  before this release); anything after it changed the lead, from anyone (a later outcome or
  status change, a next action, a meeting, an owner move, onboarding; notes, emails and WhatsApp
  messages do not count, as they change nothing the snapshot restores); the lead is no longer the
  author's; the outcome parked the lead, handed it to another rep, or reached DC and asked the
  closer.
- **A change rewrites the entry in place.** Changing the status or the result of the latest
  outcome keeps the same entry and its time, updates its call record (Answered or No answer) and
  regenerates its summary line. Editing an older outcome's note regenerates its summary too; the
  tries in it stay as they were.
- **Real calls stay.** A call the browser phone made really rang, so its outcome can be changed but
  not deleted. Deleting the outcome of a "Call from my phone" or of a logged outcome also removes
  its call record, so Today's counts and the Numbers no longer count it.
- Edited entries show "(edited)". The earlier text is kept in the entry's data for audit; it is
  not shown.
- On the page: a "…" on your own entries (on hover and on keyboard focus) with Edit and Delete.
  Delete asks once: "Delete this note?" / "Delete this outcome? The lead goes back to how it was
  before it."

### 3. "WhatsApp instead"

After the save, open the WhatsApp tab in place (no page reload), scroll to it and put the focus in
the message box, as the WhatsApp button in the page header does. In the calling layout the queue
stays.

### 4. "Call from my phone" cancelled

- The outcome form, after a "Call from my phone" only, gains **Didn't call**. It closes the form
  and writes nothing. (Chrome's "Open Phone?" pop-up does not tell the page whether Cancel was
  pressed, so the rep says it.)
- The server's rule "the same result for the same lead within 60 seconds is a duplicate" goes.
  Instead each press of "Call from my phone" gets its own key, kept with the waiting outcome
  (across a reload too) and sent with the save. The same key saved twice returns the first save's
  result instead of an error; a new press is a new call. A hand-logged outcome gets its key when
  its card opens. The key is stored on the call record, unique per rep, and remembered for good.

### 5. Send brochure with nothing to send

- When no brochure template has a file or a link, Send brochure is greyed with the reason beside
  it, "The brochure has no file yet", wherever it is offered (the "…" menu, the outcome form).
- For the sales lead and Admins the reason is a link to the brochure in Sales settings.
- With several brochures, only those with a file or link are offered.

### 6. Book meeting refused by Google

- The Google Calendar client keeps Google's error reason (the status and Google's short reason
  and message, at most 300 characters, never a token or an address) and the server logs it.
- A 403 from Google answers with its own code. The form says: "Google Calendar refused to create
  the meeting. Ask an Admin to check that Google Calendar is switched on for the portal." Other
  Google failures say "Google Calendar did not answer. The meeting was not booked. Try again in a
  moment."
- If Google made the event but the portal then fails to save the meeting, the portal tries to
  delete the event, so "not booked" is true.

### 7. One card for the call

- While a call waits for its outcome, or an outcome is being logged by hand, one card stands at
  the top of History, where the note box is: the result (Answered, No answer, and Didn't call
  after a "Call from my phone"), then the statuses, the next action, a **Note** field (today's
  Remark, renamed) and Send brochure / Book meeting. The separate note box hides while the card is
  open and comes back after.
- The No answer form gets the Note field too (it has none today); the note goes with the outcome.
- The right-hand outcome column goes; History and the card share one column. The card keeps
  today's rules: it fits a 1366 x 768 window with Save and next in view, its keys, Escape ignored
  while unsaved. On a phone it stays a sheet, with the Note field.

```
┌ Call with Sana Iqbal ────────────────────────┐
│ [Answered] [No answer] [Didn't call]          │
│ What happened?  1 Call back  2 Mail brochure … │
│ Next action  Email · Thu 18 Dec · Waiting for │
│ Note ______________________________________   │
│ Also: Send brochure  Book meeting             │
│ [Save and next  Enter]                        │
└───────────────────────────────────────────────┘
History
  …
```

## Constraints

- Postgres 18 with forced row-level security on every sales table; the new columns and setting
  follow the existing policies. New migration after `0092`.
- No live Google, Exotel, Meta, Apollo or Gemini calls in tests (the existing fakes).
- The words on screen follow the portal's plain style; every greyed control says why in visible
  text.
- Today's existing rules (sections, order, counts, the calling layout) do not change apart from
  the row's action and words.

## Left to the builder

- Column, setting, endpoint and component names; the history entry kind for "Next action".
- How the per-press key travels (the existing `Idempotency-Key` handling, or a field on the
  wrap-up) as long as the behaviour in part 4 holds.
- How the snapshot is stored in the entry's data.

## Calls made in this design (not asked of the owner)

- One "Waiting for" list for the studio, editable by whoever edits lost reasons.
- Null action reads as Call, so every existing follow-up keeps working.
- Undo only on the latest outcome; older ones keep their note editable only.
- Browser-phone call outcomes can be changed but not deleted.
- The outcome card moves into the History column (point 7, done without a screenshot).
- Sending a due Email or WhatsApp clears the next action and asks "What next?".
- Undo is blocked by anything later that changed the lead, and by an outcome that reached DC and
  asked the closer.
- A changed outcome is rewritten in place, keeping its time.
- Email and WhatsApp leads stay in the calling queue and are never dialled by themselves.
- A closed status removes the next action by default (the rep can keep it); bulk changes follow
  the same rule without asking.
