# Launch checklist

Ordered. Each line says **who** does it (Owner / Builder) and **how to verify**. Tick a box only
with evidence (a command output, a screenshot, a number). Anything not done must be waived by
the owner in writing in section 12.

Companion documents: `deploy.md` (server, DNS, releases), `../../deploy/backup/README.md`
(backups and drills), `alerts.md`, `personal-data.md`, `correcting-recorded-decisions.md`,
`security-checklist.md`.

Items marked **(verify after merge)** depend on slices or plans not merged when this file was
written (H4 abuse limits, H6 security hardening, H7 monitoring, Plans 6 and 7). Check the name or
command still matches.

## 1. Owner decisions and accounts (Owner)

- [ ] **Domain** chosen; A/AAAA record points at the VPS. Verify: `dig +short <APP_HOST>`.
- [ ] **VPS bought:** Ubuntu 24.04 LTS, 2 vCPU, 8 GB RAM, 80 GB SSD (one disk; the budget is in
  `docs/operations/deploy.md` section 1), IPv4, in or near Mumbai; the Builder has SSH with a key.
  Provider/plan: ____________
- [ ] **GitHub repo** `viplavXpz/project-management` (public, D10): Actions permissions and minutes
  confirmed; repository variable `REGISTRY=ghcr.io/viplavxpz`; package write permission; a
  read-only `read:packages` token created for the VPS (GHCR pull). Verify: `docker pull` works
  on the server.
- [ ] **GitHub plan** checked: the repository is public (D10), so the Free plan can require the
  `ci` check on `main`. (Should it ever become private again, branch protection needs GitHub
  **Pro** for a personal account or **Team** for an organisation.) Plan: ____________
- [ ] **Branch protection** on `main` requires the `ci` check (after the plan branches merge to `main`).
- [ ] **GHCR storage:** each `xperienz-*` package grants this repository the **Admin** role
  (package settings > Manage Actions access); the `ghcr-cleanup` workflow run once by hand with
  `dry_run` shows sensible deletions; storage use checked under Settings > Billing after a month.
- [ ] **Server's repository access:** the repository is public (D10), so none; never put a
  personal key with write access on the server (`deploy.md` section 3).
- [ ] **Backup bucket** (private B2): lifecycle set (every file hidden after 35 days, hidden
  versions deleted after 30) and the **server's key created without `deleteFiles`** with the B2
  command-line tool (`deploy/backup/README.md` section 1, steps 1 to 3). Verify: section 4.
- [ ] **Offline backup copy:** who downloads the newest dump monthly to an encrypted offline disk,
  and where it is kept (`deploy/backup/README.md` section 1, step 8). Who: ____________
- [ ] **`WALG_LIBSODIUM_KEY`** generated (`openssl rand -hex 32`) and stored with a copy of
  `deploy/.env` in the **team password manager**. Verify: a second person can find both.
  Losing the key makes every backup unreadable.
- [ ] **Password manager** entry created and shared before the first backup runs. Second person: ____________
- [ ] **healthchecks.io** (free) checks created: one for `BACKUP_ALERT_URL` (nightly backup), one for
  `WATCHDOG_HEARTBEAT_URL` (5-minute heartbeat). Optional: an external uptime monitor on
  `https://<APP_HOST>/api/health/ready` (`docs/operations/alerts.md`).
- [ ] **ACME_EMAIL** mailbox exists and is read.
- [ ] **Google Cloud:** redirect URI `https://<APP_HOST>/api/auth/google/callback` registered.
- [ ] **`GOOGLE_WORKSPACE_DOMAIN`** in `deploy/.env` lists every studio Workspace domain (comma
  separated, e.g. `xperie.nz,xplorazzi.com`); staff of a domain not listed cannot sign in.
  Verify: a staff member of each domain signs in (section 7).
- [ ] **Amazon SES:** production access (out of the sandbox) in the chosen region; domain
  verified with DKIM, SPF, DMARC; bounce and complaint notifications go to an Admin mailbox.
  Watch the 10% bounce and 0.5% complaint thresholds.
- [ ] **Plan 7 email settings:** `SES_NOTIFY_FROM` (own subdomain with DKIM),
  `SES_NOTIFY_CONFIGURATION_SET` (separate from the OTP set), `NOTIFY_REPLY_TO` (studio inbox).
  (verify after merge)
