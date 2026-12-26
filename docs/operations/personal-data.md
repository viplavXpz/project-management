# Personal data: access requests, erasure, and deleting a project's media

Who this is for: the studio's Admins, and whoever runs the server. Plan 8 H5 built it; the
decisions behind it are D11–D15 of `docs/superpowers/plans/2026-12-01-plan-08-hardening.md` and
the owner's answers of 1 Dec 2026 (erasure anonymises; archived projects keep their media until
an Admin deletes it).

The sections below up to "Deleting an archived project's media" are about **portal accounts**
(studio people and clients). **Sales leads** (the people the sales team calls) are not accounts:
the Admin tools below do not reach them. Their own section, "Sales leads", says where their data
lives, which outside services get it, and the manual steps for their requests.

## What the portal holds about a person

| Where | What | After an erasure |
|---|---|---|
| Their account | name, email, WhatsApp number, Google sign-in, status, last active | name becomes "Former client member" / "Former studio member"; email, phone and Google sign-in removed; deactivated for good |
| Sign-in | sessions, sign-in codes, the code send log, invitation sends | deleted |
| Invitations addressed to them | address, project, dates | deleted |
| Project memberships and studio role | which projects, which role | kept (no personal data; needed for who could decide what) |
| Comments they wrote | the text, on which version | kept, shown under the anonymous name |
| Questions they asked about a plan | the text, on which plan | the text is replaced by "[Removed at the person's request ...]", also in notices about it; messages not sent yet are cancelled |
| QC by a colleague | what they asked a colleague to look at in a draft (up to 300 characters), and which drafts they asked about or checked | the text is replaced by "[Removed at the person's request ...]", also in the notice about it; other people's texts lose the person's name and contact details; that a draft was checked stays |
| Why comments were passed on to a colleague ("Pass on", studio people) | the reason, free text: in the audit log once, beside the current assignment, in notices and messages about it | when the person who passed on, the one who had the comments or the one who got them is erased, the reason is replaced by "[Removed at the person's request ...]" in all of them; messages not sent yet are cancelled, also one that also held other work for that person (one message gathers several things: the whole message is cancelled, and everything in it is still in My work and in the notifications). A reason between other people that names the person is kept, like a comment |
| Why a version was shared without QC (studio people with "Share versions") | the reason, up to 300 characters: while the share waits, and in the audit log | the text is replaced by "[Removed at the person's request ...]"; a reason of somebody else that waits loses the person's name and contact details |
| Decisions they made in the portal | plan confirmations, approvals, feedback sent | kept; the history's copy of their name is rewritten |
| Agreement notes the studio recorded ("Recorded for the client") | free text that may name them | kept, unless the Admin ticks the note: then replaced by "[Removed at the person's request on 2 Dec 2026]" everywhere it is copied (the record, the audit log, the history) |
| Audit log | what they did, and entries about them | kept; their email or phone inside entries becomes "[erased]" |
| AI helper (Gemini) | what the person typed to the helper, and the cards and drafts it proposed from it (a client's name or contact details typed there stay in them) | **not covered yet**: an erasure and the export skip them, and nothing purges them (planned with D7). The helper is off by default. Until then, an Admin asks the developer to clear that person's helper cards and drafts by hand, and says so in the erasure's reason |
| Notifications (Plan 7) | preferences, consent history, delivery metadata | Plan 7's `forget_person` deletes them and keeps a WhatsApp opt-out tombstone (a SHA-256 of the number), so an opted-out number is never messaged again |
| Backups | everything above as it was | the old details stay in backups until they age out: about 65 days (35 days in the backup bucket, then 30 days as a hidden version; see "Where else old copies live") |

Server logs never hold notes, comment text, emails or phone numbers: Postgres runs with
`log_error_verbosity=terse`, `log_min_error_statement=panic`, `log_statement=none` (no row
values, no statement text), the API logs the request path and status only (with Apollo's
webhook token masked as `{token}`), and Caddy logs no bodies, cookies or query strings, in its
access log and in its own log alike (errors, such as the 502 it answers itself while the API
restarts, carry the whole request): the query is cut from the request address, from the Referer
and from a redirect's Location, and Apollo's token is cut off its path. Tests:
`logs::no_note_or_body_in_logs`, `logs::postgres_logs_no_row_values`,
`logs::no_query_string_or_apollo_token_in_the_api_log` (what the API really writes, captured),
`logs::caddy_logs_drop_query_strings_and_the_apollo_token` (both of Caddy's filters),
`ops::tests::the_apollo_token_is_masked_in_the_request_log`; and `scripts/check-caddy.ps1`, which
CI's lint job runs, proves it against the real Caddy, with the API running and with it stopped.

**Until the audit fix of 23 Dec this was not so.** Caddy kept query strings, apart from the
OAuth code and state and the unsubscribe token and person: the Exotel webhook key and callers'
numbers (`key`, `CallFrom`, `from`), Meta's `hub.verify_token` and lead searches (`q` and the
filters) were in the access log, and Apollo's webhook token was in both logs' paths. The old
lines live on in Docker's log files until the containers are recreated or the files rotate out;
the steps to clear them and rotate the Exotel key are in `deploy.md`, "Access logs: after the
23 Dec fix". **Until round 2 of that audit (24 Dec)** Caddy's own log was still unfiltered: each
502 it answered itself (during a release, a crash, a wait of over 30 s) wrote the request's query
string, Referer and Apollo token there; `deploy.md`, "Release of the audit rounds (2 to 6,
migrations 0140 to 0148): the operator's steps", step 6, clears those lines.

