# Sales CRM inside the Xperienz portal — design

Date: 8 Dec 2026. Status: **for the owner's approval.** Read by a reviewer against the portal's code and the old CRM on 8 Dec; its findings are in §8.3, §8.4, §11, §13 and §13.1. Nothing is built.

How to read the tags:
- **[owner]** decided by the owner (7–8 Dec 2026, or earlier in the old CRM and still standing).
- **[default]** stands in for a choice that belongs to the sales lead, who is not available. Every one of these is a setting she can change in the app later. None needs a rebuild.
- **[my call]** a choice the designer made. The owner should check these while reading.
- **[builder]** left to whoever builds it.

Old CRM = the Twenty-based "Agency CRM" (`viplavXpz/sales-crm`, branch `agency-twenty`, live at xperienz.xplorazzi.com). Its approved specs and decisions are the baseline for behaviour; this document names where it departs from them.

---

## 1. Intent and why

The sales team (3 reps now, about 10 planned, in India and other countries) spends the day calling leads, about 50 calls a rep a day. Most calls are not answered. Today they work in Twenty, which is slow to refresh, clunky and keeps breaking, and the sales lead hands out each day's contacts by hand.

We are replacing Twenty with a sales area inside the Xperienz portal. Reps spend the day talking to people. The tool builds the list, does the logging, and brings follow-ups back on time. A company that is won becomes a portal client without retyping.

**Success looks like:** a rep opens one screen in the morning and starts calling; an unanswered call costs one click; no promised call-back is forgotten; the sales lead stops allocating by hand; the pages feel instant.

## 2. Goals, non-goals, anti-goals

### Goals
1. Each rep has a **Today** list that builds itself.
2. Everything about a person is on one screen: details, notes, calls with recordings, WhatsApp, email, others at the company.
3. Calling from the browser through Exotel, with a card that follows the call from dialling to wrap-up, and every call recorded.
4. WhatsApp on the company number and email from the rep's own mailbox, inside the tool, with replies in one **Inbox**.
5. A meeting booked in two clicks on the rep's Google Calendar with a Meet link.
6. The sales lead sets rules once (targets, retry rule, who takes which leads, who is away) and watches a **team board**.
7. Leads come in from Apollo and from spreadsheets; all Twenty data is copied across.
8. An onboarded company becomes a portal client and project.
9. Fast: see §14 for the numbers.

### Non-goals at launch
- Bulk email to a list, and multi-step sequences. **[owner: later]**
- Notes written by AI from the recording. **[owner: later]** The data model leaves room (§8.6).
- A second calling provider for other countries. The seam is built; the provider is not (§8.7). **[owner: countries not decided]**
- More than one rep on a person or company. **[owner: dropped]**
- Auto-dialler or power dialler; IVR, queues, transfer, conference, call monitoring. **[owner, old CRM]**
- Calling from inside the browser on a phone or tablet. **[owner, old CRM]**
- Web Push when the browser is closed. **[owner, old CRM]**
- LinkedIn reminders, live transcription.

### Anti-goals (a failure even if it works)
- An accidental click rings a customer.
- A call goes unlogged because the rep closed something.
- A rep sees another rep's contacts.
- The sales area makes the rest of the portal slower, or needs more server than the portal has.
- Anything is sent to a lead automatically without a person choosing to send it.
- AI or automation changes a lead's status silently, other than the plainly mechanical ones listed in §6.2.

## 3. Constraints

- **One server:** 2 vCPU, 8 GB RAM, 80 GB SSD, already almost fully allotted to the portal's containers. The CRM adds **no new container**. **[my call]** (The old CRM fell over on an 8 GB host from polling and unbounded memory.)
- **Sales background work runs inside the API container** as its own small pool on the existing Postgres job queue (call results, recording copy, mailbox check, morning top-up, reminders, imports). It does **not** go to the media workers: those run one job at a time at the lowest priority, so a call result could wait behind a long render. Sales jobs are light (web requests and small files, streamed, in small batches) and must stay inside the API's present memory limit. **[my call]**
- **Stack:** the portal's own. Rust/Axum API, Postgres 18 with forced row-level security, SvelteKit/Svelte 5 web app with the shared UI kit in `web/src/lib/ui`, the Postgres job queue, the live-update hub, the S3-compatible storage crate (Backblaze), the provider adapters in `crates/providers`.
- **Permissions** use the portal's capability model: code asks `can(user, capability)`, never a role name. Anything a user may not see returns "not found".
- **Tenancy:** every CRM row carries `studio_id` like the rest of the portal.
- **Secrets** stay in `deploy/.env`; never printed, never committed. Tokens the app stores (Gmail) are encrypted at rest.
- **No live provider calls in tests.** Exotel, Meta, Google and Apollo each sit behind an adapter with a fake.
- **Look:** the portal's theme and UI kit as cleaned up on 7 Dec (boxed lists, one action plus "⋯", shared Select and DatePicker).
- **Languages and time:** English. Each rep has a time zone; the studio default is Asia/Kolkata.

