# Copy from Twenty into the sales CRM

The tool is `crates/twenty-copy` (binary `twenty-copy`). It reads a restored Twenty database over a
read-only connection and writes into the portal's database. It never runs inside the API and never
talks to the live Twenty server. This page holds the mapping, the exact commands for the switch-over
day, and the questions the copy raised. Design: spec §10.1 and §12.

**Rule for everyone who touches the dump:** it holds real people. Restore it only into a throwaway
Postgres of your own. Never put rows, names, numbers or emails into the repository, a test, a log
line, a commit message or a report. Reports carry counts, ids and rep emails only.

## What was inspected (G1)

The backup of 29 Nov 2026 (`live-2026-11-29.dump`) was restored into a throwaway Postgres 18 on test
port 5607, database `twenty_rehearsal`, workspace schema `workspace_azitrwi4115kd08in14hwnwun`.
Counts, per source table (soft-deleted rows in brackets):

| Twenty table | Rows | Used for |
|---|---|---|
| `person` | 4775 (0) | people, phones, history fields |
| `company` | 3987 (0) | companies |
| `workspaceMember` | 9 (0) | reps, note authors |
| `_personAssignee` | 4111 (16) | assignee links (the junction) |
| `note` | 9231 (0) | timeline notes |
| `noteTarget` | 9116 (1) | which person or company a note is on |
| `_suppression` | 0 (0) | email opt-outs and bounces |
| `_emailTemplate` | 2 (0) | templates file |
| `_whatsAppMessage` | 40 (0) | later (task G5, Wave 2) |
| `callRecording` | 0 | later (task G5, Wave 2) |
| `_voipCall` | **not in this backup** | calls (the browser-calling object was added after) |

The 29 Nov backup is older than the call object, so the call step is proved by the test fixture only until a fresh backup is rehearsed.

The tool reads columns by name and treats a column an older backup lacks (`callAttempts`,
`lastCallAt`, the whole `_voipCall` table) as empty, so the same binary runs on the 29 Nov backup and
on a fresh one.

## Mapping

Target columns are those of foundation contract C2. "Twenty-wins" means the field follows Twenty on
every run until the portal edits it (see "Re-running").

### Reps
Twenty `workspaceMember.userEmail` (lower case) is matched to a portal user with a **sales grant** in
the studio. No user is ever created. Members with no match are listed with the number of people they
leave unassigned (`unmatched_reps` in the report).

### `sales_lists`
One row per distinct non-deleted `person.importListName`: `name`, `source = 'twenty'`, `twenty_id` =
the name. A list that already exists with that name is reused, untouched.

### `sales_companies`
| Column | From |
|---|---|
| `name` | `company.name` (no name: skipped) |
| `website` | `domainNamePrimaryLinkUrl`, else the first person's `coWebsite` |
| `location` | `addressAddressCity`, else the first person's `location` |
| `country` | the country most of its people's valid numbers come from |
| `segment`, `sub_segment` | the first (oldest) person's value (Twenty keeps them on the person) |
| `owner_id` | the rep with the most people there; tie: most recent activity (newest of person update, last call, last note); tie: earlier email. Every split company is listed in the report. |
| `notes` | notes attached to the company alone, one line block per note (task G3) |
| `created_at` | `createdAt` |
| `twenty_id` | `company.id` |

Not copied: `accountOwnerId` (empty in the backup), employees, revenue, address fields other than the
city, linkedin, avatar.

