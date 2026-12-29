/**
 * Sales CRM lane B (design §7.1, §9.1): Today, the lead's read-only view of a rep's day,
 * Parked, and the day settings. Written in Wave 1, run in Wave 2 (approved test policy of
 * 30 Nov). Browser port offset of lane B: 200.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { settingsNav } from './nav';
import { localContext, localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB });

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** Today is one table: its sections are group rows (`.section`) with the rows after them. */
const headings = (page: Page) => page.locator('[role="grid"] .section');

test('Today is one queue: only the sections with people, a Call button on each row', async ({ page, request }) => {
	const f = await salesFixture(request);
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	await signInAs(page, f.rep_a.email);
	await page.route('tel:*', (r) => r.abort());
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Today', level: 1 })).toBeVisible();
	await expect(page.getByTestId('today-progress')).toHaveText('0 of 50 calls');
	await expect(page.getByTestId('today-bar')).toHaveAttribute('aria-valuenow', '0');
	// Every person rep A owns is a fresh lead (the top-up may add the unassigned ones). A section
	// with nobody has no group row.
	await expect(headings(page)).toHaveText([/^New leads \d+$/]);
	for (const p of mine) await expect(page.getByTestId('today-list')).toContainText(p.name);
	const others = f.people.filter((p) => p.owner_id === f.rep_b.id);
	for (const p of others) await expect(page.getByTestId('today-list')).not.toContainText(p.name);
	// New leads (rule C, 23 Dec 2026): Status stands where Why now stood and says "New lead" (never
	// "Unknown" or "Fresh Unqualified Lead"); nothing more is said under the name; the company is a
	// name, never a raw code.
	const first = page.getByTestId('table-row').first();
	await expect(first.locator('[data-col="status"] .ui-pill')).toHaveText('New lead');
	await expect(first.locator('[data-col="why_now"]')).toHaveCount(0);
	await expect(first).not.toContainText(/Unknown|Unqualified/);
	await expect(first.locator('[data-col="name"] [data-testid="row-reason"]')).toHaveCount(0);
	await expect(first.locator('[data-col="company"]')).not.toHaveText('');
	// A Call button per row opens the lead and dials it; pressing the name only opens the lead.
	await expect(page.getByTestId('row-call').first()).toBeVisible();
	await page.getByTestId('start-calling').click();
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?(call=1&)?queue=today$/);
	await expect(page.getByTestId('call-main')).toBeVisible();
});

test('Today on a phone: one compact row per lead with a round 44 px Call, and the count on its own row', async ({ page, request }) => {
	const f = await salesFixture(request);
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	const row = page.getByTestId(/today-row/).first();
	const call = row.getByTestId('row-call');
	await expect(call).toBeVisible();
	const box = (await call.boundingBox())!;
	expect(box.width).toBeGreaterThanOrEqual(44 - 0.01);
	expect(box.width).toBeLessThan(44.5);
	expect(box.height).toBeGreaterThanOrEqual(44 - 0.01);
	expect(box.height).toBeLessThan(44.5);
	expect(await call.evaluate((e) => getComputedStyle(e).borderRadius)).toBe('50%');
	// Its name is still "Call <person>" (the words are not drawn).
	await expect(call).toHaveAccessibleName(/^Call \S/);
	const rowBox = (await row.boundingBox())!;
	expect(rowBox.height, 'a row is two short lines, not a card').toBeLessThanOrEqual(80);
	// "0 of 50 calls" is one line, with its bar after it.
	const words = (await page.getByTestId('today-progress').boundingBox())!;
	expect(words.height).toBeLessThanOrEqual(26);
	const bar = (await page.getByTestId('today-bar').boundingBox())!;
	expect(bar.x).toBeGreaterThan(words.x + words.width - 1);
	expect(bar.x + bar.width).toBeLessThanOrEqual(390);
});

test('a preview does not ask for fresh leads (the API refuses a write in a preview)', async ({ page, request }) => {
	const world = await uxWorld(request);
	await signInAs(page, world.people.admin.email);
	const started = await page.request.post(`/api/admin/preview/${world.people.rep.id}`);
	expect(started.ok(), await started.text()).toBeTruthy();
	const posts: string[] = [];
	page.on('request', (r) => {
		if (r.method() === 'POST' && r.url().includes('/api/sales/today/top-up')) posts.push(r.url());
	});
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('preview-banner')).toBeVisible();
	await expect(page.getByRole('heading', { name: 'Today', level: 1 })).toBeVisible();
	await page.waitForTimeout(1500);
	expect(posts).toEqual([]);
	await page.request.post('/api/admin/preview/exit');
});

test('a wrap-up elsewhere updates the header without a reload @integration', async ({ page, request, browser }) => {
	const f = await salesFixture(request);
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('today-progress')).toHaveText('0 of 50 calls');
	// The same rep in another tab logs a call from their phone: the page's Call button, then the
	// outcome (UX 8.1: none is picked for them) and Save (outside a queue it is "Save", 8.6).
	const ctx = await localContext(browser);
	const other = await ctx.newPage();
	await other.route('tel:*', (r) => r.abort());
	await signInAs(other, f.rep_a.email);
	await other.goto(`/sales/people/${p.id}`);
	await hydrated(other);
	await other.getByTestId('call-main').click();
	await other.getByTestId('toggle-no-answer').click();
	await other.getByTestId('wrapup-save').click();
	await expect(other.getByTestId('outcome-form')).toHaveCount(0);
	await expect(page.getByTestId('today-progress')).toHaveText('1 of 50 calls');
	await ctx.close();
});

