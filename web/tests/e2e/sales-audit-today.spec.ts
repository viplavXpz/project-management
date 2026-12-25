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
	// Every save of an outcome this page sends (round-2 tc #10: a save refused or landing late
	// went unseen by "no toast, no new timeline entry").
	const isSave = (method: string, url: string) =>
		method === 'POST' && /\/api\/sales\/people\/[^/]+\/(wrap-up|status)$/.test(new URL(url).pathname);
	const saves: string[] = [];
	page.on('request', (r) => {
		if (isSave(r.method(), r.url())) saves.push(r.url());
	});
	const before = await page.getByTestId('timeline-entry').count();
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await expect(form).toBeVisible();
	// Two quick statuses that save with nothing more to fill in (no date, no email): had Enter
	// saved the one chosen before, the save would have gone through.
	const ni = form.getByTestId('status-NI');
	const fok = form.getByTestId('status-FOK');
	await ni.click();
	await expect(ni).toHaveAttribute('aria-pressed', 'true');
	// Another status, reached by Tab, and Enter: it is chosen; nothing is saved.
	await fok.focus();
	await page.keyboard.press('Enter');
	// The step ends on what the page shows (no fixed wait): FOK chosen, NI not, the form open.
	await expect(fok).toHaveAttribute('aria-pressed', 'true');
	await expect(ni).toHaveAttribute('aria-pressed', 'false');
	await expect(form).toBeVisible();
	await expect(page.getByText('Outcome saved')).toHaveCount(0);
	await expect(page.getByTestId('timeline-entry')).toHaveCount(before);
	// Checked once more just before the real save, so a late save from the first Enter (a
	// debounce, a slow hydrate) is caught as well (round 3, 9.7).
	expect(saves, 'Enter on a status that was not chosen sends no save').toEqual([]);
	// Enter on the chosen one saves it, once.
	const saved = page.waitForResponse((r) => isSave(r.request().method(), r.url()));
	await fok.focus();
	await page.keyboard.press('Enter');
	expect((await saved).ok()).toBe(true);
	await expect(page.getByText('Outcome saved')).toBeVisible();
	await expect.poll(() => page.getByTestId('timeline-entry').count()).toBeGreaterThan(before);
	expect(saves, 'one Enter, one save').toHaveLength(1);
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
