/**
 * The 23 Dec site audit's fixes on the lead page (section A, items 5, 17 and 18):
 *
 * - Enter on a status button that is not chosen chose nothing and saved the status chosen before
 *   (with "Call back" chosen, Tab to "Not interested", Enter saved "Call back"): now Enter there
 *   chooses that status, and only Enter on the chosen one (or Ctrl+Enter) saves;
 * - Close on the outcome form threw away what was typed without asking: it now asks first, as
 *   Escape never closes then;
 * - a lead who replied had no way to be marked answered from the lead page: its reply banner has
 *   Done.
 *
 * WhatsApp is the fake sender; the webhook is signed with the e2e app secret (see
 * `sales-inbox.spec.ts`). Nothing leaves this machine (`localOnly`).
 *
 * From web/:  npx playwright test sales-audit-today
 */
import { expect, test, type APIRequestContext } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { hydrated, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 90_000 });

const E2E_META_SECRET = 'e2e-only-meta-app-secret-0123456789abcdef';

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

/** Meta sends a text from `phone` (E.164) to the shared number, signed as Meta signs it. */
async function incoming(request: APIRequestContext, phone: string, text: string) {
	const body = JSON.stringify({
		object: 'whatsapp_business_account',
		entry: [
			{
				changes: [
					{
						field: 'messages',
						value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.audit.${Date.now()}`, type: 'text', text: { body: text } }] }
					}
				]
			}
		]
	});
	const signature = `sha256=${createHmac('sha256', E2E_META_SECRET).update(body).digest('hex')}`;
	const res = await request.post(`${API}/api/hooks/whatsapp`, {
		data: body,
		headers: { 'content-type': 'application/json', 'x-hub-signature-256': signature }
	});
	expect(res.status()).toBe(200);
}

test('Enter on a status that is not chosen chooses it and saves nothing', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const before = await page.getByTestId('timeline-entry').count();
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await expect(form).toBeVisible();
	const statuses = form.locator('[data-status]');
	await statuses.nth(0).click();
	await expect(statuses.nth(0)).toHaveAttribute('aria-pressed', 'true');
	// The next status, reached by Tab, and Enter: it is chosen; nothing is saved.
	await statuses.nth(1).focus();
	await page.keyboard.press('Enter');
	await expect(statuses.nth(1)).toHaveAttribute('aria-pressed', 'true');
	await expect(statuses.nth(0)).toHaveAttribute('aria-pressed', 'false');
	await expect(form).toBeVisible();
	await expect(page.getByText('Outcome saved')).toHaveCount(0);
	await expect(page.getByTestId('timeline-entry')).toHaveCount(before);
});

test('Close asks before it throws away a typed outcome, and closes an empty one at once', async ({ page }) => {
	const p = mine()[1];
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const form = page.getByTestId('outcome-form');
	const ask = page.getByRole('dialog', { name: 'Close without saving?' });

	await page.getByTestId('log-outcome').click();
	await expect(form).toBeVisible();
	await form.getByTestId('outcome-close').first().click();
	await expect(form).toHaveCount(0);
	await expect(ask).toHaveCount(0);

	await page.getByTestId('log-outcome').click();
	await form.locator('[data-status]').first().click();
	await form.getByTestId('wrapup-remark').fill('Asked for the price list');
	await form.getByTestId('outcome-close').first().click();
	await expect(ask).toBeVisible();
	await ask.getByRole('button', { name: 'Keep editing' }).click();
	await expect(form).toBeVisible();
	await expect(form.getByTestId('wrapup-remark')).toHaveValue('Asked for the price list');
	await form.getByTestId('outcome-close').first().click();
	await ask.getByRole('button', { name: 'Close without saving' }).click();
	await expect(form).toHaveCount(0);
});

test("a reply waiting on the lead is said at the top of the lead page, and Done clears it @integration", async ({ page, request }) => {
	const p = mine()[2];
	await incoming(request, p.phone, 'Please call me after lunch');
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const banner = page.getByTestId('reply-banner');
	await expect(banner).toContainText('Replied on WhatsApp');
	await expect(banner).toContainText('Please call me after lunch');
	await banner.getByTestId('reply-done').click();
	await expect(page.getByTestId('reply-banner')).toHaveCount(0);
	// Gone from Today's Replied too.
	const body = (await page.evaluate(() => fetch('/api/sales/today').then((r) => r.json()))) as {
		sections: { key: string; items: { person_id: string }[] }[];
	};
	const replied = body.sections.find((s) => s.key === 'replied');
	expect(replied?.items.some((i) => i.person_id === p.id) ?? false).toBe(false);
});
