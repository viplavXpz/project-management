# WhatsApp templates to submit to Meta

Category **Utility**, language English (`en`), no header, footer `Xperienz studio portal`, one URL button
**Open** with a dynamic ending. Replace `<APP_HOST>` with the portal's final domain. Every body below is
the text in `crates/domain/src/notify/templates.rs`; a test fails when the two differ.

Not here: the sign-in code template (category Authentication, copy-code button), whose name goes into
`WHATSAPP_OTP_TEMPLATE`. Leave that empty when there is none (30 Dec 2026: Meta does not allow one on the
studio's account): sign-in codes then go by email only. Every invitation is then by email, and a phone
number given beside it gets a WhatsApp copy through `WHATSAPP_INVITE_TEMPLATE` (`xp_invitation`).

## 1. The client invitation (UX redesign, 2 Dec 2026)

Button address: `https://<APP_HOST>/projects/{{1}}` (sample: `00000000-0000-0000-0000-000000000000`).
When Meta has approved it, set `WHATSAPP_PROJECT_INVITE_TEMPLATE=xp_project_invitation` in `deploy/.env`.
Until then, and for studio people, the portal uses `WHATSAPP_INVITE_TEMPLATE` (default `xp_invitation`, two
parameters: who invites, and the link). An approved old template keeps working: nothing has to change.

### `xp_project_invitation`

```text
Hi {{1}}, {{2}} invited you to {{3}} in the Xperienz studio portal. First: {{4}}. Tap the button and sign in with this phone number.
```

Samples: `{{1}}` Asha; `{{2}}` Lena; `{{3}}` Lumen film; `{{4}}` check the plan and confirm it by Fri 4 Dec

## 2. Notifications

Button address: `https://<APP_HOST>/n/{{1}}` (same sample). List all approved names in
`WHATSAPP_APPROVED_TEMPLATES`; the notifier does not start with `NOTIFY_WHATSAPP=on` while one is missing.

Changed on 2 Dec 2026: `xp_plan_ready` and `xp_date_change_request` say by when the
answer is wanted, and studio messages name the project instead of its code. If one of these two was
already submitted with its old text, submit it again before switching WhatsApp on.

New on 3 Dec 2026: `xp_qc_request` and `xp_qc_answer` (for the studio's own people, QC by a colleague).
There are 21 notification templates now, and all 21 must be approved before WhatsApp is switched on.

### `xp_review_ready`

```text
Hi {{1}}, a new version of {{2}} is ready for your review: {{3}}. Please send your feedback {{4}}. Tap the button to open it.
```

Samples: `{{1}}` Asha; `{{2}}` Lumen film; `{{3}}` Lighting V3; `{{4}}` by Tue 2 Dec

### `xp_plan_ready`

```text
Hi {{1}}, the studio has sent the plan for {{2}}. Please check the dates and confirm it {{3}}. Tap the button to open it.
```

Samples: `{{1}}` Asha; `{{2}}` Lumen film; `{{3}}` by Fri 4 Dec

### `xp_date_change_request`

```text
Hi {{1}}, the studio would like to move {{2}} in {{3}} from {{4}} to {{5}}. The reason given: {{6}}. Please answer {{7}}. Tap the button to approve or decline the new date.
```

Samples: `{{1}}` Asha; `{{2}}` Lighting review; `{{3}}` Lumen film; `{{4}}` Fri 12 Dec; `{{5}}` Mon 15 Dec; `{{6}}` The new pack shots arrived late.; `{{7}}` by Fri 4 Dec

### `xp_extra_round_decided`

```text
Hi {{1}}, your request for an extra review round on {{2}} in {{3}} was {{4}}. The details are in the portal.
```

Samples: `{{1}}` Asha; `{{2}}` Lighting; `{{3}}` Lumen film; `{{4}}` approved

### `xp_finals_ready`

```text
Hi {{1}}, the final files for {{2}} are ready to download: {{3}}. Tap the button to open them.
```

Samples: `{{1}}` Asha; `{{2}}` Lumen film; `{{3}}` Final 1

### `xp_finals_withdrawn`

```text
Hi {{1}}, the studio took back {{2}} in {{3}}. Reason: {{4}}. Your studio contact can tell you more.
```

Samples: `{{1}}` Asha; `{{2}}` Final 1; `{{3}}` Lumen film; `{{4}}` A frame was missing in the 4K master

### `xp_recorded_for_you`

```text
Added by the studio: {{1}}, agreed {{2}}, {{3}}. Note from the studio: "{{4}}". If this isn't right, reply to the studio.
```

Samples: `{{1}}` approval of the plan for Lumen film; `{{2}}` on a call; `{{3}}` Tue 2 Dec; `{{4}}` Asha confirmed all dates on the Monday call

### `xp_studio_note`

```text
Hi {{1}}, you have a new note from the studio about {{2}}. The note says: "{{3}}". Tap the button to see your project.
```

Samples: `{{1}}` Asha; `{{2}}` Lumen film; `{{3}}` Lighting moves to Monday because of the holiday

### `xp_reminder`

```text
Hi {{1}}, a friendly reminder about {{2}}: {{3}}, {{4}}. Tap the button to open the portal.
```

Samples: `{{1}}` Asha; `{{2}}` Lumen film; `{{3}}` your feedback on Lighting V3; `{{4}}` 2 working days late, your delivery may move

`{{4}}` is worded on the day of sending: `due Mon 7 Dec` before the last day, `last day, until 18:00 IST` on it, then `2 working days late` (`1 working day late`), with `, your delivery may move` only when the client agreed to a delivery date. The template itself does not change.

### `xp_feedback_arrived`

```text
Feedback for {{1}}: round {{2}} on {{3}} arrived with {{4}}. Tap the button to open the review.
```

Samples: `{{1}}` Lumen film; `{{2}}` 2; `{{3}}` Lighting V3; `{{4}}` 9 changes

### `xp_client_approved`

```text
Hi {{1}}, good news: the client approved {{2}} in {{3}}. Tap the button to see it.
```

Samples: `{{1}}` Lena; `{{2}}` Lighting V3; `{{3}}` Lumen film

### `xp_extra_round_requested`

```text
Extra round asked in {{1}}: the client sent round {{2}} on {{3}}, over the limit of {{4}}. Please approve or decline it.
```

Samples: `{{1}}` Lumen film; `{{2}}` 4; `{{3}}` Lighting; `{{4}}` 3

### `xp_plan_confirmed`

```text
Plan confirmed in {{1}}: {{2}} confirmed the plan on {{3}}. Tap the button to see it.
```

Samples: `{{1}}` Lumen film; `{{2}}` Asha; `{{3}}` Tue 2 Dec

### `xp_date_change_approved`

```text
Date change approved in {{1}}: the client agreed to move {{2}} to {{3}}. Tap the button to see the new date.
```

Samples: `{{1}}` Lumen film; `{{2}}` Lighting review; `{{3}}` Mon 15 Dec

### `xp_date_change_declined`

```text
Date change declined in {{1}}: the client did not agree to move {{2}} to {{3}}. The date stays as it was. Tap the button to see the project.
```

Samples: `{{1}}` Lumen film; `{{2}}` Lighting review; `{{3}}` Mon 15 Dec

### `xp_assigned`

```text
New work in {{1}}: {{2}} assigned to you. Tap the button to see your list.
```

Samples: `{{1}}` Lumen film; `{{2}}` 3 client changes on Lighting

### `xp_admin_alert`

```text
Hi {{1}}, the Xperienz studio portal needs a look: {{2}}. {{3}} Tap the button to open the admin pages.
```

Samples: `{{1}}` Lena; `{{2}}` Backups failing; `{{3}}` The nightly backup has failed twice in a row.

### `xp_client_ready`

```text
Hi {{1}}, {{2}} has finished commenting on {{3}} in {{4}}. Tap the button to read the comments and send them to the studio.
```

Samples: `{{1}}` Riya; `{{2}}` Dev; `{{3}}` Hero film V1; `{{4}}` Lumen film

### `xp_qc_request`

```text
Hi {{1}}, {{2}} asks you to check {{3}} in {{4}}. Tap the button to open it.
```

Samples: `{{1}}` Meera; `{{2}}` Arjun Mehta; `{{3}}` Film, Draft 2; `{{4}}` Lumen film

### `xp_qc_answer`

```text
Hi {{1}}, the QC of {{2}} in {{3}} is done: {{4}}. Tap the button to open it.
```

Samples: `{{1}}` Arjun; `{{2}}` Film, Draft 2; `{{3}}` Lumen film; `{{4}}` passed by Meera Nair

`{{4}}` is `passed by Meera Nair` or `needs work, says Meera Nair`.

### `xp_test`

```text
Hi {{1}}, this is a test message from the Xperienz studio portal. If you can read it, messages reach you here. Tap the button to open your notification settings.
```

Samples: `{{1}}` Asha