### `sales_people`
| Column | From |
|---|---|
| `name` | first + last name; if empty, the email, else the number, else "No name" (counted) |
| `email` | `emailsPrimaryEmail`, lower case. Additional emails have no home (counted) |
| `job_title`, `linkedin_url`, `location` | `jobTitle`, `linkedinLinkPrimaryLinkUrl`, `location` |
| `company_id` | the copied company; the owner of the person is then the company's owner |
| `owner_id` | primary assignee (`person.assigneeId`), else the oldest assignee link; mapped to a rep by email; none: unassigned |
| `status` | `status` as is (the 21 codes match). Empty: `UNKNOWN`. A code the portal does not have: `UNKNOWN`, counted |
| `lane` | the status's lane from the portal's status table |
| `follow_up_on` | `followUpDate` (a day; kept as the same calendar day) |
| `meeting_at` | `meetingDate` + `meetingTime` (`HH:mm`, or the old free-text spellings) as an instant in Asia/Kolkata; no readable time: 12:00 IST (counted) |
| `meeting_remarks` | `meetingRemarks` |
| `lead_date`, `data_source`, `lead_category`, `apollo_id` | `leadDate`, `dataSource`, `leadCategory`, `apolloPersonId`. `apolloExtra` is not copied (counted) |
| `list_id` | the list named by `importListName` |
| `country`, `time_zone` | the country of the first valid number; the zone of that country |
| `tries` | `callAttempts` (0 when the backup has none) |
| `last_call_at`, `last_try_at` | `lastCallAt`, else `latestCallDate` / `callDate` as that day in Asia/Kolkata |
| `needs_whatsapp_at`, `needs_email_at` (and `_last_at`, `needs_preview`) | `needsReplyWhatsAppAt` / `needsReplyEmailAt` and `needsReplyPreview`, only while the matching `needsReply…` flag is true |
| `created_at` | `createdAt` |
| `last_activity_at` | newest of the copied timeline entries and the last call (final pass) |
| `twenty_id` | `person.id` |

Not copied: campaign and email-sent fields, unread counts and read times, `mbFromImport`, import job
ids, the "call date" duplicates beyond what is above. `next_try_at`, `parked_at` start empty.

### `sales_phones`
In order: primary number, additional numbers, `corporatePhone`. Numbers are built from the calling
code and number, then through the portal's own `parse_phone` (default `IN`). A valid number is stored
as E.164; an invalid one is kept as text (`e164` = the text, `raw` = the text, `valid = false`). The
first number is the main one when the person has none. Repeats are dropped. A number added in the
portal is never removed.

### Timeline (`sales_timeline`) and company notes
* Each note becomes one `note` entry per person it is attached to (`twenty_id` = `note:<note>:<person>`),
  with its original `createdAt` and, where the author's email matches a portal user, the author.
* A dated title (`12 Oct 2026 - Invalid no`) puts the entry on that day, at the time of day the note
  was written. The text is the note body; if the body is empty, the title's remark.
* The person's whole SDR remarks text is also copied once, dated at the person's creation, headed
  "Remarks carried over from Twenty" (`twenty_id` = `remarks:<person>`). Lines that repeat call notes
  are kept: a repeat is better than a lost line.
* A note on a company alone is added to that company's `notes` text with its date.
* A note with no text, or with no copied person or company, is skipped and counted.

### `sales_calls` (when Twenty has the call object)
`direction` OUT/IN → `out`/`in`; `source = 'browser'`; `number_e164` = the customer's number
(called number for out, caller for in); `result`: COMPLETED answered, NO_ANSWER no_answer, BUSY busy,
MISSED missed, FAILED and CANCELED failed, anything unfinished empty; `provider = 'exotel'`,
`provider_call_id` = `exotelCallSid`; times, `durationSec`, `talkSec`, `wrappedUpAt`, `transcript`
as they are; the AI summary, key facts and suggested status go into `ai_suggestion`. Each call with a
person also gets a `call` timeline entry. An outgoing call whose rep has no account here is skipped
and counted (a call must have its rep). Recordings are copied by the recordings step (below).

### `sales_wa_messages` (whatsapp step)
One row per non-deleted Twenty WhatsApp message whose person was copied (`twenty_id` = message id):
`direction` IN/OUT to `in`/`out`, `body`, `template` from `templateName`, `wa_message_id`, `status` lower
case (unknown means `sent`), `error`, `at` from `sentAt` (else `createdAt`). A re-run adds none twice.

