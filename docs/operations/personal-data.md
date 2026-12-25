# Personal data: access requests, erasure, and deleting a project's media

Who this is for: the studio's Admins, and whoever runs the server. Plan 8 H5 built it; the
decisions behind it are D11–D15 of `docs/superpowers/plans/2026-12-01-plan-08-hardening.md` and
the owner's answers of 1 Dec 2026 (erasure anonymises; archived projects keep their media until
an Admin deletes it).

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
string, Referer and Apollo token there; `deploy.md`, "Release of 25 Dec (audit rounds 2 and 3)", step 6,
clears those lines.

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
  those older than a month by hand.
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
