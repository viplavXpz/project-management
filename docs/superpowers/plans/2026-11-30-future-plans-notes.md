# Notes for Plans 5–8: what "recorded on the client's behalf" adds

Written 30 Nov 2026, when the product owner decided that the studio can record any client decision made
outside the portal (Plan 3B, `2026-11-30-plan-03b-client-decisions.md`; Plan 4's "Changed by Plan 3B"
section). Plans 5–8 are not written yet. Each must include the items below; they are requirements, not
suggestions. The shared pieces they build on: the capability `client_decision.record`,
`domain::on_behalf` (`Agreement`, `via_phrase`), `app.on_behalf_records`, the backstop trigger
`app.guard_client_decision()`, the client-safe `app.project_history` with `GET /api/projects/{id}/history`,
and the web `recordDecision()` dialog and `History.svelte`.

## Plan 5: Schedule and My work

- **Locked dates on the schedule:** an agreed date moved by a recorded approval is an agreed date like any
  other (◆ line). Its tooltip says how it was agreed ("Agreed for the client on a call, 2 Dec").
- **Moving across a locked date:** the schedule's "ask the client to move the date" offers, for people
  with `client_decision.record`, a second choice "They already agreed: record it", which is Plan 3B's
  one-step `POST /api/projects/{id}/date-changes/record`. It never moves a locked date any other way.
- **My work:** logged client feedback (Plan 4 D38) becomes ordinary assigned comments once recorded; the
  fix card shows "From the client's call, 2 Dec" instead of a client author's name. Logged comments that
  are not recorded yet never appear on anyone's My work.
- **Final masters:** artists and freelancers upload masters by default since Plan 3B (`final.upload`); a
  delivery task in My work can link to the Delivery page.
- **No client login:** turn and "waiting on client" counters on the schedule and Projects home stay right
  for projects without client members (the studio records; the turn still says Client until it does).

## Plan 6: Client home and progress

- **"Needs you":** an item disappears as soon as the studio records the decision; nothing asks the client
  to do it again.
- **Recent decisions:** the client home and the project page show recent history entries (from
  `GET …/history`), and entries recorded on the client's behalf carry the "On your behalf" badge with how,
  when and the note. Never a studio person's name.
- **Wording for people who cannot act:** "A client lead confirms this here, or tells the studio, who records
  it for you" (reviewers, and every action the client side cannot take in the portal).
- **Projects without a client login:** the studio's Projects home shows them normally; the client home has
  nobody to show them to. A client invited later sees the full history, including everything recorded
  before they joined.
- **Withdrawn finals** show on the client's project page as "taken back by the studio on {date}: {reason}",
  not only on the Delivery page.

## Plan 7: Notifications, live updates, reminders

- **Every recorded decision notifies the client side.** Recipients: the client people who could have made
  that decision in the portal (holders of the matching client capability on the project), or, when there
  are none, every active client member. Nothing is sent when the project has no client login.
- **Wording** (email and the WhatsApp template; the template needs Meta approval before launch, so draft it
  early): "Recorded on your behalf: {decision}, agreed {via phrase}, {agreed_on}. Note from the studio:
  "{note}". If this isn't right, reply to the studio." Never the recorder's name. The link lands on the
  project's history entry.
- **Source:** derive the events from `project_history` rows (and the audit actions that carry
  `data.on_behalf`), in the same outbox transaction, so a recorded decision can never go unannounced.
- **The studio side:** the other Leads get "Lena recorded the client's approval of the plan (agreed on a
  call, 30 Nov)" in the studio channel; the recorder does not notify themself.
- **Reminders:** a reminder about a pending client decision stops as soon as the studio records it; reminders
  never go to projects without a client login.
- **Live updates:** client channels carry history entries (client-safe facts only) and never logged
  comments before they are recorded; studio channels never carry client drafts.
- **Withdrawn finals:** notify the client people who could download them ("The studio took back Final 1:
  {reason}").

## Plan 8: Production hardening and audit

- **Audit viewer** (`audit.view`): shows and filters `data.on_behalf` (recorded by, via, agreed on, note),
  with a filter "Recorded for the client".
- **Dispute support:** an export of a project's decision history (who decided, in the portal or recorded,
  how and when, the note) as a PDF or CSV for the studio, for disagreements with a client.
- **Abuse and mistakes:** a rate limit on the record endpoints; an alert when one person records many
  decisions in a short time; the documented correction path (records are immutable; a correction is a new,
  recorded decision whose note says what it corrects).
- **Security review:** the backstop trigger on every decision table (plans, date changes, rounds,
  approvals, approval requests, any future priced-change request); `on_behalf_records` and
  `project_history` stay append-only; the opaque `recorded_by` id readable by a client context in SQL
  stays the only residual, and is re-assessed.
- **Personal data:** agreement notes may name people; include them in data-export and deletion requests,
  and keep them out of logs (they are already out of URLs).
- **Priced changes:** a priced extra round or change request is recordable on the client's behalf like any
  client decision, with the price in the record's facts.
- **Storage (from Plan 3B's product call e):** verify on the production bucket that the 30-day hidden-file
  retention and the CORS rule are set (`scripts/b2-bucket.ps1 -Show` in the release checklist); restore
  drills include un-hiding a deleted final; consider B2 Object Lock for released finals once withdrawal
  and retention rules are settled.
- **Burn-in watermarks:** the internal-review watermark stays identical to the client's (Plan 3B product
  call b), including when burn-in arrives.