## Who may do it

Only people whose role holds **Manage users** (`users.manage`: Admins by default) may export or
erase. Nobody erases themselves, nobody erases someone whose role has more access than their own,
and the last Admin cannot be erased. The database checks the permission again inside its own
functions, so no other path can change a recorded note.

## Answering an access request ("send me my data")

1. Admin → People → the person's row → **Personal data**.
2. **Download their data**: one JSON file, `person-data-<id>-<date>.json`, with a section per
   row of the table above (profile, studio membership, project memberships, invitations, sessions
   (count and last seen, never tokens), comments, plan questions, QC requests (with what
   they asked to look at), decisions, the reasons they gave when passing on comments and when
   sharing without QC, agreement notes that mention them,
   their activity in the audit log (action, when, what kind of thing; no details), downloads).
3. Send it to the person through a channel you know is theirs. The download is recorded in the
   audit log (`privacy.exported`, with section counts only) and in the privacy ledger.

## Removing a single note

When one agreement note holds someone's personal details but the person is not being erased (or
was erased earlier), use Admin → People → the person → **Personal data** → the note → **Remove
this note**, with a reason (no names or contact details in it). The note is replaced everywhere
it is copied, exactly as in an erasure, and the privacy ledger and audit log record it
(`privacy.note_redacted`, ids only). It is refused once the hourly privacy limit is reached.

## Answering an erasure request ("delete my data")

1. Admin → People → the person → **Personal data** → **Erase their data…**
2. Read the agreement notes listed (those that mention them come first). **Tick only the notes
   that hold their personal details.** Nothing is ticked for you. A note is the studio's record
   of how the client agreed a decision: remove it only for personal data, never to settle a
   dispute (for a wrong record, see `correcting-recorded-decisions.md`).
3. Write why (for example "Asked by email on 1 Dec"). Leave their name and contact details out:
   the reason is kept after the erasure, and the portal refuses a reason that contains them.
4. Type their name to confirm, then **Erase their data**.
5. Decision-history exports (CSV and PDF) of projects they were on are deleted at once, and their
   files are queued for removal from storage, so no copy of the erased details stays in a download.

What happens, in one transaction: they are deactivated and signed out; their name, contacts and
sign-in state go; the history's copies of their name and contact values in the audit log are
rewritten; the ticked notes are replaced; Plan 7 forgets their notification data; the audit log
records `privacy.erased` and `privacy.note_redacted` (ids only); the privacy ledger records the
erasure (ids, no names). An erased person can never be reactivated; if they come back, invite
them again as a new person.

**Tell the person:** their details remain in the studio's backups for up to about 65 days, then
they are gone. The backups are in a private bucket that only the server and the owner can read;
the point-in-time backups are encrypted with the studio's own key, the nightly copies are
encrypted by the storage provider at rest. If a backup is restored in that time, the erasure is
applied again automatically (next section).
## Backups and restores

Every erasure and note removal is kept in the privacy ledger (`app.privacy_requests`), which
holds no personal data. `deploy/backup/restore.sh` copies the ledger from the live database
before it restores, puts it back afterwards and runs `select app.privacy_reapply()`, which
replays every erasure and removal (it is safe to run any number of times). The script prints
how many it re-applied.

