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
