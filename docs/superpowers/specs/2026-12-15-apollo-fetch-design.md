# Apollo: find numbers and emails: design

15 Dec 2026. Status: for the owner's approval.

## Why

Reps import leads from saved Apollo lists. Today the portal only reads what the list already
holds; finding a lead's number or email means going back into Apollo and revealing it there.
The owner wants the portal to fetch them.

## Owner's decisions (15 Dec)

- A **"Find numbers and emails"** button, on an Apollo list's import and on selected leads, that
  shows the **credit cost before you confirm**.
- **Leads that already have a number or an email are skipped** for that part (some leads arrive
  with them).
- Emails at once; **phone numbers arrive a few minutes later**, and the lead says "Number on its
  way" meanwhile.

## How Apollo does it (checked 15 Dec against Apollo's documentation)

- `POST /api/v1/people/bulk_match`: up to 10 people per request, matched by the Apollo id the
  import kept (`sales_people.apollo_id`).
- Emails come back in the answer.
- Phone numbers need `reveal_phone_number=true` and a `webhook_url`: Apollo answers at once,
  then sends the numbers to that address minutes later. (A polling alternative exists; the
  webhook is simpler and needs no timer.)
- Cost: an email is 1 credit. A phone number is about 8 credits, charged only when one is found.
  Legacy plans may differ, so the rates are a setting.

## Goals

1. One button, two places:
   - the import page of an Apollo list ("for this list's leads");
   - the People table's bulk bar ("for the selected leads").

   Only leads with an Apollo id count.
2. Before anything is spent, a dialog: "12 leads have no email, 30 have no number. Up to 12
   email credits and 240 phone credits (Apollo charges only for what it finds)." The buttons are
   **Find both**, **Emails only** and Cancel.
3. Nothing is fetched twice:
   - a lead with an email is skipped for email;
   - a lead with a valid number is skipped for numbers;
   - a lead already waiting for a number is skipped.
4. What comes back:
   - **an email** fills an empty email (never replaces one);
   - **a number** is added to the lead's numbers, and becomes the main number only if the lead
     had none.

   Each lead gets one history line: "Found through Apollo: email" or "Found through Apollo:
   number".
5. While a number is on its way, the lead's Details tab says "Number on its way from Apollo". If
   none arrives within 24 hours, it says "Apollo found no number" and the wait ends.

## Non-goals

- No automatic fetching on import (the owner chose the button).
- No "waterfall" enrichment (it costs more).
- No leads that came from a file rather than Apollo.

## Rules (my calls, correct any)

- **Who may press it:** the people who may import (the sales lead and Admins, `sales.import`).
  Reps cannot spend credits.
- **A cap per press:** at most 500 leads; the dialog says when a selection is larger.
- **The webhook address** carries a secret per request: `/api/sales/apollo/numbers/{token}`.
  - Apollo does not sign its webhooks, so the token is the check.
  - Each token is single-use and expires after 24 hours.
  - It only ever adds numbers to the leads of that request.
- **It runs as a background job,** in batches of 10, so a big press never holds a page open. The
  import page shows "Finding numbers and emails… 30 of 42".
- **Apollo errors:**
  - out of credits: the job stops, and the page says "Apollo is out of credits";
  - a refused key: "Check the Apollo key".
- **Tests use the fake Apollo:** no test calls Apollo. The fake is extended to answer
  `bulk_match` and to deliver a webhook.

## Approaches

1. **Webhook (chosen):** Apollo calls us when numbers are ready. Simplest, no timers. It needs
   the live site to be reachable from Apollo, which it is.
2. **Polling:** a job asks Apollo every minute with the request id. It works without a public
   address, but adds a timer and more calls.
3. **Emails only:** cheapest and instant. Rejected: the owner chose both.

## Left to the builder

Table and column names (a `sales_apollo_requests` row per request: token hash, people, state,
expiry), the job's name, and exact layout.