## 4. Approaches considered

- **A. A new area inside the portal (chosen).** Same sign-in, database, server and look. Fast because the portal's pages already are; a won company becomes a client with no copying; nothing new runs on the server.
- **B. A separate CRM app beside the portal.** A fault in one cannot touch the other, but it needs its own memory on a full server, a second sign-in kept in step, and data copied across at onboarding.
- **C. New screens on top of Twenty's data.** Quickest start, but Twenty stays underneath, and Twenty is the reason for the project.

The owner left the how to the designer. A was chosen because B and C both work against the reason for the project.

## 5. People, roles and who sees what

### Roles
Two new built-in studio roles, as capability bundles **[my call]**:

| Role | Sees | Can do |
|---|---|---|
| **Sales rep** | Only people and companies they own. Their own Today, Inbox, calls, recordings, numbers. | Call, message, note, set status, book meetings, mark onboarded, add a person to a company they own. |
| **Sales lead** | Everything in the sales area: all reps' people, the unassigned pool, parked leads, all recordings. | Everything a rep can, for anyone; assign and move leads; imports; sales settings; team board and numbers; cover for leave. |
| **Admin** (existing) | Everything. | Everything, plus connecting providers and giving people the sales roles. |

- Sales reps and the sales lead sign in on the **"Xperienz team"** tab with Google, like the rest of the team. **[my call]**
- A sales-only user sees only the sales area in the navigation. Studio projects, schedule and client data are not shown to them. **[my call]**
- Other studio roles (Lead, Artist, Freelancer) see nothing of the sales area. **[my call]**
- **A sales role is a second, separate grant.** Today a portal user holds exactly one studio role. Sales access is added beside it, so a person can have a studio role, a sales role, or both (a sales lead who is also a studio Lead, for example), and a sales-only user has no studio role at all. The studio side's permission checks are not changed. Admin has every sales capability. **[my call]**

### Ownership **[owner]**
- **One rep per company.** Everyone at a company belongs to the rep who owns the company. "Find other KDM" means adding another person on the same company.
- Reps cannot see each other's people. Search and "this person already exists" checks never reveal another rep's record to a rep; they say "This company is already with the sales team. Ask the sales lead." **[my call]**
- **Unassigned** people and companies are visible to the sales lead and Admin only.
- A person with no company is owned directly by a rep.

### Capabilities (names are the builder's) **[builder]**
At least: use the sales area; see all sales records; assign and move; run imports; edit sales settings; see team numbers; listen to any recording; manage calling users.

## 6. The core records

### 6.1 Company and person

**Company:** name, website, location, country, segment, sub-segment, owner (rep), notes, link to the portal client once onboarded.

**Person:** name, job title, company, email, LinkedIn link, location, country, time zone, one or more phone numbers (one marked main), status, lane, follow-up date and optional time, meeting date and time and remarks, lead date, data source, lead category, import list, Apollo id, do-not-contact, WhatsApp opt-out, email opt-out, owner (when there is no company).

- **Phone numbers** are stored in international format. Any valid number in any country is accepted. **[my call: the old "10-digit Indian mobiles only" rule is dropped]**
- **Country and time zone** come from the main number's country code, then the location text, and can be corrected by hand. A country with several time zones uses its most populous zone unless corrected. **[my call]**
- **Sales companies are separate from portal client companies** until onboarding links them (§11). **[my call]**

### 6.2 Statuses

All 21 codes are kept with their meanings **[owner]**:

| Lane | Statuses |
|---|---|
| Working | Unknown, NC Not Contactable, CB Call Back, FU Fresh Unqualified Leads, FP Future Prospect, FOK Find Other KDM, MB Mail Brochure, DC Discovery Call done, NR No response |
| Meeting | MS Meeting Scheduled |
| Closed | CO Company Onboarded, NI Not Interested, NNF No Number Found, NS, IN (international number), Irrelevant, LO Left Org, Unfit, RE Repetitive Entry, DC Irrelevant, Cold |

