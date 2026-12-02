/**
 * Plan 7 S4: a client reminder reaches the client and opens the review. Written, not run here
 * (one browser pass per plan). The drain endpoint runs the day's scans at the given instant.
 */
import { expect, test, type APIRequestContext } from "@playwright/test";
import { API, WEB } from "./stack";
import { reviewFixture, seed, signInAs } from "./review-helpers";

test.use({ baseURL: WEB });

interface SentWhatsApp {
  template: string;
  body: string[];
  url_suffix: string | null;
}

async function drainAt(request: APIRequestContext, now: string) {
  const res = await request.post(`${API}/api/test/notify/drain`, {
    data: { now, scan: true },
  });
  expect(res.ok(), `drain: ${await res.text()}`).toBeTruthy();
}

test("client_reminder_lands_on_review", async ({ page, request }) => {
  await seed(request);
  const f = await reviewFixture(request, { state: "shared" });
  const client = f.client_lead!;
  const phone = `+9198${String(Math.floor(Math.random() * 1e8)).padStart(8, "0")}`;
  const informed = await request.post(`${API}/api/test/notify/informed`, {
    data: { email: client.email, phone },
  });
  expect(informed.ok()).toBeTruthy();

  // Walk the next days at 09:31 IST (04:01 UTC); the review's day-before reminder appears on
  // exactly one of them (it says "due tomorrow", or the date when a weekend or holiday sits between).
  let wa: SentWhatsApp[] = [];
  for (let n = 0; n < 10 && wa.length === 0; n++) {
    const day = new Date(Date.now() + n * 86_400_000)
      .toISOString()
      .slice(0, 10);
    await drainAt(request, `${day}T04:01:00Z`);
    // The day's reminders are held 5 minutes to gather into one message: deliver them the same
    // day (a notifier that runs all day does), so each says the day it was sent on.
    await drainAt(request, `${day}T04:11:00Z`);
    const res = await request.get(
      `${API}/api/test/notify/sent?to=${encodeURIComponent(phone)}`,
    );
    wa = (await res.json()).whatsapp.filter(
      (m: SentWhatsApp) =>
        m.template === "xp_reminder" && m.body[3].startsWith("due "),
    );
  }
  expect(wa).toHaveLength(1);
  const notice = wa[0].url_suffix!;
  expect(notice).toMatch(/^[0-9a-f-]{36}$/);

  await signInAs(page, client.email);
  await page.goto(`/n/${notice}`);
  await expect(page).toHaveURL(new RegExp(`/projects/.+/versions/.+`));
});