- A restore of a dump taken **before** migration 0030 has no ledger table: the script warns and
  keeps the ledger file in `deploy/backup/local/`; once the API has migrated, load it with
  `\copy app.privacy_requests from '<file>'` (as `postgres`) and run `select app.privacy_reapply();`.
- If the server is lost with its database, the ledger is only as recent as the backup you
  restore (with WAL-G, Plan 8 H8: minutes). Check the audit log's `privacy.erased` entries in
  the restored copy against your own records of requests, and erase again anyone missing.

## Where else old copies live (and how long)

- **Backups** (`deploy/backup/README.md` section 1): every file in the backup bucket is hidden 35
  days after upload and deleted 30 days after that. "WAL-G keeps 35 days" means: the continuous
  archive and the nightly base backups of the last 35 days are usable for a restore; the older
  ones linger 30 more days as hidden versions that only the owner can bring back. Nothing shorter
  is possible without giving the server delete rights (deliberately not done: a stolen server
  must not be able to destroy the backups).
- **Old data directories after a point-in-time restore** (`.pre-pitr-<utc>` next to the database
  in the `pgdata` volume): a full copy of the database as it was before the restore, including
  people erased since. Delete it as soon as the restore is verified
  (`deploy/backup/README.md`, section 2, has the two commands).
- **Local dumps** on the server (`deploy/backup/local/`, the three newest, plus safety dumps and
  `privacy-ledger-*.copy` from restores): safety dumps are never pruned automatically; delete
  those older than a month by hand. A release run again after it stopped keeps every dump until
  the next nightly run prunes back to three (`deploy.md`, section 5).
- **Offline copies** the owner keeps (`deploy/backup/README.md`, section 1, step 8): delete those
  older than 65 days.
- **Decision-history PDFs** (exports, Plan 8 H3) are objects in the media bucket under
  `exports/`. The app deletes each one 24 hours after it was made, but the media bucket keeps a
  deleted object as a hidden version for 30 days, so a PDF with a person's name in it exists for
  about 31 days. An erasure does not reach those hidden versions; they expire on their own.
- **Deleted media** (below) likewise: 30 days restorable in the app, then 30 days as a hidden
  version in B2.

## Deleting an archived project's media

The owner's rule: archived projects keep all their media. An Admin (`settings.manage`) may delete
it by hand:

1. Archive the project (project page → Project details → Archive project).
2. On the archived project's page, **Media** shows how many files it keeps. **Delete this
   project's media**, type the project code, confirm.
3. Every review file, final and brief of the project is deleted (with its previews). History,
   comments and decisions stay. The audit log records `project.media_deleted` with the file
   count and bytes.
4. The page then says "Media deleted on 2 Dec by Asha · Restore until 1 Jan". Until then
   **Restore media** brings every file back (`project.media_restored`).
5. After 30 days the files are removed from storage and can no longer be restored in the app.
   B2 keeps the removed objects as hidden versions for 30 more days: to recover one, un-hide it
   in B2 (see `deploy/backup/README.md`, "Restore and media") and ask the developer to clear the
   file's deletion in the database.

## Sales leads

A sales lead is a person the sales team calls, writes to or meets. Leads have no portal account,
so "Personal data" in Admin does not list them, and its export and erasure never touch them. The
owner's rule for now (D8): sales data is kept, with no automatic deletion. A lead-level export and
erase action, a never-contact list and a privacy notice are decided (D4–D7) but not built yet.

**Where a lead's data lives** (all in the database, so also in every backup for about 65 days;
see "Where else old copies live"):

| Where | What |
|---|---|
| The lead (`app.sales_people`, `app.sales_phones`, `app.sales_companies`) | name, job title, company, email, LinkedIn, location, time zone, phone numbers, status, next action, notes, the Do not contact, No WhatsApp and No email marks |
| History (`app.sales_timeline`) and the audit log | every status change, note, call, message and owner change, with what was written |
| Calls (`app.sales_calls`; with portal calling, `app.sales_call_events`) | numbers dialled, when, how long, the outcome |
| WhatsApp (`app.sales_wa_messages`, `app.sales_wa_pending_status`) | the lead's number, every message sent and received, delivery and read marks |
| Email (`app.sales_email_threads`, `app.sales_email_messages`, `app.sales_email_sends`, `app.sales_attachments`) | addresses, subjects and bodies of the mail the portal sent or read from the rep's Gmail, attachments (in the media bucket) |
| Meetings (`app.sales_meetings`, `app.sales_meeting_reminders`) | the meeting's time, the lead's email, the reminders sent |
| Imports (`app.sales_import_jobs`, `app.sales_import_rows`, `app.sales_import_companies`, `app.sales_people_imports`) | the uploaded sheet's file name and header, and every staged row as it was in the sheet (the file itself is not kept) |
| Apollo (`app.sales_apollo_fetches`, `app.sales_apollo_fetch_people`, `app.sales_apollo_requests`) | which leads were looked up, and what Apollo sent back |
| Outside the portal | the rep's own Gmail and Google Calendar keep their copies of the mail and the meeting invitations; the rep's phone keeps its call log and any WhatsApp chat made from the phone |

