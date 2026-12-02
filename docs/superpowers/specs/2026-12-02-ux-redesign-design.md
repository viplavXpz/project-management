# Xperienz portal: redesign (draft for the owner's approval, 2 Dec 2026)

Inputs: `client.md`, `lead.md`, `artist-admin.md`, `system.md`, `research.md`, `owner-answers.md` (binding). Where this document is silent, the reviewers' detail stands; where they conflict, this document decides.

## 1. Why
Clients and the studio team must find this easier than WhatsApp plus a spreadsheet. Goal: clutter-free, intuitive, low resistance to adopt, for both sides.
**Success:** a first-time client comments on a picture within 1 minute of opening the link; a Lead sees what needs them without opening a project; recording a client's WhatsApp answer takes about 4 clicks; an artist uploads a new version in about 3.
**Anti-goals:** hiding what someone needs daily; a second product for phones; losing any safeguard or record.

## 2. Approaches considered
1. **Tidy the existing pages** (fold sections, smaller buttons). Cheapest; still organised by kind of record, no answer to "what now?". Rejected.
2. **Project in seven tabs** (the first mockup). Tidy, but splits one milestone over four tabs and hides the last tabs on a phone. Rejected after review.
3. **Things to do, milestones, review room** (chosen). Home is a list of things to do. A project is one short page whose spine is its milestones. Reviewing happens in one full-height room. Editing opens a side panel.

## 3. Rules of the new interface
1. Every screen answers one question; the first line is the answer.
2. One main (orange) button per view; orange is used for nothing else. Links, focus, selection and logo are white/grey.
3. Read first. Text at rest; click it to edit. No permanently open forms.
4. A fact appears once per screen.
5. Rare actions live in "⋯". Nothing needed daily does.
6. Reversible things act at once with Undo (8 s). Confirm only what the client will be told, what cannot be undone, or access ending. Confirming a plan is one tap (owner).
7. Names, not roles: "Riya sends your comments".
8. Sentences only for consequences people cannot see. No instructions about the interface.
9. 44 px targets; 16 px text on phones; everything works by keyboard.
10. Dark neutral only in this pass; tokens, type scale and the 14 components of `system.md` 3.3 and 3.5. System font (no web font: timecodes need tabular figures, and it costs nothing to load).

## 4. Navigation
- Studio Lead/Admin: **Home, Schedule, My work** (only when they have work); bell; initials menu (Settings, Admin, Sign out). Artist/Freelancer: **My work** (landing), Projects. Client: no menu, only bell and initials; one project opens directly.
- Admin: People (with Roles), Clients, Studio calendar, Health (jobs, messages, system, backups), Audit.
- Phone: one 48-56 px header row.
- Old addresses (/versions, /feedback, /delivery, /brief, /history, /n/...) keep landing on the right thing.

## 5. Screens
### Studio home
Three groups. **Needs you**: one row per thing with its button (Assign 9 comments; Share Version 3; Answer extra round; Send the plan; Record the delay / ask for a new date; Fix double-booking; Riya signed in? copy message). **Waiting on clients**: what, due when, how late, "Client said…". **Running**: next date; trouble with its reason. Search box. No pills, stage dots, board, code. The digest email uses the same list.

### New project
Client (empty, type to find or add), project name, delivery date, client person's name, email or WhatsApp. One line "Last used template, 3 rounds, anyone at the client can send. Change". Drop area for the brief. Create opens the plan with dates spread backwards from delivery over working days, in one table, saved once. "Send plan" below it also sends the invitation. Code is generated and hidden.

### Project (studio)
Header: name, client, delivery, health **with its reason**, avatars (open People), "Client said…", "⋯" (details, watermark, 4K, client delay, archive).
**Now**: at most three lines, each with its action ("Copy message" for a WhatsApp nudge).
**Milestones**: one line each (name, dates, state, person); the active one is open with its version, comments and "Add files". Finished ones fold. Clicking date/person edits in place; clicking the name opens the side panel (name, dates, people, tasks, kind, ask for a new date when agreed).
Footer links: Note to the client, Files, History.

### Client said… (one sheet everywhere: home rows, project, review, phone)
What did they say? (only what is possible now) → for changes: paste box, one comment per line, editable list, "whole version" or a chosen item → how (call, meeting, email, WhatsApp, other; never preselected) → today/Change → prefilled editable note → Record. May record a plan confirmation and a date answer together, in the right order.