### Recordings (recordings step)
For each copied call whose Twenty record has a stored recording file (the call's `recording` files
field): the file is looked up by its file id (name equal to the id or starting with `<id>.`) anywhere
under `--files <Twenty's stored files folder>`, copied to `<--files-out>/sales/<studio>/recording/<attachment id>`
(the bucket layout) and an attachment row of kind `recording` is added on the call (`ref_id` = call,
`twenty_id` = `recording:<call>`, dated by the run's clock so the retention purge treats it as new).
Upload the `--files-out` folder to the bucket's matching prefix (for example `aws s3 sync <folder>/sales s3://<bucket>/sales`).
Without `--files` and `--files-out`, recordings are counted as "not copied: no file access". The tool
does not write to the bucket itself: `twenty-copy` has no `storage` dependency (its `Cargo.toml` is frozen).

### Flags
`whatsapp_opt_out` ← `optOutWhatsApp`; `email_opt_out` ← `campaignUnsubscribedAt` or a suppression
with reason MANUAL or UNSUBSCRIBE; `email_bounced` ← `campaignBouncedAt` or a suppression with reason
BOUNCE (or COMPLAINT). Suppressions match people by email, case-insensitively. A flag is only ever
switched on by the copy. `do_not_contact` has no Twenty field and stays as it is.

### Email templates
Written to `--templates-out` as `{"templates":[{"kind":"email","name","subject","body","active":true}]}`
for lane E's `PUT /api/sales/email/templates`. Attached files (`letterFiles`) are not exported.

### Not copied, by design
Campaign sends and recipients, flows, tasks, views, Gmail message copies, issues, import jobs and
conflicts, calendar events, workflows (spec §10.1).

## Re-running (how doubles are avoided)

Every copied row carries `twenty_id`; the portal has a unique index on `(studio_id, twenty_id)` for
each table. The tool keeps, in its own schema `twenty_copy` (table `row_state`), what it read and what
the portal held right after it wrote. On the next run, per field:
* Twenty did not change it: left alone.
* Twenty changed it and the portal still holds what the tool wrote: updated.
* Twenty changed it but someone edited it in the portal: the portal's value stays.
* With `--twenty-wins`: every field is brought back to Twenty's value, including edited ones.

Rehearsals do not need `--twenty-wins`. The final run of the switch-over day uses it.

## Commands

All of these run from the repository root. The portal URL must log in as the schema owner
(`xp_migrator`); the Twenty URL needs read access only and is opened read-only by the tool.

```
# 1. Restore the fresh backup into a throwaway Postgres (never the live Twenty containers).
pg_restore --no-owner --no-privileges -d twenty_rehearsal <fresh.dump>
# find the workspace schema: select nspname from pg_namespace where nspname like 'workspace_%';

# 2. Rehearsal: a dry run first (writes nothing), then the copy, then verify, then again.
cargo run --release -p twenty-copy -- --twenty-url <twenty url> --portal-url <portal migrator url> \
  --studio <studio uuid> --schema <workspace schema> --dry-run
cargo run --release -p twenty-copy -- ... --report rehearsal.json --templates-out templates.json
cargo run --release -p twenty-copy -- verify ...
cargo run --release -p twenty-copy -- ...            # second run: every "created" must be 0

# Messages and recordings come with the same copy; add the file folders for recordings:
#   --files <Twenty stored files> --files-out <folder>   then upload <folder>/sales to the bucket.

# 3. Switch-over day, after Twenty is made read-only and a last backup is restored:
cargo run --release -p twenty-copy -- ... --twenty-wins --report final.json --templates-out templates.json
cargo run --release -p twenty-copy -- verify ...      # exit code 1 on any mismatch: stop and look
```

`--only <step>` runs one step (`reps lists companies people notes calls flags templates whatsapp recordings`). Steps need
the ones before them to have run once. Before the first real run: make sure every rep has a portal
account with a sales role, or their people land unassigned (the report lists the emails).

## Questions for the coordinator and the owner

1. **Reps with no account**: who are the nine workspace members, and which of them will have a sales
   account by the switch-over? Anyone without one leaves their people unassigned.
2. **`do_not_contact`**: Twenty has no such field, so nobody is flagged. If the old team tracked it
   some other way (a status, a remark), say how.
3. **Additional emails** and **`apolloExtra`**: the new CRM has one email per person and no Apollo
   text field. They are counted, not copied. Are they needed?
4. **Calls**: the 29 Nov backup predates the call object. The call step is proved on a fixture; rehearse
   it on a fresh backup before the switch-over.
5. **Template file shape**: written as `{"templates":[…]}`; lane E's exact body may differ and the
   coordinator may need a one-line change when loading it.
6. **Deleted-after-copy**: a person deleted in Twenty after a copy stays in the portal (the tool never
   deletes). Fine for rehearsals; at the switch-over Twenty is read-only so it cannot happen.