**Which outside service gets which fields:**

| Service | What it gets | Why |
|---|---|---|
| Apollo | first and last name, company name and domain, LinkedIn address, Apollo's own person id | to find a lead's email and phone numbers (Find email, the Apollo fetch); Apollo sends back the email and the numbers |
| Meta (WhatsApp Cloud API) | the lead's WhatsApp number, every message and template sent (with its codes filled: name, meeting day and time) | to send WhatsApp messages; Meta sends the lead's replies and read marks back |
| Google (Gmail and Calendar, through the rep's own Google account) | the lead's email address and the mail the rep sends (subject, body, attachments); the meeting's invitation (title, time, the lead's email as a guest) | to send mail and book meetings from the rep's account; the portal reads the rep's mailbox for mail with the lead's address |
| Gemini (the AI helper) | nothing of a lead: the helper never reads sales data (its company search sees the studio's client companies only: id, name and stage) | — |
| Exotel (portal calling, not in use since 23 Dec) | the lead's number, the rep's number, the call's recording | to place the call |

**Answering a lead's request, until D7 is built** (an Admin or the sales manager; write down the
date and what was done, without the lead's details, in the team's own record of requests):

1. **Access ("what do you hold about me?"):** find the lead (People, search by name, email or
   number). Send them, through a channel you know is theirs: the lead's row from the People
   table's download (filter to that lead, every column), and its history from the lead page. Say
   which services above got their details.
2. **Objection ("stop contacting me"):** on the lead, set **Do not contact** (and **No WhatsApp**
   and **No email**); every send and call then stops. Any rep may undo these marks (B6, logged),
   so tell the sales team. Until the never-contact list (D4) is built, a later import or Apollo
   fetch can add the same person again as a new lead: search for them before each import review.
3. **Deletion ("delete my data"):** there is no erase action for a lead yet. Set Do not contact at
   once (step 2), then ask the owner, who decides with the developer on a one-off removal from
   the tables above. Tell the lead that backups keep the old rows for up to about 65 days, and
   that copies in the rep's Gmail, Calendar and phone are removed by the rep by hand.

## Plan 7 (notifications) integration

Contract C7-3. Plan 8 owns `crates/db/src/privacy.rs`; Plan 7 adds one line to each list there:

- `SECTIONS`: Plan 7's export section (preferences, consent history, the last 90 days of
  deliveries' metadata, never message bodies), a `SectionFn`:
  `fn(&mut PgConnection, UserId) -> ConnFuture<(&'static str, Value)>`.
- `FORGET_HOOKS`: Plan 7's `forget_person`, a `ForgetFn`:
  `fn(&mut PgConnection, UserId, DateTime<Utc>) -> ConnFuture<()>`. It runs inside the erasure's
  transaction, after the deactivation and **before** the anonymisation, so the person's phone is
  still in `app.users` for the opt-out tombstone. It must not log it. Since migration 0038 its data side is `app.notify_forget_core`,
  which `app.privacy_reapply()` also replays after a restore (before the erasure core, while the
  restored row still holds the name, email and phone). Besides the person's own notification
  rows it scrubs their email and phone (whole tokens; phone with or without spaces and dashes)
  everywhere, and their name (whole word, as written; never inside links, addresses, longer names
  or project names) in rows linked to them (their projects, their actions, or about them), from
  `notify_outbox.data`, other people's in-app notices
  (title and body) and queued message payloads, and blanks the forwarded text of their WhatsApp
  replies (their notice body becomes the removal text; unsent emails of it are cancelled).

Purges of Plan 7's own tables are Plan 7's (C7-5).