- **NS and Cold** stay as they are; nobody has said what NS means. **[owner: not sure]**
- **IN** was used because Twenty could not call abroad. It stays for old records but is no longer set automatically, since numbers abroad are now workable. **[my call]**
- Rules carried over from the old CRM **[owner]**: a follow-up date is kept only for CB, MB, FP and FU. MS needs a meeting date and time. A closed status takes the person off every list.
- **The tool sets these by itself, and only these** **[default]**: NR after an unanswered call (unless the person is already further along); RE when an import finds a repeat; NNF when an import has no usable number and the lead chooses to keep the person; MS when a meeting is booked through the tool.
- **Picking a status** **[default]**: six buttons (CB, MS, DC, NI, FOK, FP), the rest under "More". Which six is a setting.
- The status list, labels, lanes, colours and "needs a follow-up date" flag are **rows in a settings table**, so the sales lead can rename, hide or add a status without a release. **[my call]**

### 6.3 Timeline

Every person has one timeline, newest first: notes, calls, status changes, WhatsApp messages, emails, meetings, imports, owner changes. A note is free text with a date and author. Old "SDR Remarks" and call notes from Twenty become notes on the timeline (§10.1).

## 7. The rep's day

### 7.1 Today

```
 Today · 18 of 50 called                         [ Start calling ]
 ┌ Follow-ups due (6) ─────────────────────────────────────────┐
 │ ● Rohan Shah · Lumen Audio          CB   2 days late        │
 │ ● Priya Nair · Kavi Skincare        FP   today              │
 ├ Call back at a set time (3) ────────────────────────────────┤
 │ ● Anita Rao · Brightleaf            CB   3:30 pm            │
 ├ Try again (12) ─────────────────────────────────────────────┤
 │ ● Sana Iqbal · Nord Home            NR   attempt 3 of 4     │
 ├ Fresh leads (11) ───────────────────────────────────────────┤
 │ ● Vikram Bose · Tidal Watches       new  her time 11:20 am  │
 └─────────────────────────────────────────────────────────────┘
```

- **Sections, in this order:** late and due follow-ups; call-backs with a time today; people to try again; fresh leads.
- **The list is worked out when it is opened**, from follow-up dates, retry dates and ownership. It is not a stored list, so nothing has to be "rolled over": what was not done yesterday is simply still due. **[my call]**
- **Daily target** **[default: 50 different people, per rep, adjustable]**: a person counts once however many times they are dialled that day. The header shows progress.
- **Fresh leads top up the day.** Each working morning (and when a rep opens Today with too few), the tool gives the rep enough fresh leads to reach the target after due follow-ups and retries are counted. Fresh leads come from the unassigned pool, by the sharing rules in §9.2. **[owner: automatic]**
- **Local time.** Each row shows the person's local time. People inside their working hours (default 9:00–18:00 their time, a setting) come first within a section; people outside are shown dimmed with "outside working hours", not hidden. **[my call]**
- **Start calling / Save and next** walk the list in order. The next person's page is loaded ahead so it opens at once.
- A rep can also work from **People** (their full list with search and filters: status, lane, import list, country, follow-up date) and **Companies**.

### 7.2 Person page

```
 Anita Rao                                   CB · follow up Thu 3:30 pm
 Head of Marketing · Brightleaf Appliances · Pune · her time 3:26 pm
 +91 98765 01234 ▾     anita@brightleaf.example
 [ Notes ] [ Calls 2 ] [ WhatsApp ] [ Email ] [ Company · 3 people ]
 2 Dec  CB. Liked the mixer film. Asked to call Thursday 3:30.
 28 Nov MB. Brochure sent by email.
 26 Nov NR. No answer, attempt 1.
```

- One screen, tabs load only when opened. Editing a field is in place.
- **Phone number menu** on every number, everywhere it appears **[owner, old CRM]**:

```
 +91 98765 01234 ▾
 ┌───────────────────────────┐
 │ Call                Enter │
 │ WhatsApp                  │
 │ Copy number               │
 └───────────────────────────┘
```
  - Call dials the number clicked. WhatsApp is offered on the main number only. A disabled item says why (do not contact, opted out, phone not ready, a call already in progress).
  - Where browser calling is not available (a country not enabled, or the rep is on a phone), the first item is **"Call from my phone"**: it opens the phone's dialler and then the wrap-up card, so the call is still logged. **[my call]**

### 7.3 Follow-ups and reminders
- A call-back needs a date; a time is optional **[default]**. A future prospect returns on its date.
- Late follow-ups sit at the top of Today.
- For a call-back with a time, the rep gets an in-app reminder 5 minutes before, and a browser notification if a portal tab is open. Notifications carry no lead names ("Call-back in 5 minutes"). **[owner, old CRM rule on notifications]**

