/** TEMPORARY: round-3 area 7 screenshots. Deleted before the final commit. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.setTimeout(180_000);

let f: SalesFixture;
const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok()).toBeTruthy();
	f = await salesFixture(request);
});

async function shot(page: Page, name: string, full = false) {
	await page.waitForTimeout(400);
	await page.screenshot({ path: `test-results/r3-area7/${name}.png`, fullPage: full });
}
async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
	await page.waitForTimeout(600);
}
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);
const ist = (plus: number) => {
	const d = new Date(Date.now() + plus * 86_400_000);
	return d.toLocaleDateString('en-CA', { timeZone: 'Asia/Kolkata' });
};

async function dates(page: Page) {
	for (const [i, p] of mine().slice(0, 4).entries()) {
		const detail = await (await page.request.get(`/api/sales/people/${p.id}`)).json();
		await page.request.patch(`/api/sales/people/${p.id}`, {
			data: { updated_at: detail.updated_at, follow_up_on: ist(i + 1), ...(i === 1 ? { follow_up_action: 'email', waiting_for: 'A reply to my email' } : {}) }
		});
	}
}

test('rep leads: phone rows, select, bulk bar, filters; desktop bulk bar', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await dates(page);
	await page.setViewportSize(M);
	await open(page, '/sales/people');
	await shot(page, 'rep-m-leads');
	await page.getByTestId('phone-select').click();
	const ticks = page.getByTestId('pick-row');
	await ticks.nth(0).check();
	await ticks.nth(1).check();
	await shot(page, 'rep-m-leads-bulk');
	await page.getByTestId('phone-select').click();
	await page.getByTestId('filters-button').click();
	await shot(page, 'rep-m-leads-filters');
	await page.getByTestId('booked-by-me-phone').click();
	await shot(page, 'rep-m-leads-booked');

	await page.setViewportSize(D);
	await open(page, '/sales/people');
	await page.getByTestId('pick-row').nth(0).check({ force: true });
	await page.getByTestId('pick-row').nth(1).check({ force: true });
	await shot(page, 'rep-d-leads-bulk');
	// The status cell's form with Meeting scheduled.
	await page.getByTestId('bulk-clear').click();
	await page.getByTestId('bulk-status').count();
});

test('manager leads table at 1366 with long names; manager phone bulk; numbers', async ({ page }) => {
	await signInAs(page, f.lead.email);
	const made = await page.request.post('/api/sales/people', {
		data: { name: 'Maximilian Alexander Fernandes', company_name: 'International Luxury Appliances Group', phones: [{ raw: '+91 98765 11111', is_main: true }] }
	});
	console.log('made', made.status());
	await page.setViewportSize(D);
	await open(page, '/sales/people');
	await shot(page, 'manager-d-leads');
	await page.getByTestId('pick-row').nth(0).check({ force: true });
	await page.getByTestId('pick-row').nth(1).check({ force: true });
	await shot(page, 'manager-d-leads-bulk');
	await page.setViewportSize(M);
	await open(page, '/sales/people');
	await page.getByTestId('phone-select').click();
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await shot(page, 'manager-m-leads-bulk');
	await open(page, '/sales/numbers');
	await shot(page, 'manager-m-numbers');
	await page.setViewportSize(D);
	await open(page, '/sales/numbers');
	await shot(page, 'manager-d-numbers');
});

test('closer: phone header and the hand-over line', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.lead.email);
	const now = await (await page.request.get('/api/sales/settings/follow-ups')).json();
	await page.request.put('/api/sales/settings/follow-ups', { data: { ...now, closer_id: f.lead.id } });
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'DC' } });
	console.log('dc', set.status(), await set.text());
	await expect
		.poll(async () => ((await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { read_only?: boolean }).read_only, { timeout: 30_000 })
		.toBe(true);
	await signInAs(page, f.lead.email);
	await page.setViewportSize(M);
	await open(page, `/sales/people/${p.id}`);
	await shot(page, 'closer-m-lead');
	await shot(page, 'closer-m-lead-full', true);
	await page.setViewportSize(D);
	await open(page, `/sales/people/${p.id}`);
	await shot(page, 'closer-d-lead-full', true);
});

test('lead page composer, status form hint, company plus, help pages', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.setViewportSize(D);
	await open(page, `/sales/people/${p.id}`);
	const composer = page.getByTestId('activity-composer');
	await composer.scrollIntoViewIfNeeded();
	await composer.screenshot({ path: 'test-results/r3-area7/composer-d.png' });
	console.log('email name', await page.getByTestId('compose-email').evaluate((e) => e.textContent));
	await page.setViewportSize(M);
	await open(page, `/sales/people/${p.id}`);
	await page.getByTestId('activity-composer').scrollIntoViewIfNeeded();
	await shot(page, 'composer-m');

	// Status cell -> Meeting scheduled
	await page.setViewportSize(D);
	await open(page, '/sales/people');
	const cell = page.getByTestId('table-row').first().locator('[data-col="status"]');
	await cell.dblclick();
	await page.waitForTimeout(500);
	await shot(page, 'status-cell-open');
	const ms = page.getByRole('option', { name: /Meeting scheduled/ });
	if (await ms.count()) {
		await ms.first().click();
		await page.waitForTimeout(500);
	}
	await shot(page, 'status-cell-meeting');

	// Company page, forced colours
	await open(page, `/companies/${p.company_id}`);
	await shot(page, 'company-d');
	await page.emulateMedia({ forcedColors: 'active' });
	await open(page, `/companies/${p.company_id}`);
	await shot(page, 'company-d-forced');
	await page.emulateMedia({ forcedColors: 'none' });

	for (const w of [D, M]) {
		await page.setViewportSize(w);
		const tag = w === D ? 'd' : 'm';
		await open(page, '/help/logging-a-call');
		await shot(page, `help-logging-${tag}`, true);
		await open(page, '/help/booking-a-meeting');
		await shot(page, `help-booking-${tag}`, true);
	}
});

test('zz keep the artifact', async () => {
	expect(1, 'deliberate failure so the screenshots are uploaded').toBe(2);
});
