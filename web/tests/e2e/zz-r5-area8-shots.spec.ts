/** TEMPORARY (round 5, area 8): screenshots and measurements of the fixed sales screens. Deleted before the final commit. */
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { hydrated, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });
test.describe.configure({ timeout: 300_000 });

const DESKTOP = { width: 1366, height: 768 };
const PHONE = { width: 390, height: 844 };
const notes: string[] = [];
const note = (s: string) => {
	notes.push(s);
	console.log('[a8]', s);
	mkdirSync('test-results/a8', { recursive: true });
	writeFileSync('test-results/a8/notes.txt', notes.join('\n'));
};
const shot = async (page: Page, name: string, fullPage = false) => {
	await page.waitForTimeout(350);
	await page.screenshot({ path: `test-results/a8/${name}.png`, fullPage });
};
const box = async (page: Page, sel: string) => {
	const b = await page.locator(sel).first().boundingBox().catch(() => null);
	return b ? `${Math.round(b.x)},${Math.round(b.y)} ${Math.round(b.width)}x${Math.round(b.height)}` : 'none';
};

const SECRET = 'e2e-only-meta-app-secret-0123456789abcdef';
async function incoming(request: APIRequestContext, phone: string, text: string) {
	const body = JSON.stringify({
		object: 'whatsapp_business_account',
		entry: [{ changes: [{ field: 'messages', value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.a8.${Date.now()}`, type: 'text', text: { body: text } }] } }] }]
	});
	const signature = `sha256=${createHmac('sha256', SECRET).update(body).digest('hex')}`;
	await request.post(`${API}/api/hooks/whatsapp`, { data: body, headers: { 'content-type': 'application/json', 'x-hub-signature-256': signature } });
}

let f: SalesFixture;
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

test('rep: lead page, outcome form, brief, banner, leads', async ({ page, request }) => {
	const [a, b, c] = mine();
	await signInAs(page, f.rep_a.email);
	const before = (await (await page.request.get(`/api/sales/people/${a.id}`)).json()) as { updated_at: string };
	await page.request.patch(`/api/sales/people/${a.id}`, { data: { updated_at: before.updated_at, name: 'Maximilian Alexander Konstantin von Hohenzollern-Sigmaringen' } });
	await incoming(request, c.phone, 'Is Thursday good for a call?');

	// Long name, desktop.
	await page.setViewportSize(DESKTOP);
	await page.goto(`/sales/people/${a.id}`);
	await hydrated(page);
	note(`h1 desktop: ${await box(page, '.lead h1')} title=${await page.locator('.lead h1').getAttribute('title')}`);
	await shot(page, 'lead-long-d');
	// Outcome: Answered, Call back (M5, S13).
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await card.getByTestId('toggle-connected').click();
	await card.getByTestId('status-CB').click();
	await shot(page, 'outc-d-cb');
	note(`desktop heights: status ${await box(page, '[data-testid="status-CB"]')}, chip ${await box(page, '[data-testid="outcome-form"] [data-testid="chip-Tomorrow"]')}, call ${await box(page, '[data-testid="next-action-fields"] button')}`);
	note(`composer visible with card: ${await page.getByTestId('note-text').isVisible()}`);
	await page.mouse.wheel(0, 2000);
	await shot(page, 'outc-d-cb-scrolled');
	// No answer, Call back on.
	await card.getByTestId('toggle-no-answer').click();
	await card.getByTestId('call-back-on').click();
	await card.getByTestId('callback').getByTestId('chip-Tomorrow').click();
	note(`desktop no-answer line: ${await card.getByTestId('no-answer-line').textContent()}`);
	note(`desktop others: ${await box(page, '[data-testid="call-again"]')} | ${await box(page, '[data-testid="whatsapp-instead"]')} | ${await box(page, '[data-testid="call-back-on"]')}`);
	await shot(page, 'outc-d-noanswer-cb');
	await card.getByTestId('didnt-call').click();

	// Activity message times (S11), desktop.
	await page.goto(`/sales/people/${c.id}`);
	await hydrated(page);
	await page.getByTestId('activity').scrollIntoViewIfNeeded();
	await shot(page, 'activity-msg-d');

	// Today (S2).
	await page.goto('/sales/today');
	await hydrated(page);
	note(`today reason: ${await page.getByTestId('row-reason').first().textContent().catch(() => 'none')}`);
	await shot(page, 'today-d');

	// Leads empty search (S10), desktop.
	await page.goto('/sales/people');
	await hydrated(page);
	await page.getByTestId('people-search').fill('zzzzqq');
	await expect(page.getByTestId('table-empty')).toBeVisible();
	await shot(page, 'people-empty-d');
	await page.getByTestId('clear-search').click();
	note(`after clear: search="${await page.getByTestId('people-search').inputValue()}" focused=${await page.getByTestId('people-search').evaluate((e) => e === document.activeElement)}`);

	// Phone.
	await page.setViewportSize(PHONE);
	await page.goto(`/sales/people/${a.id}`);
	await hydrated(page);
	await shot(page, 'lead-long-m');
	for (const id of ['person-edit', 'brief-book', 'set-next-action-open']) note(`phone brief ${id}: ${await box(page, `[data-testid="${id}"]`)}`);
	await shot(page, 'lead-brief-m', true);
	await page.getByTestId('call-main').click();
	const sheet = page.getByTestId('outcome-form');
	await sheet.getByTestId('toggle-connected').click();
	await sheet.getByTestId('status-MS').click();
	note(`phone status MS: ${await box(page, '[data-testid="status-MS"]')} pad=${await sheet.getByTestId('status-MS').evaluate((e) => getComputedStyle(e).paddingLeft)}`);
	await shot(page, 'outc-m-answered-ms');
	await sheet.getByTestId('toggle-no-answer').click();
	await sheet.getByTestId('call-back-on').click();
	note(`phone others: ${await box(page, '[data-testid="call-again"]')} | ${await box(page, '[data-testid="whatsapp-instead"]')} | ${await box(page, '[data-testid="call-back-on"]')}`);
	await sheet.getByTestId('call-back-on').scrollIntoViewIfNeeded();
	await shot(page, 'outc-m-callback');

	// Not logged banner (S15): the call is pending, another page.
	await page.goto('/sales/people');
	await hydrated(page);
	note(`phone banner: ${await box(page, '[data-testid="wrapup-banner"]')} text="${await page.getByTestId('wrapup-banner').innerText().catch(() => '')}"`);
	note(`phone search placeholder: ${await page.getByTestId('people-search').getAttribute('placeholder')}`);
	await shot(page, 'people-banner-m');
	void b;
});

test('rep: needs-email card and sheet on a phone', async ({ page }) => {
	const [p, q] = mine();
	await signInAs(page, f.rep_a.email);
	for (const one of [p, q]) await page.request.post(`/api/sales/people/${one.id}/status`, { data: { code: 'DC' } });
	await page.setViewportSize(PHONE);
	await page.goto('/sales/today');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await shot(page, 'needs-m-pill');
	note(`pill bg: ${await card.getByTestId('needs-email-pill').evaluate((e) => getComputedStyle(e).backgroundColor).catch(() => 'no pill')}`);
	await card.getByTestId('needs-email-pill').click();
	await card.getByTestId('needs-email-show').click();
	const sheet = page.getByRole('dialog');
	const row = sheet.locator(`[data-person="${p.id}"]`);
	note(`input x ${await box(page, `[data-person="${p.id}"] [data-testid="needs-email-input"]`)} wont ${await box(page, `[data-person="${p.id}"] [data-testid="needs-email-wont-share"]`)}`);
	await shot(page, 'needs-m-open');
	await row.getByTestId('needs-email-wont-share').click();
	note(`noted toasts: ${await page.getByTestId('toast').count()}`);
	await shot(page, 'needs-m-noted');
});

test('manager: leads table at 1366, bulk change status at 1366 and 390', async ({ page }) => {
	await signInAs(page, f.lead.email);
	// One lead with nobody on it.
	note(`unassigned in fixture: ${f.people.filter((x) => !x.owner_id).length}`);
	if (!f.people.some((x) => !x.owner_id)) {
		const r = await page.request.post('/api/sales/assign', { data: { person_ids: [f.people[f.people.length - 1].id], company_ids: [], to: null } });
		note(`unassign: ${r.status()} ${await r.text()}`);
	}
	await page.setViewportSize(DESKTOP);
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	const widths = await page.locator('[role="columnheader"][data-col]').evaluateAll((hs) => hs.map((h) => `${h.getAttribute('data-col')}=${Math.round(h.getBoundingClientRect().width)}`));
	note(`manager columns: ${widths.join(' ')}`);
	const cut = await page.locator('[data-col="owner"]').evaluateAll((cs) => cs.filter((c) => c.scrollWidth > c.clientWidth + 1).map((c) => c.textContent?.trim()));
	note(`owner cells cut: ${JSON.stringify(cut)}`);
	const sideways = await page.evaluate(() => {
		const g = document.querySelector('[role="grid"]')?.parentElement;
		return g ? g.scrollWidth - g.clientWidth : -1;
	});
	note(`table sideways: ${sideways}`);
	await shot(page, 'manager-people-d');
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await page.getByTestId('bulk-status').click();
	await shot(page, 'bulk-status-d');

	await page.setViewportSize(PHONE);
	await page.goto('/sales/people');
	await hydrated(page);
	const select = page.getByRole('button', { name: /^Select$/ });
	if (await select.count()) await select.first().click();
	await page.getByTestId('pick-row').nth(0).check().catch(() => null);
	await page.getByTestId('pick-row').nth(1).check().catch(() => null);
	await shot(page, 'bulk-bar-m');
	if (await page.getByTestId('bulk-status').count()) {
		await page.getByTestId('bulk-status').click();
		note(`phone bulk: bar ${await box(page, '[data-testid="bulk-bar"]')} panel ${await box(page, '.ui-popover')}`);
		await shot(page, 'bulk-status-m');
	}
});

// CI keeps test-results only when a test fails: this one fails on purpose, last.
test('zz keep the artifact', async () => {
	expect(false, 'fails on purpose so the screenshots are uploaded').toBe(true);
});
