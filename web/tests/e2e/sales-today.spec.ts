/**
 * Sales CRM lane B (design §7.1, §9.1): Today, the lead's read-only view of a rep's day,
 * Parked, and the day settings. Written in Wave 1, run in Wave 2 (approved test policy of
 * 30 Nov). Browser port offset of lane B: 200.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { localContext, localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

function section(page: Page, key: 'due' | 'timed' | 'retry' | 'fresh') {
	return page.getByTestId(`today-${key}`);
}

test('Today is one queue: only the sections with people, a Call button on each row', async ({ page, request }) => {
	const f = await salesFixture(request);
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	await signInAs(page, f.rep_a.email);
	await page.route('tel:*', (r) => r.abort());
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Today', level: 1 })).toBeVisible();
	await expect(page.getByTestId('today-progress')).toHaveText('0 of 50 called');
	await expect(page.getByTestId('today-bar')).toHaveAttribute('aria-valuenow', '0');
	// Every person rep A owns is a fresh lead (the top-up may add the unassigned ones). A section
	// with nobody has no heading and no box.
	await expect(page.getByRole('heading', { name: /^Fresh/ })).toBeVisible();
	for (const empty of ['due', 'timed', 'retry'] as const) await expect(section(page, empty)).toHaveCount(0);
	for (const p of mine) await expect(section(page, 'fresh')).toContainText(p.name);
	const others = f.people.filter((p) => p.owner_id === f.rep_b.id);
	for (const p of others) await expect(page.getByTestId('today-list')).not.toContainText(p.name);
	await expect(section(page, 'fresh').getByTestId(/today-row/).first()).toContainText('new');
	// A Call button per row opens the lead and dials it; pressing the name only opens the lead.
	await expect(section(page, 'fresh').getByTestId('row-call').first()).toBeVisible();
	await page.getByTestId('start-calling').click();
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+(\?call=1)?$/);
	await expect(page.getByTestId('call-main')).toBeVisible();
});

test('a wrap-up elsewhere updates the header without a reload @integration', async ({ page, request, browser }) => {
	const f = await salesFixture(request);
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('today-progress')).toHaveText('0 of 50 called');
	// The same rep in another tab logs a call from their phone: the page's Call button, then
	// "Save and next" on the outcome form.
	const ctx = await localContext(browser);
	const other = await ctx.newPage();
	await other.route('tel:*', (r) => r.abort());
	await signInAs(other, f.rep_a.email);
	await other.goto(`/sales/people/${p.id}`);
	await hydrated(other);
	await other.getByTestId('call-main').click();
	await other.getByTestId('outcome-form').getByRole('button', { name: /save and next/i }).first().click();
	await expect(other.getByTestId('outcome-form')).toHaveCount(0);
	await expect(page.getByTestId('today-progress')).toHaveText('1 of 50 called');
	await ctx.close();
});

test("the sales lead sees a rep's day read-only", async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto(`/sales/today?rep=${f.rep_a.id}`);
	await hydrated(page);
	await expect(page.getByTestId('today-viewing')).toContainText("You are viewing Ravi's day");
	await expect(page.getByTestId('start-calling')).toHaveCount(0);
	await expect(section(page, 'fresh').getByRole('link')).toHaveCount(0);
	// A rep cannot do the same.
	await signInAs(page, f.rep_b.email);
	const res = await page.goto(`/sales/today?rep=${f.rep_a.id}`);
	expect(res?.status()).toBe(404);
});

test('Parked: the lead brings a lead back to another rep @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	// Five unanswered calls from rep A's phone (lane A's wrap-up) park the lead. One to each of her
	// five numbers: the same wrap-up again within a minute is the same click, refused (Ruling A4).
	// Her company has other people Ravi is working, so she is not moved to another rep: parked.
	await signInAs(page, f.rep_a.email);
	const numbers = [p.phone];
	for (const raw of ['+919811100001', '+919811100002', '+919811100003', '+919811100004']) {
		const res = await page.request.post(`/api/sales/people/${p.id}/phones`, { data: { raw } });
		expect(res.ok(), await res.text()).toBeTruthy();
		numbers.push(raw);
	}
	for (const number of numbers) {
		const res = await page.request.post(`/api/sales/people/${p.id}/wrap-up`, {
			data: { source: 'phone', connected: false, number_e164: number }
		});
		expect(res.status(), await res.text()).toBe(200);
	}
	await signInAs(page, f.lead.email);
	await page.goto('/sales/parked');
	await hydrated(page);
	await expect(page.getByTestId('parked-row')).toHaveCount(1);
	await expect(page.getByTestId('parked-row')).toContainText(p.name);
	await page.getByTestId('parked-all').check();
	await pickOption(page.getByTestId('parked-to'), 'Rina Rep');
	await page.getByTestId('parked-bring-back').click();
	await expect(page.getByText(/back on Rina Rep's list tomorrow/)).toBeVisible();
	await expect(page.getByTestId('parked-empty')).toBeVisible();
});

test('a rep gets the not-found page for Parked', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.rep_a.email);
	const res = await page.goto('/sales/parked');
	expect(res?.status()).toBe(404);
});

test('day settings: the lead changes a rep target and the Admin gives a sales role', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/sales/settings');
	await hydrated(page);
	await expect(page.getByTestId('day-settings')).toBeVisible();
	await expect(page.getByTestId('sales-team')).toHaveCount(0);
	const row = page.getByTestId('rep-row').filter({ hasText: 'Ravi' });
	await row.getByRole('button', { name: /more for/i }).click();
	await page.getByRole('menuitem', { name: 'Change day…' }).click();
	await page.getByTestId('rep-target').fill('40');
	await page.getByTestId('rep-save').click();
	await expect(row).toContainText('40 a day');

	await signInAs(page, 'asha@xperie.nz');
	await page.goto('/sales/settings');
	await hydrated(page);
	const team = page.getByTestId('sales-team');
	await expect(team).toBeVisible();
	const artist = team.getByTestId('team-row').filter({ hasText: 'Arjun' });
	// Arrow keys only move through the list: nothing is given until a choice is confirmed.
	await artist.getByTestId('team-role').focus();
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('Escape');
	await expect(page.getByText('is now Sales')).toHaveCount(0);
	await pickOption(artist.getByTestId('team-role'), 'Sales rep');
	await page.getByRole('button', { name: 'Make Sales rep' }).click();
	await expect(page.getByText('is now Sales rep')).toBeVisible();
});

test('follow-up settings: the lead sets Later today and a closer after the meeting', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/sales/settings');
	await hydrated(page);
	const box = page.getByTestId('follow-up-settings');
	await expect(box).toBeVisible();
	await expect(box.getByTestId('later-today-hours')).toHaveValue('3');
	await expect(box.getByTestId('follow-up-template')).toContainText('CGI call follow-up');
	await expect(box.getByTestId('follow-up-closer')).toContainText('Nobody');
	await box.getByTestId('later-today-hours').fill('9');
	await box.getByTestId('follow-up-save').click();
	await expect(box.getByText('Use 1 to 8 hours.')).toBeVisible();
	await box.getByTestId('later-today-hours').fill('2');
	await pickOption(box.getByTestId('follow-up-closer'), 'Rina Rep');
	await box.getByTestId('follow-up-save').click();
	await expect(page.getByText('Follow-up settings saved')).toBeVisible();
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('later-today-hours')).toHaveValue('2');
	await expect(page.getByTestId('follow-up-closer')).toContainText('Rina Rep');
});

for (const [name, size] of [
	['desktop', { width: 1280, height: 800 }],
	['phone', { width: 375, height: 812 }]
] as const) {
	test(`Today has no accessibility violations at ${name} width`, async ({ page, request }) => {
		const f = await salesFixture(request);
		await page.setViewportSize(size);
		await signInAs(page, f.rep_a.email);
		await page.goto('/sales/today');
		await hydrated(page);
		const results = await new AxeBuilder({ page }).analyze();
		expect(results.violations).toEqual([]);
	});
}
