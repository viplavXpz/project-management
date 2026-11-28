# Xperienz studio portal — design

Date: 28 November 2026 · Status: approved 28 November 2026 · Working name only (no product name chosen yet)

Related: [tech stack research](../../../reports/CGI%20review%20platform%20tech%20stack.md) · mockups in `.superpowers/brainstorm/` (visual-style, review-layout, studio-projects, artist-schedule-v2, my-work, viewer-3d, client-home)

Marking used in this document: **[decided]** = agreed with the product owner in conversation. **[builder's call]** = proposed by Claude, open to the builder or to correction. Anything unmarked follows directly from a decided point.

---

## 1. Intent and why

Xperienz is a CGI studio that produces 3D product videos, ads, still renders and 3D models for brand clients. Today client feedback arrives scattered over WhatsApp, email and calls; the 3D team lead tracks who is working on what in their head or ad hoc; and clients keep messaging "any update?" because they cannot see progress.

A reference system ("Pipeline by Xperienz", folders `cgi-project-management*`) was written by a non-technical manager. It is used **only as a source of ideas**. Its scope, product decisions and technical decisions are not binding; this design replaces them. **[decided]**

The new system is a production-grade web app that does three jobs well **[decided]**:

1. **Client feedback** — clients review videos, stills and 3D models and leave feedback pinned to exact frames, regions and surface points, sent to the studio in clean, counted rounds.
2. **Who's working on what** — the 3D lead plans and sees artist workload on a schedule, and every artist has a clear list of what to do next.
3. **Client progress** — clients see on their own where their project is, what's next and whether anything waits on them, so they stop chasing the studio.

The whole system will be built by AI. Development time and complexity are **not** constraints; runtime performance, correctness and ease of use for clients and staff are what matter. **[decided]**

## 2. Goals, non-goals, anti-goals

### Goals
- A client can tap a WhatsApp link on their phone and be giving frame-accurate feedback within seconds, with no training.
- Feedback reaches artists as an unambiguous list tied to the exact frame/region/point, and every fix is traceable to the version that addressed it.
- Revision rounds are counted honestly, with a soft limit the studio controls.
- The 3D lead sees double-booking before it happens and can re-plan in one place.
- Client-agreed dates never change without the client's recorded approval.
- Clients answer "where is it, what's next, is it waiting on me?" from one screen.
- A permissions model that keeps every client's unreleased products confidential and expands cleanly to future roles and data (money, sales).

### Non-goals for the first release **[decided]**
- Money: quotes, invoices, payments, TDS, currencies, revenue reporting, payment-locked final files.
- Sales handoff and lead/deal tracking.
- In-app chat or messaging threads with clients **and** inside the studio. Conversations stay on WhatsApp and email.
- Freehand drawing on frames (point and rectangle only).
- Automatic conversion of FBX/OBJ/.blend to GLB.

These are wanted later (money and sales handoff explicitly), so the design must leave room for them (see §11).

### Anti-goals (would make this a failure even if it technically works)
- Clients avoid it because it is confusing, slow on phones or asks them to learn many rules.
- Any client sees another client's project, internal files, internal versions or artist names.
- The studio acts on half-finished client feedback.
- A date the client agreed to moves without their approval.
- Any WhatsApp link, when forwarded, lets someone in who was not invited.

## 3. Users and roles

### People **[decided]**
- **Co-founder** — Admin. Talks to clients, also sets up projects.
- **3D team lead** — creates and sets up projects, plans milestones and tasks, assigns artists, shares versions with clients, owns the schedule.
- **Artists** — modelers, look-dev, animators, lighting, compositors. Some are freelancers with an access end date.
- **Client side** — several people per brand give feedback. Sometimes one has the final say, sometimes not.

### Permission model **[decided]**
- **Capabilities** are small named actions (e.g. `project.create`, `version.share`, `feedback.send`, `schedule.view_all`). Code only ever asks `can(user, capability, project?)`; it never checks role names.
- **Roles are bundles of capabilities.** Two layers:
  - **Studio roles** apply studio-wide.
  - **Project roles** apply within one project. Client users only ever have project roles; access to a project exists only through an accepted invitation to that project. Same company or same email domain grants nothing.
- **Custom roles on both sides** can be created and edited by Admins in Settings, with guardrails:
  - Capabilities are presented in plain-language groups with checkboxes.
  - Built-in roles can be copied but not deleted.
  - A **locked list** of capabilities can never be granted to a client-side role and is not even offered on the client-role editor: view internal versions/files, view internal milestone work, view artist names, view other projects, view the team schedule, plus (later) cost/margin data.
  - **Preview as**: an Admin can view the app as any person or role, read-only; every preview is logged.
  - Changes apply immediately to everyone with the role (open sessions refresh permissions; live channels are re-authorised).
  - At least one Admin always exists; the last Admin cannot be removed or downgraded.
  - Every role and permission change is in the audit log.
- **Anything a user cannot access returns "not found"**, never "forbidden".
- **Data is removed, not hidden**: each response is built for its audience; restricted fields never reach the browser.

### Built-in roles

| Role | Side | Scope | Capabilities (summary) |
|---|---|---|---|
| Admin | Studio | Studio | Everything, including users, roles, settings, audit log, preview-as |
| Lead | Studio | Studio | Create/set up projects, milestones, tasks; assign artists; share/unshare versions; send plans; raise date-change requests; approve/decline extra rounds; mark rounds not counted; view full schedule; invite client users |
| Artist | Studio | Assigned projects only | See assigned projects, their tasks and fixes; upload versions (internal); resolve their fixes; comment on versions. No client contact details |
| Freelancer | Studio | Assigned projects only | As Artist, with an access end date after which all access stops automatically |
| Client lead | Client | One project | View progress and shared versions; comment; send feedback; approve versions; confirm plans and date changes; request extra rounds; invite colleagues to that project. **A project can have several client leads [decided]**; any of them can act, and "only the lead sends" means any client lead. "Needs you" prompts go to all client leads |
| Client reviewer | Client | One project | View progress and shared versions; comment. Can send feedback only when the project's send setting is "any client member" |

**[builder's call]**: the exact capability list; who can approve a version and confirm plans when the project's send setting is "any client member" (see open questions).

## 4. Projects, milestones and tasks

- **Every project gets its own milestones**, agreed with the client for that job. Job types vary (3D video, ad, render, 3D model), so there is no fixed pipeline. **[decided]**
- **Templates**: optional saved milestone lists (e.g. "3D product video", "Stills set") to start from; fully editable per project. **[decided as proposal accepted]**
- **Milestone fields**: name, order, kind (client review or internal), assigned artist(s), planned start and end, **agreed date** (for client-facing milestones and final delivery), status.
- **Tasks** are optional: a milestone is assigned whole by default and split into tasks only when it is shared or large. Each task has its own artist and dates. A split milestone is done when its tasks are. **[decided]**
- **Client fixes** (feedback comments assigned to an artist) appear on that artist's list, linked to their milestone.

### The plan and agreed dates **[decided]**
1. The lead sets up milestones and dates and clicks **Send plan to client**.
2. The client lead gets a WhatsApp/email notification, opens the plan and taps **Confirm plan**. Only then do the client-facing dates become **agreed** and locked. A dated record of who confirmed what is kept.
3. **Locked dates cannot be moved** by dragging or editing. To move one later, the lead raises a **date-change request** (new date + reason). The client approves or declines in the app. Until approval the old date stands and the project shows "At risk". Delivering earlier needs no approval.
4. Internal task dates move freely inside the agreed windows. Reassigning work to another artist is always free (clients never see artist names).
5. **Client delays** (e.g. feedback due Tue arrives Thu) are flagged on the project with the evidence ("Feedback was due Tue 2 Dec and arrived Thu 4 Dec, 2 days late"). Nothing shifts automatically; the lead decides whether to raise a date-change request or absorb it.

**[builder's call]**: what happens to agreed dates if the plan itself is edited after confirmation (proposal: any change to a client-facing milestone's agreed date goes through a date-change request; adding/removing client-facing milestones re-sends the plan for confirmation).

### Health
- **On track / At risk / Late**, computed from planned work versus agreed dates. "Whose turn" (Studio / Client) is shown on every project.

## 5. Client feedback

### Viewers **[decided]**
- **Video and ads**: a comment marks a **point or a rectangle** on an **exact frame**, and can optionally span an **in–out time range**, shown as a bar on the scrub bar.
- **Stills and renders**: a point or rectangle on the image.
- **3D models**: artists **export GLB** themselves and upload it. The model loads in an in-browser 3D viewer; the client rotates it and clicks an exact point on the surface. The pin stores the surface point and the camera view, so the studio sees exactly what the client saw.
- No freehand drawing.

### Versions and review cycles **[decided]**
- A **version is a set of files** shared for review together, e.g. one film in three aspect-ratio cuts, or 1 to 100+ stills. The review page gets a filmstrip/grid navigator for multi-file versions.
- **Each project has a fixed number of review cycles.** A send counts as **exactly one cycle no matter how many files it covers**: feedback on 1 image or on 100 images is one cycle once it reaches the team.
- **[builder's call]**: within one send, the client can approve some files of a set and leave changes on others; it still counts as one cycle. Files approved earlier stay approved in the next version unless replaced.

### Rounds **[decided]**
- Client comments go into a **pending batch** visible and editable only on the client side. **The studio sees nothing until someone presses "Send feedback to studio".** One send = one round (one review cycle).
- **Who can send** is a per-project setting: **any client member**, or **only the named client lead** (who reads everyone's comments, removes contradictions, then sends).
- **Anyone can flag two comments as conflicting**, so the contradiction is visible to whoever sends and to the studio.
- **Approve** is the alternative to sending changes; it completes the review.
- **Soft round limit** per project (e.g. 3). The client always sees "Round 2 of 3". At the limit, sending still works but arrives as **"Extra round requested"**; the studio approves (letting it slide, recorded) or declines and talks to the client. The studio can mark any round **"not counted"** with a reason.
- Later, "approve extra round" becomes "price this extra round" without changing the flow.

### Studio side
- The lead (or Admin) assigns each comment to an artist; it appears on their My work list.
- When uploading the next version, the artist ticks which comments it addresses. The client sees e.g. "8 of 9 changes addressed", each linked to the frame/point in both versions.
- Artists upload versions as **internal**. Only users with `version.share` (Lead, Admin) can share a version with the client. **[decided via roles]**

### Comment lifecycle **[builder's call]**
Pending (client side only) → Sent/Open → In progress → Addressed in V*n* → Verified by client, or Reopened.

### Watermarks **[decided]**
- **Everything shared with clients before final delivery is watermarked**: videos, stills and 3D views.
- **Overlay by default**: the page draws the watermark (e.g. viewer name/email, project, date) over the player and viewer. The studio can switch it off instantly per project or version. It deters casual leaks; a technical viewer could strip it in developer tools.
- **Burned in for confidential projects**: a project marked **Confidential** also gets review files with the watermark encoded into the pixels, so it cannot be stripped. Turning it off re-encodes the files (minutes per video). **[builder's call]**: per-viewer burn-in generated in the background when a version is shared, with the overlay covering the gap until it's ready.

### Final delivery **[decided]**
- At the final delivery milestone, the studio uploads the masters (e.g. ProRes, EXR, 4K, source GLB). After the client approves, they download them **unwatermarked** through the portal. Every download is logged. Payment locking hooks in here later.
- Before final delivery, clients cannot download review files. **[builder's call]**

### Client uploads **[decided]**
- Clients can upload files (brand guidelines, CAD drawings, reference images) into a per-project **Brief and references** area. Studio members on the project, including assigned artists, can see them. Other clients never can.

## 6. Client progress view **[decided]**

The client's project page, generated from milestones except for the optional studio note:
- Status (On track / At risk / Late) and delivery date.
- A progress line showing **every milestone by name and status**, including internal ones, with the current one marked. **Never internal files or artist names.**
- A **"Your action"** box, orange when something waits on them.
- **"Next from us"**: the next review and its date.
- **Latest seen**: the last shared version and its state.
- **Rounds used** (e.g. 1 of 3).
- **Studio note**: an optional one-line update the lead can post any time.

### Client home (phone) **[decided: mockup A]**
- **"Needs you"** at the top: every action waiting on the client across all their projects, one big button each (Review, Confirm plan, Approve date change).
- **Your projects** below, each card with its progress line.
- With one project and nothing pending, it is just that project's card.
- A WhatsApp link always lands on the thing it is about (e.g. the review), never on the home page.

## 7. Studio screens **[decided via mockups]**

- **Projects home**: a **list** by default — one row per project with a mini progress line, whose turn (Studio / Client · time left), rounds used, due date and health. Counters at the top ("2 waiting on client", "1 at risk", "1 late", "3 due this week") filter the list. A **switch to a board** by stage (Setting up → In production → With client → Delivered).
- **Artist schedule** (lead and Admin): one row per artist, days across (week / 2 weeks / month), bars are tasks or whole milestones coloured by project, agreed dates shown as locked ◆ lines, overlaps flagged as double-booked, an **unassigned tray** to drag work onto artists. The lead plans directly on it (drag to reassign; drag ends to change internal dates) within the locked-date rules of §4. When a move would cross a locked date, the app offers: give it to a free artist, split into tasks, or ask the client to move the date.
- **My work** (artists): grouped **by time** — Overdue → Today → This week → Later — with project colours. Clicking a fix opens the review on that exact frame with the client's mark.
- **Review page (desktop)**: **viewer on the left (~70%) with a comment panel on the right**, version switcher, Approve / Send feedback actions with the round counter. **Phone**: viewer on top, large frame-step buttons, comment list below, actions fixed at the bottom; tap the frame to drop a point, drag to draw a rectangle.
- **3D viewer**: same layout as the review page. **Clients get simple controls** (orbit, zoom, pin, reset view, fullscreen) with **lighting fixed** to the studio's chosen setup. **The studio additionally gets** clay, wireframe, lighting/HDRI picker and exposure. Tapping a comment flies the camera to the saved view.

## 8. Look and feel **[decided]**

- **Neutral grey "pro tool" dark theme** (DaVinci Resolve / Frame.io style), so renders are judged on a colour-neutral background. **Orange (#E26F26) is the only accent.** Status colours: success green, warning amber, danger red, periwinkle for "waiting on client".
- Must be fully usable at 375 px for every client flow. Studio planning views designed for 1280 px and up.
- Accessibility: WCAG 2.2 AA contrast, full keyboard use of the review page (frame step, play/pause, comment), visible focus, reduced-motion support. Colour is never the only signal.
- **[builder's call]**: typography (the xperie.nz fonts in the reference are fine to reuse), exact greys and spacing scale.

## 9. Notifications, sign-in and access

### Notifications **[decided]**
- **Automatic WhatsApp** through Meta's **WhatsApp Cloud API** (Xperienz has an existing Business account) and **automatic email through Amazon SES**.
- People can mute categories; a WhatsApp opt-out is always honoured; on WhatsApp delivery failure fall back to email.
- **[builder's call]**: the event list and which channel each uses; batching one message per review round; separate SES configuration set/subdomain for sign-in codes so notification reputation never delays sign-in.

Core events (proposal): version shared for review; feedback sent (to lead + assigned artists); comment assigned to me; plan sent for confirmation; plan confirmed; date-change request raised / decided; extra round requested / decided; client delay flagged (studio only); milestone done; review reminder.

### Sign-in **[decided]**
- **Studio staff**: Google Workspace sign-in (domain checked on the server via the signed `hd` claim; user ID is `sub`).
- **Clients and freelancers**: no passwords. Enter email or phone → one-time code by email (SES) or WhatsApp authentication template → **30-day session on that device**.
- **Links never sign anyone in.** A forwarded link asks the new person to sign in, and they get in only if invited to that project.
- **[builder's call]** (from research): code length/expiry/attempt and send rate limits per OWASP; codes bound to the requesting browser; opaque server-side session cookie that is revoked by deleting a row; `autocomplete="one-time-code"`; "Open in Chrome/Safari" hint when inside an in-app browser; optional passkeys later in real browsers only.

### Access lifecycle **[builder's call]**
Invitations expire after 7 days; freelancer access ends automatically at the end of the end date; deactivation ends sessions and live connections within a minute; removed project members lose access immediately; deactivated people stay in history marked "(deactivated)".

## 10. Technical design **[decided: stack approved]**

| Layer | Choice |
|---|---|
| Web app | **SvelteKit (Svelte 5)**: server-rendered, streamed client pages; 3D viewer and annotation canvas loaded only when opened; client-side navigation for studio desktop views. Runs as a small Node service that calls the API for all data |
| API | **Rust + Axum**, the only component that touches data, so permissions are enforced in one place. **REST with an OpenAPI contract generated from the code**; frontend types generated from it |
| Database | **PostgreSQL 18**. Capability roles stored in Postgres; `can()` evaluated in the app in the same transaction as the data; **forced row-level security** as a backstop on project membership (app connects as a non-owner role); per-audience response types (e.g. `ProjectForClient`) |
| Live updates | **Centrifugo**, fed from a transactional outbox; separate studio and client channels per project, authorised by backend-issued tokens; gap-free recovery on reconnect |
| Background jobs | **A purpose-built Postgres-backed job queue in Rust**: jobs enqueued in the same transaction as the triggering change; retries with backoff; dead-letter with replay; idempotency keys before every WhatsApp/SES call; video work in a separate worker pool |
| Video | Native `<video>` playback; frames identified as an **integer frame index** from `requestVideoFrameCallback` and a known constant fps; seeks to frame centres; **WebCodecs** (e.g. Mediabunny) for exact paused/stepped frames where supported. Proxies: **H.264, constant frame rate, first frame at zero, no edit list, no B-frames, ~0.5 s GOP, faststart MP4**; ladder 720p / 1080p / optional 4K; thumbnail sprite strip for scrubbing; optional HEVC/AV1 only where decodable. Comments store `{version, frame_index, fps}`, never seconds |
| 3D | **Plain three.js** (WebGL renderer; WebGPU optional later), Khronos PBR Neutral tone mapping by default; server pipeline converts uploads to **Meshopt geometry + KTX2 textures** (UASTC for colour-critical maps), 2K texture cap and LODs for phones; pins raycast against the full-resolution mesh and store mesh path, face index, local point, normal, camera eye/target/FOV, render mode, lighting and asset version. Posters and per-pin snapshots rendered in headless Chromium using the same viewer page |
| Uploads | **Uppy S3 multipart with server-presigned parts**: direct browser-to-bucket, parallel parts, resume after drops, fixed part size, whole-file SHA-256 re-verified by a worker, lifecycle rule to abort abandoned uploads |
| Storage and delivery | **Any S3-compatible provider (user chooses later)** behind a CDN; private bucket; short-lived tokens issued only after a session check |
| Hosting | **A VPS (provider chosen later by the user)**; everything ships as containers with no dependence on one vendor's managed services |
| Email / WhatsApp | Amazon SES; Meta WhatsApp Cloud API — each behind an adapter |
| Backups | **WAL-G** for Postgres with point-in-time recovery, stored off the VPS |

### Not yet decided — proposals **[builder's call]**
- **Deployment**: Docker Compose on the VPS with Caddy as reverse proxy (automatic TLS); zero-downtime updates by rolling the API and web containers behind Caddy; database migrations run as a separate step before rollout.
- **Monitoring**: OpenTelemetry traces and metrics; Prometheus + Grafana; Loki for logs (with personal data redacted); a self-hosted Sentry-compatible error tracker (e.g. GlitchTip); uptime checks from outside the VPS.
- **Audit log**: append-only table for approvals, rounds, plan confirmations, date changes, role/permission changes, shares/unshares and downloads.

### Data model (outline) **[builder's call on exact shape]**
Studio (tenant root; every row carries `studio_id`) · User · StudioMembership (studio role, freelancer end date) · ClientCompany · Role (side, capabilities, built-in flag) · ProjectMember (user, project, role, invited/accepted) · Invitation · Project · MilestoneTemplate · Milestone · Task · PlanSnapshot (what was sent and confirmed, by whom, when) · DateChangeRequest · ClientDelayFlag · StudioNote · Version (milestone, number, media kind video/image/model, internal/shared) · FileObject and Rendition (proxy ladder, sprites, posters, optimised GLB) · UploadSession · Comment (anchor: frame index + fps + optional range + point/rect normalised coords; image point/rect; 3D surface pin + camera) · Round (number, sent by, counted flag, not-counted reason, extra-round status) · ConflictFlag · CommentAssignment · Notification and preferences (incl. WhatsApp consent history) · OutboxEvent · Job · AuditEvent · Session · OTPChallenge.

## 11. Room for later (money, sales handoff, mobile app)

- Projects already belong to a ClientCompany and have a clear start event (plan confirmed); a future "deal logged" step can create the project and trigger setup.
- New roles (Sales, Accounts) are new capability bundles; money fields join the per-audience response types and the locked list for client roles. No existing check changes.
- "Approve extra round" and "date-change request" are the same approval primitive that priced change requests will use.
- The REST/OpenAPI API serves a future native app and accounting integrations.
- Money, when added, uses integer minor units with a currency code.

## 12. Approaches considered

**Overall product shape**
1. *Copy the reference's full scope* (sales, invoices, TDS, payment-locked masters, strict draft/Owner/backup rules, automatic delay accounting). Rejected: too many rules for clients and staff; the product owner wants three core jobs first. **[decided]**
2. *Three core jobs, built to extend* — chosen. **[decided]**

**Feedback visibility**: live comments to the studio vs. **only after Send** — chosen for a clean round boundary. **[decided]**

**Client delays**: automatic date shifting (as in the reference) vs. **studio decides with evidence** — chosen to keep the studio in control of client relationships. **[decided]**

**Workload detail**: assignment lists only vs. **schedule by artist without hour estimates** (chosen) vs. hours-based capacity. **[decided]**

**Backend language**: Node/TypeScript, Go, **Rust** (chosen), Elixir, .NET. Rust chosen for memory, latency and compile-time correctness of permission code, with development effort explicitly not a factor. Go was the research report's first pick and the runner-up. **[decided]**

**Architecture**: one Next.js app vs. **separate web app, API, worker and real-time service** — chosen so heavy video work never slows the app and future clients reuse the API. **[decided]**

**Roles**: fixed roles in code vs. **custom roles in Settings with guardrails** — chosen. **[decided]**

**Look**: brand warm dark, **neutral grey** (chosen), clean light, or a mix. **[decided]**

## 13. Left to the builder
- Exact capability catalogue and default bundles.
- Exact notification events, wording, channels and reminder timings.
- Data model details, indexes and migrations.
- Component library, typography and spacing.
- Deployment and monitoring specifics (proposals in §10).
- Sequencing of the build (to be produced in the implementation plan).

## 14. Must be tested on real devices early
From the research: WhatsApp in-app browser behaviour (cookies, WebGL2, WebCodecs, `requestVideoFrameCallback`); iOS frame-time rounding and the Safari WebCodecs frame-order fix; seek/step speed at the chosen GOP and through the CDN; iPhone memory limits with real GLB files; upload resume after closing the browser on iOS and Android; the WhatsApp code copy button and iOS 26 code autofill; latency from Indian mobile networks to the chosen storage/CDN; live-update recovery when phones switch networks.

## 15. Scope, time and calendar **[decided]**
- **Single studio (Xperienz) for now; possibly multi-studio later.** Build single-tenant but keep `studio_id` on every row and in uniqueness scopes, so per-studio sign-in domains, WhatsApp/SES credentials and branding can be added later without a migration.
- **No data import.** Start clean, with an Admin screen to add clients and staff quickly.
- **Time zones**: agreed dates, deadlines, lateness and freelancer end dates are calculated in **IST**. Browsers show times in the viewer's local time zone; international clients are coming. **[builder's call]**: a deadline is the end of the studio working day in IST, so for a client in another zone it shows as the matching local date and time, with "(IST deadline)" available on hover.
- **Working calendar**: **Mon–Sat, 09:00–18:00 IST**, plus a holiday list. **Admin-editable** because it may change. Changes apply going forward and never silently move dates a client already agreed.

## 16. Operational notes
- WhatsApp: from 1 Oct 2026 utility templates inside the 24-hour window are no longer free; India accounts must move to INR billing by 31 Dec 2026 or messages stop delivering from Jan 2027; messaging limits start at 250 unique users per 24 h until the account scales. Check the account's status now.
- SES may pause sending above a 10% bounce or 0.5% complaint rate.
