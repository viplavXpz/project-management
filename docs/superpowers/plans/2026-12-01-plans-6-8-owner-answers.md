# Owner answers for Plans 6–8 (1 Dec 2026)

Binding for Plans 6, 7 and 8, together with `2026-11-30-future-plans-notes.md` and the design spec
(§6 client progress view, §9 notifications, §15–16).

## Plan 6: Client home and progress
- **Studio contact:** the client's project page names the project Lead ("Your contact: Lena") with email and
  WhatsApp buttons. Artist names stay hidden.
- **Studio note:** the Lead's one-line note shows on the client's project page; it is sent to the client only
  when the Lead ticks "Also send to the client".
- **Recent decisions:** the client's project page shows the last 5 history entries (recorded ones marked
  "On your behalf" with how, when and the note), then "See all history".

## Plan 7: Notifications, live updates, reminders
- **Accounts:** Amazon SES and the WhatsApp Cloud API are ready. The keys are already in `deploy/.env`
  (key names: `EMAIL_PROVIDER`, `AWS_SES_REGION`, `AWS_SES_ACCOUNT_ID`, `AWS_SES_ACCESS_KEY_ID`,
  `AWS_SES_SECRET_ACCESS_KEY`, `SES_FROM`, `SES_OTP_CONFIGURATION_SET`, `WHATSAPP_PROVIDER`,
  `WHATSAPP_OTP_TEMPLATE`, `WHATSAPP_INVITE_TEMPLATE`, `WHATSAPP_OTP_TEMPLATE_LANGUAGE`, `WHATSAPP_TOKEN`,
  `WHATSAPP_PHONE_NUMBER_ID`). Tests still use a fake sender; live sending is switched on by config.
  New WhatsApp notification templates still need Meta approval: draft them early.
- **Channels:** both WhatsApp and email for everyone who has both (clients and studio). People can mute
  categories; WhatsApp opt-out always honoured; WhatsApp failure falls back to email.
- **Reminders for anything waiting on the client:** 1 working day before due, on the due day, then every 2
  working days while overdue, at most 3 overdue reminders. Stops the moment it is done or recorded. Never for
  projects without a client login.
- **Quiet hours:** messages created between 9 pm and 9 am in the recipient's time zone are held until 9 am
  their time. Sign-in codes always go at once.
- **Daily digest:** Admins and Leads get a 9 am IST summary email (waiting on client, overdue, at risk, due
  this week, decisions recorded yesterday); skipped when there is nothing to say.

## Plan 8: Production hardening and audit
- **Hosting:** one Linux VPS (e.g. Hetzner / DigitalOcean / Lightsail Mumbai) running the Docker Compose stack,
  files on B2.
- **Domain:** not decided; keep configurable, choose before launch.
- **Alerts:** email and WhatsApp to Admins (site down, disk full, backups failing, many decisions recorded in a
  short time).
- **Code hosting / CI:** a private GitHub repo (the owner creates it and gives the name); GitHub Actions
  workflow. No push until the owner says so.
- **Decision-history export:** PDF and CSV.
- **Retention:** keep all media of archived projects; Admins can delete a project's media by hand (B2 30-day
  safety net).
- **Pricing:** not in the first release; leave room to add a price to extra rounds and change requests later.

## Second batch (1 Dec 2026)
- **Plan 6 contact card:** no WhatsApp button; the project Lead's name and an Email button only.
- **Plan 7 due day:** a sent plan or date-change request is due 2 working days after sending; normal reminder steps.
- **Plan 7 studio recipients:** the studio people who can act on that thing for the project (Leads, Admins);
  assigned artists get their own assigned-fix messages; mutes apply.
- **Plan 7 WhatsApp replies:** forwarded by email to the project's contact Lead (studio inbox if none) plus an
  in-app notice; no auto-reply.
- **Admin alerts:** sent at once, ignore quiet hours and mutes; WhatsApp opt-out still falls back to email.
- **Digest:** studio working days only.
- **Plan 8 erasure:** anonymise (name, contacts, sign-ins removed; comments/decisions stay as "Former client
  member"; Admin chooses which agreement notes to blank; backups keep old details up to 30 days).
- **Burn-in watermarks:** after launch.
- **Decision export:** Leads and Admins (new permission, assignable).

## Cross-plan contract rulings (coordinator, 1 Dec 2026) — binding on Plans 6, 7, 8
1. **Studio note → message:** Plan 6 writes audit `studio_note.posted` with `data.send_to_client` and
   `data.note_id` (never the text) in the note's transaction; Plan 7's audit trigger turns it into a message.
   No trigger on `studio_notes` is needed.
2. **History links:** Plan 6's path wins: `/projects/{id}/history#entry-{id}`. Plan 7's `links::target` uses it.
3. **Live-update keys:** Plan 6's `depends` keys win (`app:client-home`, `app:client-progress`, plus
   `app:history:{id}` if Plan 6 adds it); Plan 7's SSE refresher invalidates those names.
4. **Admin alerts:** Plan 7's `notify::alerts::raise` and the `xp-notifier alert` CLI are the one interface;
   template `xp_admin_alert`; capability `alerts.receive`. Plan 8 adds only the fallback direct email path
   (`ALERT_FALLBACK_EMAIL`) for when the database or notifier is down, and uses alert kinds by appending.
5. **Capability count:** set to the merged total after each merge (44 + Plan 7's 2 + Plan 8's `history.export`).
6. **Lanes:** Plan 6 = a, b (5561/0, 5562/200); Plan 7 = d, e (5571/600, 5572/800); Plan 8 = h, i, j
   (5581/1400, 5582/1600, 5583/1800). Dev storage CORS covers all these offsets.
7. **Domain:** still undecided; WhatsApp templates are drafted with a placeholder base URL and submitted once
   the domain is chosen (owner task).
