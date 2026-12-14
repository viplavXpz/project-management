/**
 * Plan 7 S3: the admin notification page and one-click unsubscribe.
 *
 * - An Admin sees that notification email is paused, and resumes it.
 * - A Lead (no settings or users permission) gets the plain not-found page.
 * - The unsubscribe page stops one category by email without signing anyone in.
 *
 * Written, type-checked and NOT run by the S3 agent: the plan's one verification pass runs it.
 */
import { expect, test, type Page } from "@playwright/test";
import { API, WEB } from "./stack";

test.use({ baseURL: WEB });

interface Seed {
  admin_email: string;
  lead_email: string;
  client_email: string;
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

test("admin_sees_paused_email_and_resumes", async ({ page, request }) => {
  const paused = await request.post(`${API}/api/test/notify/pause-email`, {
    data: { reason: "10 of 200 emails bounced in 30 days (5.0%)" },
  });
  expect(paused.ok()).toBeTruthy();

  await signInAs(page, seed.admin_email);
  // The old address lands on Health, at its messages part (R3).
  await page.goto("/admin/notifications");
  await expect(page).toHaveURL(/\/settings\/health#notifications$/);
  await page.locator("html[data-hydrated]").waitFor();
  const banner = page
    .getByTestId("problem-row")
    .filter({ hasText: "Notification email is paused" });
  await expect(banner).toBeVisible();
  await expect(banner).toContainText("10 of 200 emails bounced");
  await expect(banner).toContainText("Sign-in codes are not affected");

  await banner.getByRole("button", { name: /Resume email/ }).click();
  // Resuming asks first: more bounces pause it again.
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("more bounces pause it again");
  await dialog.getByRole("button", { name: "Resume email" }).click();

  await expect(
    page.getByTestId("problem-row").filter({ hasText: "Notification email is paused" }),
  ).toBeHidden();
  // The old address opened the details at the messages part (R3): they are open already.
  await expect(page.getByTestId("health-details")).toBeVisible();
  await expect(page.getByTestId("bounce-sentence")).toBeVisible();
  // The page keeps showing the people list to an Admin (users.manage).
  await expect(page.getByTestId("people-none")).toBeVisible();
});

test("lead_cannot_open_the_notification_admin_page", async ({ page }) => {
  await signInAs(page, seed.lead_email);
  const res = await page.goto("/settings/health/notifications");
  expect(res?.status()).toBe(404);
});

test("unsubscribe_page_mutes_category", async ({ page, request }) => {
  const link = await request.get(
    `${API}/api/test/notify/unsubscribe-link?email=${encodeURIComponent(seed.client_email)}&category=reviews`,
  );
  expect(link.ok()).toBeTruthy();
  const { path, api_path } = (await link.json()) as {
    path: string;
    api_path: string;
  };

  // Not signed in: the page asks, and a click stops that one category.
  await page.goto(path);
  await page.locator("html[data-hydrated]").waitFor();
  await expect(
    page.getByRole("heading", { name: "Stop review emails?" }),
  ).toBeVisible();
  await page.getByTestId("unsub-button").click();
  await expect(page.getByTestId("unsub-done")).toBeVisible();

  // The same link posted by a mail client (one click) is accepted too, and a damaged one is not.
  const again = await request.post(`${API}${api_path}`);
  expect(again.status()).toBe(204);
  const broken = await request.post(`${API}${api_path.replace(/t=./, (m) => (m === "t=x" ? "t=y" : "t=x"))}`);
  expect(broken.status()).toBe(404);

  // A damaged link says so at once, with nothing to click.
  const bad = await page.goto(path.replace(/t=./, (m) => (m === "t=x" ? "t=y" : "t=x")));
  expect(bad?.status()).toBe(200);
  await expect(page.getByTestId("unsub-invalid")).toBeVisible();
});
