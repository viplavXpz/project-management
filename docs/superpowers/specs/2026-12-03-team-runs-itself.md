# Plan after the showcase (DRAFT, 3 Dec 2026): nothing is built until the owner approves

## Owner's goals (binding, from the meeting notes and the reply of 3 Dec)
1. Clients slack off and ignore deadlines: give them real urgency.
2. The team runs itself; no unnecessary work for the Lead.
3. Feedback goes to the assigned artist by itself; an artist without time passes it on, at once, no approval.
4. Peer QC by another artist. "Share with others to review" means this QC, nothing else. QC is optional for now.
5. Sharing with the client: a switch per project.
6. Clients see the warning that being late may move their delivery.
7. Download tracking / 30 days: FUTURE feature, not now (downloads of finals are already recorded).

## Step 1. Urgency for the client (no permission changes)
- "Your turn" card, review room and client home: a bar that fills over the working days from the day it was shared to the deadline, with one line: "Day 3 of 5, 2 days left" / "Last day, by 18:00 IST" / "2 days late".
- Calm until half, amber on the last working day, red when late. The words always say it too, not only the colour.
- Late: "Your delivery of Tue 22 Dec may move by 2 days." Computed from the working days late, shown only when an agreed delivery date exists. Nothing moves by itself.
- Same line in the reminders. Today: 1 working day before, on the day, then every 2 working days, at most 3.
- Studio sees the same numbers.

## Step 2. Feedback assigns itself
- On send, on "Client said…" and on an accepted extra round, each comment goes to: the person who uploaded the file it is on, if still on the project; else the milestone's only artist; else stays for the Lead.
- **Conflict found:** a late client comment joins the same round "until the studio starts or assigns". With automatic assignment every round would count as assigned at once, and that rule would stop working. Fix: an automatic assignment does not count as starting; "In progress", "Done", a hand-over, a manual assignment or a new version does.
- Disputed comments are not assigned automatically.
- **Pass on:** from My work or the room, one comment or the whole round, to a colleague, with an optional reason. At once. Told: the new person (message) and the Lead (in-app only). The old holder gets nothing. Everybody sees who has it; history in the audit.
- Owner (3 Dec): the picker lists EVERY active studio person, on the project or not. Free people (from the schedule) come first under "Suggested"; everybody else below, with "busy 3 of 5 days".
- Someone not on the project gets access through the hand-over, as assigning does today, and loses it when their last work there ends.
- OPEN: may a freelancer pass work to someone outside the project? Proposal: no, only to people already on it.
- Nobody free or the holder is on leave: the Lead gets one row on Home.

## Step 3. Peer QC
- On a draft: **Send for QC**, pick a colleague (default: last one used on this project). Owner (3 Dec): any active studio person, on the project or not, except the uploader; free people suggested first. Someone not on the project gets access for the QC only, and it ends with Passed, Needs work or a withdrawn request. OPEN: freelancers as checkers? Proposal: yes, only if already on the project.
- They get a My work row and a message. They check in the same review room; QC comments are studio-only and never reach a client, a round or a client number.
- **Passed** or **Needs work** (with at least one comment). "Needs work" returns it to the uploader's list.
- The draft says "QC passed by Meera, Thu 3 Dec". A new or replaced file resets it.
- Project setting **QC: optional (default) / required**. When required, sharing without it is refused for everybody except a Lead with a typed reason (audited).

## Step 4. Sharing by artists (switch)
- Project setting **Who shares with the client: the artist (default) / the Lead**. Whether a check comes first is the separate QC setting (optional / required).
- The client never sees the artist's name: the notice comes "from the studio".
- Only `review` versions. Final files stay with the Lead. Undo within 5 minutes while the client has not opened it, then "Take back" by a Lead.
- Server: not a new role capability but a per-project grant checked in the share rule, so a role edit cannot widen it by accident. Same checks as today (files ready, unfinished uploads, warnings).
- Lead gets an in-app line; nothing to do.

## How it is built
Order 1 → 2 → 3 → 4; each step is shippable. Migrations from 0048. Test first; race tests for hand-over against start, pass against QC, share against QC reset; leak tests that no client response, email, WhatsApp or live event holds QC data, artist names or hand-overs. Screens drawn and approved before building. Existing safeguards and permissions stay. New WhatsApp templates (hand-over, QC request) go into the list BEFORE the Meta submission.
Branch: from `ux-redesign`, not main, until the owner has merged the redesign.

## Owner's answers, 3 Dec (second round)
- Late comments: automatic assignment does not close the round (approved).
- Freelancers: may be picked, and may pass on, only within projects they are already on; full-time staff for anything (approved).
- QC off + artists may share: allowed without a check, quiet note to the Lead, 5 minutes to undo (approved).
- After QC passes: **the artist shares with the client directly, by default** (confirmed 3 Dec). The project switch can give it to the Lead.

## Mockups (3 Dec), waiting for the owner's approval
- Steps 1 and 2: `mock-urgency-passon.html`. Steps 3 and 4: `mock-qc-sharing.html`.
- PROPOSED in the step 4 mockup, not yet approved: the version and its message reach the client 5 minutes after an ARTIST or Lead shares, so Undo leaves no trace. (The earlier draft said: undo while the client has not opened it.)
- PROPOSED: when QC is optional, an artist may share even after "Needs work" ("Share anyway"); the Lead's note says "without QC".
- OPEN: late reminders to the client's other decision makers from one day late; may freelancers share with a client.

## Approved by the owner, 3 Dec (third round)
- "Yes, all four": steps 1 to 4 are right as drawn in both mockups. That includes the 5 minute hold and "Share anyway", which are drawn.
- NOT explicitly answered: freelancers sharing with a client (recommended no); late reminders to the client's other decision makers (recommended yes, drawn as "if you agree"). Confirm with the build plan.
- Next: build plan, shown to the owner BEFORE any code.
- Build plan draft: `build-plan-team-runs-itself.md` (3 Dec). Waiting for approval; open: D8 (guest access is for the whole project) and D12 (freelancers do not share). Reminders already reach all client decision makers: nothing to build.

## 3 Dec, go-ahead
Owner: "Yes to all, build". Accepted: D8 whole-project guest access, D12 freelancers do not share, all rules of the Decisions table, separate agents with a fresh reviewer. No merge into main and no push of the branch without the owner.
- Freelancers and clients (after the reviews): a freelancer hands nothing to a client, finals included, whatever their role holds; taking back (unshare, withdraw) stays with `version.share`. The freelancer mark is read as it is now, not as it was when the work was made: work somebody made as a freelancer follows the normal rule once they are full-time, and the other way round. A guest shares only what they made.