## 8. Talking to people
- **Later today** **[owner, Dec 2026]**: on the wrap-up card of a connected call, one click sets a call-back for later today without an exact time: CB, a few hours from now (default 3, a setting). If that falls after the rep's working hours, it becomes the next working morning.

### 8.1 Calling (Exotel in the browser) **[owner, old CRM design of 30 Nov]**

- A rep with calling set up sees a small **phone dock**: Offline, Ready, On call. One browser tab per rep is the phone; other tabs say so. The calling code loads only for those reps, and nothing polls while idle.
- **The server starts every call.** Exotel rings the rep's browser, which answers by itself, then rings the customer. The customer sees the company's Exotel number.
- **Call card**, bottom right, kept while moving between pages: Connecting → Calling → On call with a timer; Mute, Keypad, Hang up. Errors in plain words.
- A person marked do-not-contact, or with no valid number, cannot be called.
- **Every call is recorded** and there is no recording notice to the customer. India's do-not-disturb handling is left to Exotel. **[owner]**
- **Call record:** person, rep, direction, number, result, start, answered, duration, talk time, provider call id, recording. The result comes from Exotel's own record of the call, fetched by the server right after hang-up and again by a background retry; Exotel's status callback is accepted too. It never depends on the rep's tab staying open.
- **Recordings** are copied from Exotel into our Backblaze bucket by a background job and played only from there. Kept for **12 months, then deleted** — a setting. **[my call: please confirm the period]**
- **Setting up a rep for calling** is an Admin screen: create or link the rep's Exotel user, switch their phone device off so only the browser rings.

### 8.2 After each call: the wrap-up card **[owner, old CRM]**

**Not connected** (no answer, busy, declined, failed) — one click:
```
 No answer · Sana Iqbal · attempt 3 of 4
 NR · No response          Comes back to your list on Monday morning.
 [ Save and next ]   Call again   WhatsApp instead   Call back on…
```
Save sets NR (unless already further along), counts the attempt and sets the retry date by the retry rule (§9.1). It sets no follow-up date.

**Connected:**
```
 Call ended · 2 min 14 s · Anita Rao
 CB  MS  DC  NI  FOK  FP  More ▾
 Remark  [ ………………………………………… ]
 Follow up  Tomorrow · 3 days · Next week · Pick date   (time optional)
 [ Book meeting ]  [ Send brochure ]              [ Save and next ]
```
- Save writes a note on the timeline linked to the call, and sets status and follow-up by the rules in §6.2. MS asks for the meeting date and time, or opens Book meeting.
- Until saved, the card shrinks to "1 call to wrap up" and cannot be dismissed. No new call starts while a wrap-up is pending, except "Call again" to the same person.
- If Exotel has not said within about 10 seconds whether the call connected, the card shows both forms with a toggle and the record is corrected later.
- **A call made from the rep's own phone** uses the same card, with the rep choosing connected or not. No recording.

### 8.3 Incoming calls **[owner, old CRM]**
- **Ringing order** **[default, a setting]**: the owner's browser first (about 20 s); then up to three other reps who are Ready, one at a time (15 s each); then the owner's mobile; then it is a missed call. (The old design rang every other rep in turn, which with ten reps takes minutes.)
- A caller who is unknown or unassigned starts at the second step.
- **Not yet proven:** the old CRM never got Exotel to ring a browser for an incoming call. Part 3 starts with a short trial of exactly that. If Exotel cannot do it reliably, incoming calls ring the owner's mobile and are logged as calls made on the phone, and missed ones still reach Inbox.
- The card shows the caller's name, company, status and last note, with Answer and Decline.
- **Missed, known person:** goes to that rep's Inbox as a missed call, cleared by calling back or Done.
- **Missed, unknown number:** creates an unassigned lead "Unknown caller +91…", claimable in Inbox.
- Very short calls that drop during ringing (under 5 s) are ignored.
- The Exotel call flow is set up in Exotel's dashboard from exact written steps, and needs one small keyed endpoint that returns the owner for a number.

