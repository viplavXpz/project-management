# Google set-up for the sales area (email and meetings)

What the owner does once, so that each rep can press **Connect Google** and then email leads from
their own address and book meetings with a Google Meet link on their own calendar.

The portal already signs staff in with Google. Email and meetings use the **same Google Cloud
project and the same OAuth client**, with three more kinds of access that each rep agrees to
separately (their own consent, not company-wide access to every mailbox).

## 1. The consent screen: Internal

1. Open [Google Cloud Console](https://console.cloud.google.com/) with an account that manages the
   company's Google Workspace, and pick the project the portal's sign-in uses.
2. Go to **APIs & Services → OAuth consent screen** (in newer consoles: **Google Auth Platform →
   Audience**).
3. Set **User type** to **Internal**. Only people in the company's Workspace can then connect, and
   Google does not need to review the app.

## 2. Turn on the two APIs

In **APIs & Services → Library**, search for and **Enable**:

- **Gmail API**
- **Google Calendar API**

## 3. Add the three scopes

In the consent screen's **Data access** (or **Scopes**) page, press **Add or remove scopes** and
add exactly these three (paste them into "Manually add scopes"):

```
https://www.googleapis.com/auth/gmail.send
https://www.googleapis.com/auth/gmail.readonly
https://www.googleapis.com/auth/calendar.events
```

Save. The portal asks for these three and no others.

## 4. Add the redirect address

In **APIs & Services → Credentials**, open the OAuth client the portal already uses (a "Web
application" client). Under **Authorised redirect URIs** keep the sign-in one and **add**:

```
https://<portal address>/api/sales/google/callback
```

for example `https://portal.xperie.nz/api/sales/google/callback`. Save. Nothing else in the
client changes; the portal keeps using the `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` it
already has.

## 5. Check the reps' addresses

Every rep must sign in to the portal with an address **in the same Google Workspace** (for example
`name@xperie.nz`). A rep who tries to connect a different Google account (a personal Gmail) is
refused and nothing is kept.

## 6. The token key: `SALES_TOKEN_KEY`

Each rep's Google access is stored encrypted. The key is 32 random bytes, written as base64, and
lives only in `deploy/.env` on the server. Make it yourself on the server, once:

```
openssl rand -base64 32
```

(On Windows, in PowerShell 7: `[Convert]::ToBase64String([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(32))`.)

Open `deploy/.env` yourself and add the line:

```
SALES_TOKEN_KEY=<the text the command printed>
```

then restart the portal (`docker compose up -d api` in `deploy/`). Keep a copy of the key in the
company's password manager.

- Without the key, the settings page and the Email tab say **"Email is not set up yet"** and no
  one can connect.
- If the key is ever changed, every rep's connection stops working and each rep sees **"Reconnect
  Google"**; nothing else is lost (mail already copied into the CRM stays).

## 7. Each rep, once

Each rep opens **Sales → Settings → Email and meetings** (or the Email tab on any person) and
presses **Connect Google**, chooses their work account, and allows the three kinds of access.
They come back to the portal, which says "Google is connected".

From then on:

- email to a lead goes from the rep's own address, with their name;
- replies from leads (and only mail to or from the rep's own leads) are copied into the CRM by a
  check every 3 minutes, and show in the Inbox;
- **Book meeting** puts the event with a Meet link on the rep's own calendar and invites the lead.

If Google stops accepting a rep's connection (password change, access removed by an admin), the
portal shows **"Reconnect Google"** to that rep; pressing it again is all that is needed.

## What the portal never does

- It never reads mail that is not to or from one of the rep's own leads; the rest of the mailbox
  is skipped without being stored or logged.
- It never sends anything by itself: every email and every invitation is a rep's click.
- Tokens are never shown on screen, in logs or in error messages.