- [ ] **Meta WhatsApp:** every template of `docs/operations/whatsapp-templates.md` submitted after the
  domain is chosen (the "Open" button needs the final address) and approved: 22 templates, the 21
  notification templates (with `xp_client_ready`, `xp_qc_request` and `xp_qc_answer`) and
  `xp_project_invitation`. **All 21 must be approved before WhatsApp is switched on:** the notifier
  does not start with `NOTIFY_WHATSAPP=on` while one is missing. The sign-in code template is
  separate. Then set `WHATSAPP_APPROVED_TEMPLATES` with the 21 notification names and
  `WHATSAPP_PROJECT_INVITE_TEMPLATE=xp_project_invitation`. (verify after merge)
  **Webhook fields** (Meta App Dashboard > WhatsApp > Configuration): `messages` and
  `user_preferences` both subscribed; Meta's Test event for `user_preferences` is answered 200 by
  `POST /api/hooks/whatsapp` (`deploy.md`, "Release of 25 Dec", step 7). If Meta does not offer
  `user_preferences` to the app yet (it is "gradually being rolled out"), tell the owner.
- [ ] **WhatsApp INR billing** switched on **before 31 Dec 2026** (spec §16; messages stop
  delivering from Jan 2027 otherwise). Also check the messaging-limit tier (starts at 250 unique
  users per 24 h). Done on: ____________
- [ ] **Notifier secrets in `deploy/.env`:** `NOTIFIER_DB_PASSWORD` (before the next stack rebuild;
  on an existing cluster also run `deploy/roles/add-notifier-role.sql`) and `RENDER_SECRET`
  (the compose check fails without it). Key names only; never paste values into chat. (verify after merge)
- [ ] **Alert recipients** confirmed: every Admin has the right email and WhatsApp number (alerts go
  to the holders of `alerts.receive`, the Admin role). `ALERT_FALLBACK_EMAIL` set to addresses that
  do not depend on this server (`docs/operations/alerts.md`); `WATCHDOG_DB_PASSWORD` in `deploy/.env`
  (existing cluster: `deploy/roles/add-ops-role.sql` first).
- [ ] **Real-device phones** named or lent (section 9).

## 2. Server (Builder)

- [ ] `provision.sh --check` is clean.
- [ ] DNS resolves; certificate issued.
- [ ] `deploy/.env` complete. Verify: `xp config -q` succeeds (key names only in any output).
- [ ] `pwsh scripts/secret-scan.ps1 -Paths .` is clean.
- [ ] First release by tag (`release.sh`); `xp ps` shows every service healthy.
- [ ] First Admin bootstrapped; sign-in works.
- [ ] Notifier service running (Plan 7) with `NOTIFY_EMAIL` and `NOTIFY_WHATSAPP` still **off**;
  `CLIENT_NOTIFICATIONS` unset (it follows those two, so "Also send to the client" is hidden).

## 3. TLS and headers (Builder)

- [ ] SSL Labs grade A for `<APP_HOST>`.
- [ ] `curl -I https://<APP_HOST>` shows HSTS, CSP and `X-Content-Type-Options: nosniff`.
- [ ] `http://<APP_HOST>` redirects to https.
- [ ] `/api/*` responses carry `Cache-Control: no-store`; the session cookie is `__Host-` prefixed. (verify after merge, H6)

## 4. Storage (Builder, Owner for the phone test)