### 8.4 WhatsApp (company number) **[owner]**
- The sales team uses **the same number the portal already uses** for sign-in codes and notices. **[owner, 8 Dec]**
- **No limits on sales sends.** A rep can send the intro template to any lead, as in the old CRM. **[owner, 8 Dec, told of the risk: if leads block or report these messages Meta can limit the number, which would also slow clients' WhatsApp codes and notices; sign-in by email keeps working]**
- Sales sends go straight to Meta and do **not** count against the portal's own daily cap on notices, so sales can never use up the room kept for sign-in codes. Meta's own limit for the number still applies; when it is reached the rep sees a plain message. **[my call]**
- The team board shows a warning when Meta lowers the number's quality rating. A warning only; nothing is blocked. **[my call]**
- The design keeps "which number sales sends from" as one setting, so moving sales to its own number later is a setup change. **[my call]**
- A WhatsApp tab on the person shows the thread. Free text can be sent only within 24 hours of the person's last message; otherwise an approved template is required. The tab shows how long the window has left.
- Templates at launch: `intro` and `cgi_call_followup` (already made in the old CRM; they must be approved on this number). The sales lead can add more in settings once Meta approves them. **[default]**
- STOP and similar words opt the person out and block sending.
- **Incoming messages on the shared number** **[my call]**:
  - STOP works as today for the portal, and also opts out a matching sales person.
  - A message from a number that belongs to a **sales person** goes to that person's thread and their rep's Inbox.
  - A message from a number that belongs to a **portal user** is forwarded to the studio as today.
  - A number that is both (an onboarded client) does both.
  - A number that is neither is forwarded to the studio as today; no sales person is created.
- Opening a thread does not mark it handled. Sending, or Done in Inbox, does.

### 8.5 Email (the rep's own mailbox) **[owner]**
- Each rep presses **Connect Google** once and allows the portal to send mail, read replies and manage calendar events on their behalf. Mail then goes from their own address, with their name. **[my call: per-rep consent, not company-wide access to every mailbox]**
- The Email tab on a person shows the conversation with that person and a compose box with templates (name and company filled in).
- **Only mail to or from a known sales person's address is copied into the CRM.** The rest of the rep's mailbox is never stored. **[my call]**
- Replies are picked up by a background check of the rep's mailbox every few minutes, and land in Inbox.
- **Send brochure** on the wrap-up card and person page sends the chosen brochure template with its attachment or link in one click, and records it on the timeline. Status becomes MB only if the rep picks it. **[default: one brochure template at launch; the sales lead adds more]**
- **WhatsApp after the email** **[owner, Dec 2026]**: once Send brochure succeeds, one click sends the WhatsApp follow-up template (`cgi_call_followup`, or the one chosen in settings) to that person, under the usual opt-out, do-not-contact and 24-hour rules, recorded on the timeline.
- An address that bounced, or a person who opted out of email, cannot be emailed.
- If a rep has not connected Google, email and meeting buttons say so and link to the connect page.

### 8.6 Inbox **[owner, old CRM]**
- One place for replies: WhatsApp replies, email replies and missed calls. The row is a person; channels are flags on the row. Oldest waiting first.
- A row stays until the rep replies on that channel, or presses Done (with an 8-second Undo).
- Unassigned rows (unknown callers) need **Claim** before replying; only one rep can claim.
- Reps see their own rows and unassigned ones. The sales lead sees all.
- The count in the navigation updates live through the portal's live-update hub, not by polling. **[my call]**
- Later, AI call notes will attach to the call record and appear as a suggestion on the wrap-up card; the call record has room for a transcript and suggestion. Not built now.

### 8.7 Other countries **[owner: countries not decided]**
- Exotel's public documents say calls abroad are off by default, work to selected countries on some plans, and the number shown is not guaranteed. So at launch **browser calling is switched on for India (+91) only**. Which country codes can be called through which provider is a setting.
- A person abroad still has WhatsApp, email, local time, and "Call from my phone".
- Calling sits behind one adapter (start a call, read a call's result, fetch a recording, give the rep's phone login). A second provider can be added later behind the same adapter without changing screens.
- **Open risk for later:** recording a call without telling the other person is not lawful everywhere. When countries are chosen, recording must be settable per country. Not legal advice; the owner should check before switching on recording for a new country.

### 8.8 Meetings **[owner]**
- **Book meeting** on the wrap-up card and person page: pick date, time, length, and who joins from the team. The tool creates an event with a Google Meet link on **the rep's own calendar**, invites the person and the chosen team members, sets status MS with the meeting date and time, and shows a ready text to copy into WhatsApp.
- Changing or cancelling the meeting from the person page updates the calendar event.
- Meeting time is stored as a real date and time with the rep's time zone, and shown to the rep in their time and beside it in the person's local time. **[my call]**

## 9. For the sales lead

### 9.1 Retry rule **[owner: customisable] [default values]**
- Settings: how many tries (default **5**, was 4 — owner, Dec 2026), how far apart (default **2 working days**), and whether to alternate time of day (default **yes**: a morning try is followed by an afternoon one).
- After an unanswered call the person returns to Today on the retry date.
- A connected call or any status change by the rep resets the count.
- **When tries run out the lead moves once to another rep** **[owner, Dec 2026: "5 tries, then reshuffle"]**: the first time a rep's tries run out with no answer, the lead goes by itself to another rep (never the same one; not away that day; within their country, segment and list limits; fewest open leads first), with tries reset. The timeline says so ("No answer 5 times; moved from Asha to Meera"). A person whose company has other open people stays with their rep (one rep per company, §5) and is parked instead.
- **When the second rep's tries also run out, or no rep qualifies, the lead is parked** **[owner: "Park for her review"]**: it leaves the rep's Today and waits in a **Parked** list. Nothing is sent, and it is not marked Cold. The sales lead reviews the list and can bring leads back (same rep or another, tries reset), or close them, in bulk.

### 9.2 Sharing out fresh leads **[owner: automatic] [default rules]**
- Per rep: daily target, working days, time zone, away dates, and optional limits on which countries, segments or import lists they take. **[default: no limits, equal shares]**
- The sales lead orders the import lists by priority; fresh leads are taken from the highest list first, oldest first.
- A fresh lead at a company that already has an owner goes to that owner, whatever the rules.
- Assigning a fresh person assigns their company and its other people to the same rep.
- The top-up runs as a background job early each working morning in each rep's time zone, and again on demand when a rep's Today is short. It is safe to run twice.
- The sales lead can still assign or move people by hand, singly or in bulk, from People.

### 9.3 Leave and leavers **[default]**
- **Away:** for the chosen dates, a rep gets no fresh leads. Their due follow-ups and timed call-backs can be covered by another rep for those dates in one step; ownership does not change and they return afterwards.
- **Leaver:** hand a rep's whole book to one rep, or split it equally across several, in one step.

### 9.4 Team board

```
 Rep     Called today   Picked up   Meetings (week)   Late follow-ups   Check
 Asha    41 of 50       12%         3                 0                 On track
 Meera   38 of 50       3%          1                 2                 Pick-up far below team
 Kabir   22 of 50       11%         2                 7                 Behind on follow-ups

 ! Meera's pick-up rate has been 3% for three days; the team's is 11% on the same lists.
 ! Fresh leads will run out in about 4 days (310 left).
 ! 46 leads are parked and waiting for review.
```
- Flags **[default thresholds, all settings]**: pick-up rate under half the team's over the last 3 working days with at least 60 dials; more than 5 late follow-ups; fresh leads fewer than 5 working days of team targets.
- Clicking a rep opens their Today as they see it (read-only).

### 9.5 Numbers
- Dials, people called, pick-ups, talk time, meetings booked, discovery calls done, companies onboarded, not-going-ahead with reasons.
- Cut by rep, import list, segment, country and week. Export to CSV.
- Per import list: pick-up rate and meetings per 100 people, so a bad list shows up without moving leads between reps.
- A rep sees their own numbers only.

### 9.6 Sales settings (one page, sales lead and Admin)
Targets and working hours; retry rule; sharing rules and list priority; statuses and the six buttons; reasons for "not going ahead"; email, WhatsApp and brochure templates; board thresholds; recording retention.

## 10. Getting leads in

### 10.1 Copy from Twenty **[owner: copy everything]**
- A one-off copy tool reads a backup of the Twenty database and writes into the CRM. It can be **run again and again**: each record keeps its Twenty id, so a re-run updates instead of duplicating. It is rehearsed on a backup, checked, then run for real at the switch-over.
- **Copied:** people, companies, statuses, all dates, remarks and call notes (as timeline notes with their original dates), meeting details, import list names, data source and category fields, Apollo ids, opt-outs and email blocks, WhatsApp messages, calls and their recordings, call attempt counts, email templates.
- **Not copied:** campaign sends and flows (bulk email is later), Twenty tasks and views, Gmail message copies (the rep's mailbox is the source; threads re-link when the rep connects Google). **[my call]**
- **One owner per person:** a person with several assignees goes to their primary assignee. **[my call]**
- **One owner per company:** the rep who owns the most people at that company; on a tie, the one with the most recent activity. The tool lists every company where reps were split so the sales lead can change the result. **[my call]**
- People with no assignee land in the unassigned pool.
- Numbers that are not valid in international format are kept as text on the person and listed in a report; nothing is dropped silently.
- The tool prints a count report (people, companies, notes, calls, messages copied; skipped with reasons) that must match Twenty's own counts before the switch.

### 10.2 Apollo **[owner: by API; the account has API access and credits]**
- The sales lead picks an Apollo list, gives it a list name, sees a preview with counts, and starts the import. It runs in the background with progress.
- **Repeats** are matched by email, then phone, then Apollo id. A repeat updates empty fields only and is stamped with the new list name.
- A new person at a company that already has an owner goes to that owner.
- **Review queue** for cases the tool should not decide: a match whose status would change, a match by phone with a different name, a row with a bad number. The sales lead merges, creates, or skips each. **[owner, old CRM]**
- A person with **no usable number** is skipped and shown in the preview, with a switch to bring them in as NNF instead. **[my call]**
- **The import never spends Apollo credits by itself.** It brings in what the list already holds. Revealing more numbers is done in Apollo. **[my call]**
- An import can be undone (removes the people it created who have no activity).

### 10.3 Spreadsheets
- CSV or Excel, with the old sheet's 23 column names recognised automatically and a mapping step for others. Same repeat rules, review queue, list name and undo as Apollo.

## 11. From meeting to client **[owner]**

- Path: **MS** meeting scheduled → **DC** discovery call done → **CO** company onboarded, or **not going ahead** with a reason from a short list (budget, timing, went elsewhere, no need, no reply, other) **[default list]**.
- **Mark onboarded** asks for the project name and the client contacts, then:
  1. creates the portal client company, linked to the sales company;
  2. creates a project for it with a draft plan (the portal's existing "draft" state; there is no new state) and a project code made by the portal;
  3. tells Admins and studio Leads: "Sales onboarded Brightleaf. Set up the project."
- **The client is not invited automatically.** The studio invites them when the project is ready to show, using the portal's normal invitation. The contacts' details are pre-filled. **[my call]**
- The company page in the sales area then shows a link to the project, visible to people who can open projects.
- **Closer after a meeting** **[owner, Dec 2026]**: a sales setting names the person who closes deals after a meeting (empty = off). When a lead reaches **DC**, the lead and its company move to that person (one rep per company, §5), who gets the follow-up on their Today. The rep who booked the meeting stays shown on the lead ("Meeting booked by …") and keeps the meeting's credit in the numbers.

## 12. Switch-over **[owner: everyone on one day]**

1. Rehearse the copy on a fresh Twenty backup until the count report is clean.
2. Set up each rep: sales role, Connect Google, Exotel user, a test call.
3. On the day: Twenty is made read-only, the final copy runs, counts are checked, the WhatsApp webhook and Exotel call flow point at the portal, reps start on the portal.
4. Twenty stays up read-only for a few weeks as a safety net, then is switched off by the owner.

There is no period where both tools take changes.

## 13. Data model (outline) **[builder on exact shape]**

All in the portal's database, every row with `studio_id`, forced row-level security by owner for reps.

Sales company · Sales person · Phone number · Status definition · Timeline entry (note, status change, owner change, import, meeting, message, call) · Call · Recording (its own table; the storage crate is reused, the project files table is not) · Sales attachment (brochures, WhatsApp media) · WhatsApp message (shared with the portal's inbound handling) · Sales grant (user, sales role) · Email thread and message (for known people only) · Google connection (per rep, encrypted tokens, scopes, state) · Meeting · Inbox flags per person and channel · Retry state per person (tries, next try) · Rep settings (target, days, time zone, away, limits, calling user) · Sales settings · Template (email, WhatsApp, brochure) · Import job · Import row and review item · Import list (name, priority) · Cover assignment (away dates) · Link from sales company to portal client company.

Existing portal pieces reused: users and studio memberships, roles and capabilities, audit log (owner changes, imports, settings, recording plays, exports), job queue, live-update hub, storage, Meta and email adapters, notifications.

### 13.1 What has to change in the portal as built

Found by the reviewer in the code. These are facts for the build plans, not choices.

- **Roles.** A membership holds one studio role and the built-in role keys are a fixed list guarded by a migration. Sales roles need their own grant table and their own built-in keys; sales capabilities are studio-wide ones.
- **Row-level security.** Policies today know the user and the projects they can see. "A rep sees their own, the sales lead sees all" needs a new database helper that reads the sales grant.
- **Job queue.** Job kinds are a fixed list of media jobs, claimed by a database role with media-only rights. Sales jobs need new kinds, a new pool, and rights for the API's role.
- **Live hub.** It sends hints by project, by schedule access, or to one person, over a fixed topic list. Sales needs new topics and a "sales lead sees all" audience. A long database transaction delays hints for every portal user, so imports must commit in small batches.
- **WhatsApp coming in.** The webhook is handled in the API. Today it matches portal users only, drops more than 20 replies an hour from one number, and turns pictures and documents into a line of text. Sales threads need matching on sales people, no such drop for them, and media stored as attachments.
- **WhatsApp going out.** The adapter sends templates only. Free-text sending inside the 24-hour window is new.
- **Email.** The adapter is Amazon SES only. Sending and reading through a rep's Google mailbox is a new adapter. Google sign-in asks only for identity today, so mail and calendar access is a separate consent step.
- **Files.** The project files table needs a project and allows only review, final and brief files. Recordings and sales attachments get their own tables.
- **Exotel callbacks are not signed.** Each uses a secret key in the address, compared safely, and the server re-reads the call from Exotel before trusting it. The owner-lookup endpoint for incoming calls is keyed the same way.
- **Proven in the old CRM and carried over:** the server starts the call; the browser answers its own leg within 45 s of pressing Call; one tab is the phone; the rep's phone login is read from Exotel when needed and never stored; the rep's mobile device is switched off at Exotel; the call result comes from Exotel's call record.

## 14. Speed and size

- Today opens in under 1 second; moving to the next person under 300 ms (it is loaded ahead). Search over people answers in under 300 ms at 100,000 people.
- Sized for 10 reps, 500 calls a day, 100,000 people, 150,000 calls a year.
- Lists are paged and filtered on the server. No screen polls on a timer; counts and Inbox update through the live hub.
- No new container. The background work (top-up, retries, recording copy, mailbox check, imports) runs in the sales pool inside the API (§3). Imports are processed in small batches.
- Recordings are small (about 1 MB per connected call) and live in Backblaze, not on the server's disk.

## 15. What the owner must provide (setup, not design)

| Needed | For |
|---|---|
| Exotel API details and the Exotel number, entered into `deploy/.env` by the owner | Calling |
| The Google Cloud project set to "Internal" for the company's Google Workspace, with Gmail and Calendar access added | Email and meetings |
| Confirmation that all reps' company emails are in that same Google Workspace | Email and meetings |
| Apollo API key, entered by the owner | Apollo import |
| A fresh backup of the Twenty database (read-only use) | The copy |
| Read access to Twenty's file storage (its storage bucket or the server's storage folder) | Copying recordings and attachments, which are not in the database |
| `intro` and `cgi_call_followup` approved on the WhatsApp number | WhatsApp |
| The list of reps, their emails, time zones and who is the sales lead | Roles and setup |

## 16. Build parts

One build plan per part. Part 1 comes first; parts 2–7 can then be built side by side; part 8 is last.

1. **Core:** roles and permissions, companies, people, phone numbers, statuses, timeline and notes, People and Companies lists with search, person page, manual "Call from my phone" logging, sales settings shell.
2. **The day:** Today, retry rule, parked list, sharing out fresh leads, leave and leaver cover, reminders.
3. **Calling:** phone dock, phone-number menu, call card, wrap-up, call records, recordings, incoming calls, calling setup screen.
4. **Messages:** WhatsApp threads and templates on the shared number, Connect Google, email threads and templates, brochure, Inbox.
5. **Meetings and onboarding:** Book meeting with Meet, the MS → DC → CO path, reasons, onboarding into a portal client and project.
6. **Imports:** spreadsheet import, Apollo import, review queue, undo, and the copy tool from Twenty with its rehearsal.
7. **Board and numbers:** team board, flags, numbers page, CSV export.
8. **Switch-over:** rep setup, final copy, webhook and call-flow move, checks, Twenty read-only.

## 17. Left to the builder

- Table and column shapes, indexes, capability names, API routes, component structure.
- How the calling SDK is loaded and how one tab is chosen as the phone (the old CRM used Web Locks).
- The exact Exotel calls for starting a call, reading its result and fetching the recording, proven against a stand-in first.
- How the mailbox check reads only relevant messages, and how often it runs.
- Retry and back-off for every background job.
- The wording of error messages and empty states, in the portal's plain style.
- The order of work inside each part.

## 18. Calls for the owner to check

1. Recordings kept 12 months, then deleted (§8.1).
2. The client is not invited automatically at onboarding (§11).
3. Imports never spend Apollo credits by themselves (§10.2).
4. People without a usable number are skipped by default (§10.2).
5. Company owner at the copy: the rep with the most people there (§10.1).
6. On the shared WhatsApp number, a message from an unknown number is not turned into a lead (§8.4).
7. A rep is never shown that another rep's record exists, only that "the sales team already has this company" (§5).
8. Sales-only users see nothing of the studio side (§5).
9. "IN" is kept for old records but no longer set automatically (§6.2).
10. Incoming calls ring the owner, then up to three other reps in turn, then the owner's mobile (§8.3).
11. Sales WhatsApp does not count against the portal's daily cap on notices, and a drop in the number's rating shows as a warning only (§8.4).
12. A sales role is given separately from a studio role, so one person can hold both (§5).