test("the sales lead sees a rep's day read-only", async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto(`/sales/today?rep=${f.rep_a.id}`);
	await hydrated(page);
	await expect(page.getByTestId('today-viewing')).toContainText("You are viewing Ravi's day");
	await expect(page.getByTestId('start-calling')).toHaveCount(0);
	// Its names open the lead's own page, never the rep's calling queue; there is no Call (29 Dec).
	await expect(page.getByTestId('today-list').locator('a[href*="queue="], [data-testid="row-call"]')).toHaveCount(0);
	// A rep cannot do the same.
	await signInAs(page, f.rep_b.email);
	const res = await page.goto(`/sales/today?rep=${f.rep_a.id}`);
	expect(res?.status()).toBe(404);
});

test('Parked: the lead brings a lead back to another rep @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	// Unanswered calls park the lead at the retry limit (5). The owner's rule of 23 Dec counts at most
	// one try per lead per half-day, so the test sets 4 tries and makes the fifth miss itself. The
	// first time her tries run out she moves by herself to another rep (15 Dec: people move one by
	// one); when Rina's tries run out too she stays parked.
	await signInAs(page, f.rep_a.email);
	const lastMiss = async (number: string) => {
		const set = await request.post(`${API}/api/dev/sales/tries`, { data: { person_id: p.id, tries: 4 } });
		expect(set.ok(), await set.text()).toBeTruthy();
		const res = await page.request.post(`/api/sales/people/${p.id}/wrap-up`, {
			data: { source: 'phone', connected: false, number_e164: number }
		});
		expect(res.status(), await res.text()).toBe(200);
	};
	await lastMiss(p.phone);
	await signInAs(page, f.lead.email);
	await expect
		.poll(async () => ((await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { owner_id: string | null }).owner_id, { timeout: 30_000 })
		.toBe(f.rep_b.id);
	await signInAs(page, f.rep_b.email);
	// Another of her numbers: the same number again within a minute is the same click (Ruling A4).
	const more = await page.request.post(`/api/sales/people/${p.id}/phones`, { data: { raw: '+919811100001' } });
	expect(more.ok(), await more.text()).toBeTruthy();
	await lastMiss('+919811100001');
	await signInAs(page, f.lead.email);
	await page.goto('/sales/parked');
	await hydrated(page);
	await expect(page.getByTestId('parked-row')).toHaveCount(1);
	await expect(page.getByTestId('parked-row')).toContainText(p.name);
	await page.getByTestId('parked-all').check();
	await pickOption(page.getByTestId('parked-to'), 'Ravi Rep');
	await page.getByTestId('parked-bring-back').click();
	await expect(page.getByText(/back on Ravi Rep's list tomorrow/)).toBeVisible();
	await expect(page.getByTestId('parked-empty')).toBeVisible();
});

test('a rep gets the not-found page for Parked', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.rep_a.email);
	const res = await page.goto('/sales/parked');
	expect(res?.status()).toBe(404);
});

test('day settings: the lead changes a rep target and the Admin sees the Team section', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	await expect(page.getByTestId('day-settings')).toBeVisible();
	// One section per page. Team is for everyone with sales settings, the lead too; Calling for
	// whoever runs calling (the lead does).
	await expect(settingsNav(page).locator('a[href^="/settings/sales/"]')).toHaveText(['Statuses', 'The day', 'Sales team', 'Calling', 'WhatsApp', 'Email templates', 'Meeting reminders', 'Flags and warnings', 'Waiting for']);
	// UX 7.7: a rep's own day is set with the rest of their set-up, on Sales team.
	await page.goto('/settings/sales/team');
	await hydrated(page);
	const row = page.getByTestId('team-row').filter({ hasText: 'Ravi' });
	await row.getByRole('button', { name: /more for/i }).click();
	await page.getByRole('menuitem', { name: 'Change their day…' }).click();
	await page.getByTestId('rep-target').fill('40');
	await page.getByTestId('rep-save').click();
	await expect(row.getByTestId('team-day')).toContainText('40 a day');

	await signInAs(page, 'asha@xperie.nz');
	await page.goto('/settings/sales/team');
	await hydrated(page);
	await expect(page.getByTestId('team-settings')).toBeVisible();
	// Roles are changed in Admin > People, not here.
});

test('follow-up settings: the lead sets Later today and a closer after the meeting', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	const box = page.getByTestId('follow-up-settings');
	await expect(box).toBeVisible();
	await expect(box.getByTestId('later-today-hours')).toHaveValue('3');
	await expect(box.getByTestId('follow-up-template')).toContainText('CGI call follow-up');
	await box.getByTestId('later-today-hours').fill('9');
	await page.getByTestId('settings-save-bar-button').click();
	await expect(box.getByText('Use 1 to 8 hours.')).toBeVisible();
	await box.getByTestId('later-today-hours').fill('2');
	await page.getByTestId('settings-save-bar-button').click();
	await expect(page.getByText('Follow-up settings saved')).toBeVisible();
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('later-today-hours')).toHaveValue('2');

	// UX 7.7: who closes after a meeting is set with the rest of a rep's set-up, on Sales team
	// (a list page: its dialog's Save saves it at once).
	await page.goto('/settings/sales/team');
	await hydrated(page);
	await expect(page.getByTestId('team-closer')).toContainText('Closer after a meeting: India: nobody · International: nobody');
	await page.getByTestId('team-closer-change').click();
	await expect(page.getByTestId('follow-up-closer')).toContainText('Nobody');
	await pickOption(page.getByTestId('follow-up-closer'), 'Rina Rep');
	await page.getByTestId('closer-save').click();
	await expect(page.getByText('Closer saved')).toBeVisible();
	await expect(page.getByTestId('team-closer')).toContainText('Closer after a meeting: India: Rina Rep · International: nobody');
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('team-closer')).toContainText('Closer after a meeting: India: Rina Rep · International: nobody');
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