### Review room (both sides)
Laptop: picture fills the height, comments 360 px beside it, one action bar at the foot of the comments. Phone: 48 px top line, picture pinned edge to edge, comments scroll under it, one bar of at most 72 px.
- Tap = comment. Image: point; drag on laptop = rectangle. Video: tap while playing pauses, tap while paused places; play has its own button. 3D: tap pins, drag turns. "General comment" for the rest.
- Thumbnails with a "This one's final" tick when there are 2 or more.
- Unsent comments: "Not sent yet (3)". No "draft". Edit by clicking own text. "Disagree" flags a colleague's.
- **Client bar by state:** comments waiting → "Send 3 comments" (says who wrote them: "2 by Dev, 1 by you", and "Uses round 1 of 3"); nothing waiting → "Approve"; after send → "Sent to the studio, 9 comments. Lena's team is on it." + quiet "Add something?" which joins the same round until the studio starts, then says it uses a round; approved → "Approved by you, 2 Dec. By mistake? Email Lena"; reviewer → "I'm done, tell Riya" plus Send when the project lets any member send (default).
- **Second review:** one change at a time on the phone ("Change 1 of 8", hold for Before, "Looks good" / "Not yet" with equal weight); list beside the picture on a laptop. "All 8 look good, approve".
- **Studio bar by state:** not shared → "Share with client" (warns when no file changed); with client → "Client said…"; feedback in → "Give all to Arjun"; comments assigned per row; all done → "New version".
- Old version: a strip on the picture "Earlier version. Go to version 2".

### Client home and project
Home only with two or more projects: things for you, then projects. Project: name and delivery; "Your turn: …" with one button; "Next from us: …"; contact with Email. One timeline, one row per step with its agreed date, state and version. Links: Files, People, History. Files ready → Download on top. Clients see "Late" with a sentence, never "At risk".
Plan: dates and consequence beside "Confirm these dates" (one tap). A date change then appears in the same place; note only after "No".

### Invitation, sign-in, messages
Message names inviter, project, thing, date; links to the thing. Sign-in: one field, channel from what was typed; staff Google as a quiet link. Code submits itself. Add colleague: default "Can comment"; tick "Can also approve".

### My work (artists)
**From the client** first: the comment in full, readable frame, status strip; "Done" = "Done, waiting for the next version" (owner; the client sees it fixed when shared). Then work by date. "Upload" on every card: chooser first, item names proposed neutrally ("Item 1", or the replaced item's name; never the raw file name), then "Which comments does this fix?" pre-ticked. Moved dates shown on the card.

### Files, History, Schedule, Settings, Notifications, Admin
As in the reviewers' route tables: Files = brief + final files; History = one dated list, export in "⋯"; Schedule = tray above the rows, click a red clash to pick someone free, one unlabelled control row removed; Settings = email/WhatsApp switches with "Choose topics"; Notifications = plain list; Admin = list rows with "⋯", Health = one line "All fine" or what is wrong.

## 6. Server work this needs (kept behind tests and the usual RLS rules)
Studio needs-you list; late comments join the open round until work starts; plain "done" state for fixes not visible to the client; combined recording; pasted lines as logged comments with a whole-version anchor; templates storing lengths; generated code; change company before anything is shared; richer invitations (new WhatsApp templates, so do this before submitting to Meta); "I'm done" notice; undo-friendly 30 s hold on assignment messages; editing invitations to show who is invited.

## 7. Order of work
0. Tokens, accent rule, the 14 components (every page improves). 1. Review room. 2. Client home, project, sign-in, messages. 3. Client said…, studio home. 4. Project page, new project, upload. 5. My work, schedule. 6. Settings, notifications, admin. Each step: server + screen + Playwright + axe, old specs updated on purpose.

## 8. My calls (tell me if you disagree)
Dark only for now. System font. Archived/Undo as above. Freelancers see their end date and a notice 3 days before. Leads do not see Health (Admins only). Deactivate acts at once with Undo, except when it leaves a project without a decider. "Step" is the client's word for a milestone. "Agreed on a call, added by the studio" replaces "on your behalf", always with who, how and when.
