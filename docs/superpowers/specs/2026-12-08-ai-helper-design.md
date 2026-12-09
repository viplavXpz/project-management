# AI helper for the studio — design

Date: 8 Dec 2026. Status: **for the owner's approval.** Checked by a reviewer against the portal's code on 8 Dec; its findings are folded in (§5.2, §5.3, §5.5). Nothing is built.

Tags: **[owner]** decided by the owner · **[my call]** a choice the designer made, for the owner to check · **[builder]** left to whoever builds it.

## 1. Intent and why

The studio team finds the portal confusing and the setup work tedious. Leads and admins repeat the same steps for every project after the new-project form (dates per milestone, assigning artists, inviting the client, sending the plan). Artists and newer team members often don't know where something is done.

We add a helper to every studio page with two jobs:
1. **Do the tedious work.** You say what you want in plain words. The helper proposes the exact changes, and nothing happens until you press Confirm. **[owner: approach A]**
2. **Show where things are.** For "how do I…" questions it walks you through the real screen, with numbered steps and a highlight and arrow drawn over the actual button. **[owner]**

**Success looks like:** a Lead sets up a new project end to end in one short conversation; nobody has to ask a colleague where a button is; nothing ever changes without a person confirming it.

## 2. Goals, non-goals, anti-goals

### Goals
1. A chat panel on every studio page for artists, Leads and admins.
2. The helper proposes changes as a **confirm card**. One press applies them through the portal's normal rules and permissions.
3. **Guided walk-throughs** that draw on the real UI, started from the chat ("Show me") or from a Help menu without using AI.
4. The helper knows where you are (the page, the project) and what you're allowed to do.

### Non-goals (for now)
- Clients never see the helper. **[owner: artists and admins]**
- No changes without a confirm card, even small ones.
- The helper never reads media files (videos, images, 3D) or briefs' contents.
- No voice, no memory of past conversations across days.
- It doesn't write messages to clients by itself. It can prepare an invite or send the plan only through a confirm card that says plainly "This notifies the client".

### Anti-goals (a failure even if it works)
- Anything changes without a person pressing Confirm.
- The helper does something the person couldn't do themselves.
- It shows one project's data to someone not on that project.
- Pages get slower, or the server needs more than it has.
- A walk-through points at the wrong button.

## 3. Constraints

- **AI provider: Google Gemini**, with the owner's key. **[owner]** The key lives in `deploy/.env` as `GEMINI_API_KEY` and only the API server uses it. The browser never sees it.
- **The key must be on a paid Gemini plan.** On the free tier, Google may use what is sent (project and client names) to improve its models. **[my call: required before switching the helper on]**
- **Model:** a current Gemini Flash model by default (fast and cheap), set by `GEMINI_MODEL` so it can change without a release. **[my call]**
- **Server:** 2 vCPU, 8 GB, no new container. The helper is a few routes in the existing API that call Gemini over HTTPS. Waiting on Gemini uses no CPU.
- **Permissions:** every read and every action runs as the signed-in person, through the same capability checks (`can()`) and row-level security as the normal pages.
- **Look:** the portal's UI kit and wording style.

## 4. Approaches considered

- **A. Chat that proposes, you confirm (chosen by the owner).** The model picks from a fixed list of portal actions; the person confirms a card; the server applies it with the person's own permissions.
- B. No AI: a setup wizard and walk-throughs only. Cheapest and most reliable, but nobody can just say what they want.
- C. An AI that reads the screen and clicks for you. Flexible, but it breaks when screens change and is hard to stop doing the wrong thing.

## 5. How it works

### 5.1 The panel

```
 ┌ Helper ───────────────────────────── ✕ ┐
 │ You're on Alpha · Overview              │
 │                                          │
 │ You: set up Alpha — Asha on modelling,   │
 │      invite riya@kestrel.example, send    │
 │      the plan                              │
 │                                          │
 │ ┌ Ready to apply (4 changes) ──────────┐ │
 │ │ 1 Modelling: Asha                     │ │
 │ │ 2 Dates: Modelling 1–8 Mar, Layout   │ │
 │ │   review 9–14 Mar, Final delivery     │ │
 │ │   15–20 Mar (from the delivery date) │ │
 │ │ 3 Invite riya@kestrel.example as      │ │
 │ │   client lead          ⚠ emails her   │ │
 │ │ 4 Send the plan      ⚠ notifies client│ │
 │ │ [ Confirm all ]  Edit  Cancel         │ │
 │ └───────────────────────────────────────┘ │
 │ [ Ask or tell me what to do…        ] ➤ │
 └──────────────────────────────────────────┘
```

