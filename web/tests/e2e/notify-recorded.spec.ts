/**
 * Plan 7 S2: what the studio's recorded decisions and withdrawn finals say to people. No
 * notifier service runs in the browser stack: the tests drain the engine through
 * `POST /api/test/notify/drain` and read the captured messages from
 * `GET /api/test/notify/sent`. (The bell's list belongs to S5; these specs read the captured
 * emails and WhatsApp messages, which carry the same words.)
 */
import {
  expect,
  test,
  type APIRequestContext,
  type Page,
} from "@playwright/test";
import { API, WEB } from "./stack";
import { wakingHours } from "./review-helpers";

test.use({ baseURL: WEB });

interface Seed {
  admin_email: string;
  lead_email: string;
  client_email: string;
  project_visible: string;
}
interface SentEmail {
  to: string;
  subject: string;
  text: string;
  html: string | null;
}
interface SentWhatsApp {
  to: string;
  template: string;
  body: string[];
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
  const res = await request.post(`${API}/api/test/seed`);
  expect(res.ok(), "the test seed must succeed").toBeTruthy();
  seed = await res.json();
});

async function signInAs(page: Page, email: string) {
  const res = await page.request.post("/api/test/sign-in-as", {
    data: { email },
  });
  expect(res.status()).toBe(204);
}

async function drain(request: APIRequestContext) {
  const res = await request.post(`${API}/api/test/notify/drain`, { data: { now: wakingHours() } });
  expect(res.ok(), `drain: ${await res.text()}`).toBeTruthy();
}

async function sent(request: APIRequestContext, to: string) {
  const res = await request.get(
    `${API}/api/test/notify/sent?to=${encodeURIComponent(to)}`,
  );
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as {
    emails: SentEmail[];
    whatsapp: SentWhatsApp[];
  };
}

/** A phone no earlier test used (the fake senders keep messages across tests). */
function freshPhone() {
  return `+9198${String(Math.floor(Math.random() * 1e8)).padStart(8, "0")}`;
}

const recordDialog = (page: Page) => page.locator('[role="dialog"].record');

test("lead_records_plan_client_gets_on_your_behalf", async ({
  page,
  request,
}) => {
  // The client lead has a phone and has seen the WhatsApp notice.
  const phone = freshPhone();
  const informed = await request.post(`${API}/api/test/notify/informed`, {
    data: { email: seed.client_email, phone },
  });
  expect(informed.ok()).toBeTruthy();

  // A sent plan the client could confirm; the Lead records it instead (a call).
  await signInAs(page, seed.lead_email);
  const fx = await page.request.post(`${API}/api/test/decisions-fixture`, {
    data: { project_id: seed.project_visible, state: "sent" },
  });
  expect(fx.ok()).toBeTruthy();
  await page.goto(`/projects/${seed.project_visible}`);
  await page.locator("html[data-hydrated]").waitFor();
  await page
    .getByRole("region", { name: "Plan" })
    .getByRole("button", { name: "Record the client's confirmation" })
    .click();
  const dialog = recordDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole("radio", { name: "Call" }).check();
  await dialog
    .getByLabel("Note for the record")
    .fill("Riya agreed the dates on the Monday call.");
  await dialog.getByRole("button", { name: "Record confirmation" }).click();
  await expect(dialog).toBeHidden();

  await drain(request);

  // The client hears the exact sentence, on email and WhatsApp, and never the recorder.
  const client = await sent(request, seed.client_email);
  const mail = client.emails.find((m) =>
    /recorded on your behalf/.test(m.subject),
  );
  expect(mail, "an email to the client").toBeTruthy();
  expect(mail!.text).toMatch(
    /Recorded on your behalf: confirmation of the plan for .+, agreed on a call, \w{3} \d{1,2} \w{3}\. Note from the studio: "Riya agreed the dates on the Monday call\."\. If this isn't right, reply to the studio\./,
  );
  for (const text of [mail!.subject, mail!.text, mail!.html ?? ""]) {
    expect(text).not.toContain("Lena");
  }
  const wa = (await sent(request, phone)).whatsapp.find(
    (m) => m.template === "xp_recorded_for_you",
  );
  expect(wa, "a WhatsApp message to the client").toBeTruthy();
  expect(wa!.body).toHaveLength(4);
  expect(wa!.body.join(" ")).not.toContain("Lena");

  // The other person who can record decisions is told who recorded it.
  const admin = await sent(request, seed.admin_email);
  expect(
    admin.emails.some((m) =>
      /Lena recorded the client's confirmation of the plan for .+ \(agreed on a call, /.test(
        m.subject,
      ),
    ),
  ).toBeTruthy();
  // ...and only once: no second "client confirmed" message for the same decision.
  expect(
    admin.emails.filter((m) =>
      /confirmed the plan|confirmation was recorded/.test(m.subject),
    ),
  ).toHaveLength(0);

  // The recorder is not told about their own action.
  const lead = await sent(request, seed.lead_email);
  expect(lead.emails.filter((m) => /recorded/.test(m.subject))).toHaveLength(0);

  // Draining again says nothing more.
  await drain(request);
  expect(
    (await sent(request, seed.client_email)).emails.filter((m) =>
      /recorded on your behalf/.test(m.subject),
    ),
  ).toHaveLength(1);
});

test("withdrawn_final_notifies_downloaders", async ({ page, request }) => {
  await signInAs(page, seed.lead_email);
  const fx = await page.request.post(`${API}/api/test/decisions-fixture`, {
    data: { project_id: seed.project_visible, state: "released_final" },
  });
  expect(fx.ok()).toBeTruthy();
  const version = (await fx.json()).version_id as string;
  // The release itself told the client their finals were ready; start from a clean slate.
  await drain(request);
  const before = (await sent(request, seed.client_email)).emails.length;

  const res = await page.request.post(
    `/api/projects/${seed.project_visible}/versions/${version}/withdraw`,
    {
      data: { reason: "A frame was missing in the master" },
    },
  );
  expect(res.status()).toBe(204);
  await drain(request);

  const emails = (await sent(request, seed.client_email)).emails;
  expect(emails.length).toBe(before + 1);
  const mail = emails.find((m) => /the studio took back/.test(m.subject));
  expect(mail, 'a "took back" email').toBeTruthy();
  expect(mail!.text).toContain("A frame was missing in the master");
  expect(mail!.text).not.toContain("Lena");
});