- [ ] `pwsh scripts/b2-bucket.ps1 -Check -Origin https://<APP_HOST>` passes (media bucket).
- [ ] `pwsh scripts/b2-bucket.ps1 -Check -Kind backup -Bucket <backup bucket>` passes (it also
  fails if the server's backup key can delete or change the bucket).
- [ ] Upload and playback from a phone on mobile data. Phone: ________ Network: ________

## 5. Backups (Builder, Owner witnesses)

- [ ] First base backup and first dump are in the bucket.
- [ ] **Backup crontab** installed for the deploy user (`crontab -l` shows the `basebackup.sh`
  and `backup.sh` lines of `deploy/backup/README.md` section 1, step 7).
- [ ] **After the first night:** both logs in `deploy/backup/local/` end with `done`, and
  `app.ops_backup_runs` has a `base` and a `dump` row with `ok = t` from that night (the query is
  in the same step). Date checked: ________
- [ ] WAL archive age is under 5 minutes on `/admin/system`. (verify after merge, H7)
- [ ] **Restore drill** (`deploy/backup/drill.sh --pitr`) on the real server, and the **un-hide
  drill** (`drill.sh --unhide-final`). Record:
  - RTO (time to restored and checked): ________
  - PITR target time and result: ________
  - Date and who ran it: ________
- [ ] `WALG_LIBSODIUM_KEY` and the `.env` copy are in the password manager; a second person found them.
- [ ] Erasure survives a restore, **checked in the drill, never on the live database**: erase a
  test person, `drill.sh --pitr "<before the erasure>" --keep`, copy the live privacy ledger in
  and re-apply, the person is still erased (`deploy/backup/README.md` section 1, "Erasures
  survive a restore: the check").

## 6. Alerts (Builder)

- [ ] "Send a test alert" reaches every Admin by WhatsApp and by email.
- [ ] Stop `api`: SiteDown arrives, then SiteRecovered after starting it.
- [ ] Fill a test disk (staging only): DiskLow arrives.
- [ ] External uptime check set up (optional); heartbeats (`BACKUP_ALERT_URL`, `WATCHDOG_HEARTBEAT_URL`) set up and seen green.
- [ ] Stop `postgres` for three minutes (staging only): the `ALERT_FALLBACK_EMAIL` addresses get "The database does not answer".
- [ ] Alerts ignore quiet hours and mutes (an Admin alert sent at night still arrives at once).

## 7. Sign-in (Builder, Owner)

- [ ] Google Workspace sign-in on the real domain.
- [ ] OTP by email: SES out of the sandbox, domain verified, configuration set in use.
- [ ] OTP by WhatsApp: template approved, code copy button works.
- [ ] Invitation by WhatsApp.
- [ ] Sign-in abuse limits live (H6): the 21st wrong guess in a day is refused. (verify after merge)

## 8. CI (Builder, Owner)

- [ ] `main` is green on GitHub Actions; a nightly run has passed.
- [ ] Branch protection requires `ci`.
- [ ] `publish` pushed the release tag image to GHCR.

## 9. Real devices (spec §14) (Owner, Builder)

Record pass/fail, device and OS for each. Devices: Android ________ (OS ____), iPhone ________
(OS ____), SIMs: Jio, Airtel.

- [ ] WhatsApp in-app browser, Android: cookies persist; WebGL2; WebCodecs;
  `requestVideoFrameCallback`; the "Open in Chrome/Safari" hint. Result: ________
- [ ] WhatsApp in-app browser, iOS: same list. Result: ________
- [ ] iOS frame-time rounding, and the Safari WebCodecs frame-order fix. Result: ________
- [ ] Seek and frame-step speed at the 0.5 s GOP from B2, Jio 4G and Airtel 4G, measured. Result: ________
- [ ] iPhone memory with the studio's largest real GLB. File and result: ________
- [ ] Upload resume after closing the browser, iOS and Android. Result: ________
- [ ] WhatsApp code copy button and iOS code autofill. Result: ________
- [ ] Latency from India to the chosen B2 region, measured. Result: ________
- [ ] Live-update recovery when a phone switches between Wi-Fi and mobile data (after Plan 7). Result: ________

## 10. Performance on the VPS (Builder)

- [ ] Plan 5 budgets re-measured with a realistic year of data (`schedule-fixture big` on a staging
  copy, never production data). Numbers: ________
- [ ] Render service limits under a burst of 20 model uploads. Numbers: ________
- [ ] Release with a 5 req/s loop shows no 5xx at Caddy; rollback rehearsed.

## 11. Live notifications (Owner) (verify after merge, Plan 7)

Do this only after sections 1 to 8 pass. Prerequisites: a test client account on a test project,
using the owner's own second email and phone. Switch things on one at a time and restart the
notifier after each change.

Plan 7's manual live smoke test, 9 steps:

- [ ] 1. `NOTIFY_EMAIL=on` only. Settings, "Send me a test message": the email arrives from the
  notification address with a working "Open" link.
- [ ] 2. `NOTIFY_WHATSAPP=on`. Send the test again: the template arrives; "Open" lands on the settings page after sign-in.
- [ ] 3. Share a version to the test client: `xp_review_ready` on WhatsApp and the email arrive; the link opens the review.
- [ ] 4. Record a plan confirmation for the test client: "Added by the studio..." arrives with the note and no studio name.
- [ ] 5. Reply **STOP** from the test phone: settings show WhatsApp off; the next share arrives by email only.
- [ ] 6. Add a member with `bounce@simulator.amazonses.com` and share: shown as bounced on the admin page; repeat with `complaint@simulator.amazonses.com`.
- [ ] 7. Set the test client's time zone to night and share: nothing arrives until 9 am there (the admin page shows the held count).
- [ ] 8. On a phone, open a review on Wi-Fi, switch to mobile data, have the studio post a share: the page updates within a minute without reloading.
- [ ] 9. Sign-in codes still arrive at once at night.

- [ ] Only after all 9 pass: set `NOTIFY_EMAIL=on` and/or `NOTIFY_WHATSAPP=on`; the studio note's
  "Also send to the client" turns on with them (leave `CLIENT_NOTIFICATIONS` unset). Date: ________
- [ ] Reminders and the 9 am IST digest observed once on the test project.

## 12. Go/no-go (Owner)

- [ ] Everything above is ticked, or each exception is waived below in writing (item, reason, date).
  Waivers: ________________________________________________
- [ ] README "Known limits" reviewed (launch blockers closed).
- [ ] **Sign-off:** ________________ (owner)   Date: ____________