- An **"Ask"** button in the top bar opens the panel on the right (a bottom sheet on phones). It stays open while moving between pages. Keyboard: `/` opens it.
- The panel's first line says where you are, so you can tell what "this project" means.
- **Confirm card:** one line per change, in plain words. Lines that notify a client carry a warning mark. Every line can be unticked. Buttons:
  - **Confirm all** applies the ticked changes.
  - **Edit** opens the normal form, filled in.
  - **Cancel** drops the card.
- After Confirm, each line shows done or failed, with the portal's normal error sentence. Nothing is half-applied silently.
- The conversation lives only in the open tab and is gone on sign-out. **[my call]**

### 5.2 What the helper can do (v1)

The model can call only these. Read actions run straight away. Change actions only ever produce a confirm card.

| Kind | Action | Uses (existing route) |
|---|---|---|
| Read | Projects I can see, with health | `GET /api/projects` |
| Read | One project: milestones, dates, people, plan state, versions | project, milestones and plan reads |
| Read | My work | `GET /api/me/work` |
| Read | Who is booked between two dates (only for people who may see the whole schedule) | `GET /api/schedule` |
| Read | Find a walk-through for a question | guide catalogue (5.4) |
| Change | Create a project (client, name, delivery date, template, contact). This one route already spreads the milestones back from the delivery date and adds the contact, so a new project is one line on the card | `POST /api/projects` |
| Change | Set milestone dates, spread back from the delivery date over working days, or as given | milestone update and schedule change |
| Change | Put people on milestones or tasks | `PUT …/milestones/{mid}/assignees`, assignments |
| Change | Invite a client person to a project | `POST /api/projects/{id}/invitations` |
| Change | Send the plan to the client | `POST /api/projects/{id}/plan/send` |
| Change | Assign client comments to artists | `PUT …/comments/{cid}/assignee`, `POST …/comments/assign` |
| Change | Move a milestone's dates | schedule change (the same consent and client-date rules) |
| Change | Set the status of my own work (artists) | `PUT /api/me/work/tasks/{tid}/status`, `…/milestones/{mid}/status` |

