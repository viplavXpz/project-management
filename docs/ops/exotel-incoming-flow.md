# Exotel: setting up incoming calls for the sales team

Incoming calls to the company's Exotel number ring the right rep (design §8.3): the owner's browser first (about 20 s), then up to three other reps whose phone is Ready (15 s each), then the owner's mobile; after that it is a missed call, which reaches the rep's Inbox. An unknown or unassigned caller starts at the second step. The three numbers are in Sales settings → Calling.

Exotel asks the portal who to ring next, once per attempt, through a **Connect** applet with a **dynamic URL**. The portal answers; nothing else is set in Exotel per rep.

## Before you start

- The Exotel details are in `deploy/.env` (variables `EXOTEL_VOIP_*`, see the list at the end) and the portal has been restarted.
- At least one rep is set up for calling (Sales settings → Calling → Set up, then switch calling on).
- You know the webhook key (`EXOTEL_VOIP_WEBHOOK_KEY`). Treat it like a password: anyone with the address and the key can ask who rings.

The two addresses (replace `<key>` with the webhook key):

- Ring order: `https://studio.xperie.nz/api/hooks/calls/exotel/route?key=<key>`
- Call updates: `https://studio.xperie.nz/api/hooks/calls/exotel?key=<key>`

## Steps in the Exotel dashboard

1. **App Bazaar → Create new app.** Name it `Sales incoming`.
2. Drag in a **Connect** applet.
   - Choose **Dynamic URL** (sometimes "Get the number from a URL").
   - Paste the ring-order address above.
   - Ring timeout: 20 seconds. Recording: **on**.
   - "If no one answers": add a **Hangup**.
   - **Fallback** (used when the portal does not answer in time): another **Connect** with static numbers — the sales lead's mobile, then the reps' mobiles — then **Hangup**. This way callers still reach a person during an outage.
3. Save the app.
4. **ExoPhones →** the company number **→ Incoming call flow:** choose `Sales incoming`. Save.
5. **Call updates:** where Exotel asks for a status callback or "passthru" address for the app, paste the call-updates address above. Exotel may send these updates for outgoing calls too; the portal reads the call's own record after each one, so an update is never trusted by itself.

## Checking it works

1. One rep opens the portal in one tab, allows the microphone and waits for the dock to say **Ready**.
2. From a mobile whose number belongs to one of that rep's people, call the company number. The rep's browser should ring, with the person's name on the card.
3. Do not answer. After the other steps the call ends as missed: it appears in the rep's Inbox as a missed call within a minute.
4. Call from a number the portal does not know and do not answer: a new unassigned lead "Unknown caller +91…" appears for the sales lead to share out.

## If the browser does not ring (the incoming trial)

Exotel does not document how a dynamic URL names a browser user. The portal can answer in three ways, set with `EXOTEL_VOIP_INBOUND_DEST_FORMAT`:

| Value | The portal answers with | 
|---|---|
| `sip` (default) | `sip:<the rep's SIP user>` |
| `sipuser` | `<the rep's SIP user>` |
| `appuser` | the rep's Exotel user (their email) |
| `mobile-only` | no browser steps: the owner's mobile only |

Try `sip`, then `sipuser`, then `appuser` (restart the portal after each change) and call again each time. If none rings the browser, set `mobile-only`: incoming calls then ring the owner's mobile, are logged as calls made on the phone, and missed ones still reach the Inbox. Tell the developers which value worked.

## Environment variables

Required: `EXOTEL_VOIP_ACCOUNT_SID`, `EXOTEL_VOIP_CUSTOMER_ID`, `EXOTEL_VOIP_API_KEY`, `EXOTEL_VOIP_API_TOKEN`, `EXOTEL_VOIP_APP_ID`, `EXOTEL_VOIP_APP_SECRET`, `EXOTEL_VOIP_WEBHOOK_KEY`, `EXOTEL_VOIP_SIP_KEY`. Also used: `EXOTEL_VOIP_CUSTOMER_SECRET`, `EXOTEL_VOIP_VIRTUAL_NUMBER` (needed to set reps up). Optional: `EXOTEL_VOIP_BASE_URL`, `EXOTEL_VOIP_WSS_HOST`, `EXOTEL_VOIP_VOICE_BASE_URL`, `EXOTEL_VOIP_INBOUND_DEST_FORMAT`.

`EXOTEL_VOIP_SIP_KEY` is required: Exotel returns the rep's SIP password AES-256-CFB-encrypted (32 hex IV, then the ciphertext) and this is the hex key that opens it (published with Exotel's browser SDK package). Without it the browser phone gets 401 on REGISTER and shows "phone offline, reconnecting".

## A stale Exotel app user

If Exotel already holds a user for a rep's email in the app but it is stale (wrong or dead), the API cannot fix it: `DELETE /v2/integrations/usermapping?user_id=` answers 410, and a `PUT` with a new `ExotelUserId` answers "Failed to update user in CCM". When the mapped user was deleted from the account, "Set up" now does it under the rep's `+calls` alias (`name+calls@xperie.nz`) by itself. If the alias is stale too, ask Exotel support to delete or relink the user. The portal keeps the Exotel user id it set the rep up with (`provider_user`), which can differ from the rep's own email, and re-setting up keeps using it.