- **How a confirmed line is applied [my call]:** the server runs the **real route in-process**, as the signed-in person, through the same router and middleware as a click in the page. Rate limits, capability checks, audit entries, "ask first" answers and messages sent after the commit then all behave exactly as they do in the UI. No handler's rules are copied, and no handler has to be pulled apart.
- **Lines run in order. A failed line stops the ones after it**, which are marked "Not applied". A line may use what an earlier line made (the new project's id). **[my call]**
- **"Ask first" answers** become a question on that card line, with the same choices the page offers. Examples: someone would lose access to the project; a client date is in the way. Choosing one continues the card.
  - Recording a client's decision made outside the portal is not done by the helper in v1. That line offers "Open the record form" instead. **[my call]**
- **Warning marks** come from what the route will really do. Examples: "emails Riya" only when an invite is sent now; "the client is notified" when the plan is sent; "this takes the plan back from the client" when a change would withdraw a sent plan.
- When an action is refused (for example, a client date is in the way), the card line says why in the portal's words. The helper offers the next step, for example "Ask the client" or "Record their agreement".
- Adding more actions later means adding one entry to this list, with its confirm-card wording.

### 5.3 Safety

- **Confirm is server-side.** The model's proposal becomes a stored, signed card: actions, arguments, and who it is for. Confirm sends only the card id and the ticked lines. The server re-checks every permission at that moment, so the model can never change anything directly.
- Each card can be applied only once (idempotency key), and expires after 30 minutes.
- Every applied line is written to the audit log as normal, marked "via the helper". This needs one new column on the audit table, set for the request the card runs. **[builder: how the flag reaches the db layer, for example a transaction setting]**
- **What is sent to Gemini:**
  - the person's first name, role and rights;
  - the current page and project, sent as a labelled page-data block in the conversation, never inside the model's instructions;
  - the results of read actions the model asked for.
  Never sent: files, media, passwords, or anything from projects the person can't see.
- **Client comments and client contact details may be sent** when a job needs them, such as assigning comments or inviting a client. **[owner, 8 Dec]** This is why the paid Gemini plan is required.
- **Limits:** 100 messages per person per day, and a monthly cap for the studio counted in Gemini tokens. The cap is shown on the settings screen as an approximate amount of money, using the model's price. Admins get a notice at 80%. At the cap the panel says so and the walk-throughs still work. These settings, and the on/off switch, get their own small table and a section on Admin > System. **[my call: numbers to be tuned]**
- The helper is off in a **preview session** (Admin viewing as someone else), as every change is there. **[my call]**
- The model's instructions forbid acting on text found inside project data (names, notes, comments). Tool results are passed to it as data, not instructions.

### 5.4 Walk-throughs drawn on the screen

```
   ┌──────────────── dimmed page ─────────────────┐
   │                                               │
   │        ┌────────────┐                        │
   │        │ Add files  │ ◀── highlighted, clear │
   │        └────────────┘                        │
   │            ▲                                  │
   │   ┌────────┴──────────────────────┐          │
   │   │ 2 of 4                         │          │
   │   │ Press Add files on the         │          │
   │   │ milestone and pick your video. │          │
   │   │ [Back]              [Next]     │          │
   │   └────────────────────────────────┘          │
   └───────────────────────────────────────────────┘
```

- A walk-through is a short list of steps written in code. Each step has:
  - the page it is on;
  - the element it points at (a `data-guide="…"` mark on the real button);
  - one or two sentences;
  - optionally, "wait until this is done".
- The overlay dims the page, cuts a clear window around the target, and draws a numbered note with an arrow. It has Back, Next and Done, and Escape ends it. It moves to the next page by itself when a step says so. It scrolls the target into view.
- **No AI is needed to run one.** The chat picks a walk-through by id from the catalogue; a **Help** menu in the account menu lists them all too.
- The walk-throughs are listed in the existing Help area (`/help`) next to its articles, and in the account menu under Help.
- If a target is missing (no permission, or the screen changed), the note says "This isn't on your screen. You may not have access to it" instead of pointing at nothing. A browser test runs every walk-through on every release so a renamed button is caught. **[my call]**
- **First set (v1):**
  1. Add files for client review
  2. Share a version with the client
  3. Send the plan
  4. Invite a client person
  5. Put artists on milestones
  6. Record a client's decision made outside the portal
  7. Move a milestone's dates
  8. Artist: upload a new version that fixes comments
  9. Artist: mark a fix done
  10. Find a project's final files

### 5.5 Who can use it

- A new capability `assistant.use` ("Use the AI helper"), studio-only and studio-wide. **[my call]**
  - On for the built-in Lead and Artist roles, including in existing studios (a migration tops them up).
  - Admin holds every capability, so admins always have it; the admin switch is how to turn it off for everyone.
  - Changeable for other roles in Roles.
  - **Anyone marked as a freelancer is refused, whatever their role**, because of the data the helper sends out (being a freelancer is a mark on the person, not a role).
- An admin switch turns the whole helper off. Walk-throughs stay available to everyone without it.

## 6. Phasing

1. **Walk-throughs first.** Overlay, the `data-guide` marks, the first 10 walk-throughs and the Help menu. No AI. Useful the same day and lowest risk.
2. **The chat that answers and points.** Gemini adapter, panel, read actions, choosing walk-throughs, limits and settings.
3. **Actions with confirm cards.** The change actions of 5.2 with stored cards, re-checks, audit and per-line results.

Each phase is a separate plan and can ship alone.

## 7. Testing

- A fake Gemini adapter in all tests. No test calls Google.
- Scripted conversation tests: given the model's tool calls, the cards and results are exactly right. A card for something the person can't do is refused at Confirm even if the model proposed it.
- A browser test opens every walk-through on a seeded project, at laptop and phone width, and fails if a step's target is missing.

## 8. Left to the builder

- Panel component structure, streaming of replies, and how page context is gathered.
- The Gemini call shape (function calling), retries and timeouts (30 s).
- The model instructions, in the portal's plain style.
- Overlay drawing details (the cut-out, arrow placement, motion that respects reduced-motion settings).

## 9. Calls for the owner to check

1. The Gemini key must be on a paid plan before the helper is switched on.
2. Conversations are not kept after the tab closes.
3. Freelancers never get the helper, whatever their role.
4. Limits: 100 messages per person per day and a monthly budget cap.
5. Walk-throughs are built first, without AI, then the chat, then actions.
6. A confirmed card runs the real portal routes, in order, and stops at the first failure.
