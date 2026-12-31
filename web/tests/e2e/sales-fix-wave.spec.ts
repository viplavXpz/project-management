/**
 * Sales area review fixes (UI redesign fix wave): what the review saw and a test now pins.
 */
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';

test.use({ baseURL: WEB });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

test('the status form says Stage, never Lane', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/settings/sales/statuses');
	await page.getByRole('button', { name: /Add a status|New status/i }).first().click();
	await expect(page.getByText('Stage', { exact: true }).first()).toBeVisible();
	await expect(page.getByText(/\blane\b/i)).toHaveCount(0);
});

test('the Waiting for list takes the width of the page, and the board rules fit a phone', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.setViewportSize({ width: 1280, height: 800 });
	await open(page, '/settings/sales/reasons');
	// D3 (16 Dec): the reasons for closing are the closed statuses now, so the page holds only the
	// "Waiting for" list, and no reasons box.
	await expect(page.getByRole('heading', { name: 'Waiting for', level: 1 })).toBeVisible();
	await expect(page.getByRole('textbox', { name: /^Reasons offered when a lead/ })).toHaveCount(0);
	const list = page.getByRole('list', { name: /^What a next action can wait for/ });
	await expect(list).toBeVisible();
	expect((await list.boundingBox())!.width).toBeGreaterThan(400);

	await page.setViewportSize({ width: 390, height: 844 });
	await open(page, '/settings/sales/board');
	// 15 Dec: each rule is a row (label and hint, then its box), no longer a sentence with phrases
	// kept together; on a phone the rows fit with no sideways scroll.
	await expect(page.getByTestId('rule-pickup')).toBeVisible();
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('the Imports button says why it is greyed', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/sales/imports');
	await page.getByTestId('import-open').click();
	const why = page.getByTestId('import-check-why');
	await expect(why).toHaveText('Choose a file first.');
	await expect(page.getByTestId('import-check')).toHaveAttribute('aria-describedby', 'import-check-why');
});

test('Parked: Bring back stays on one line and the reason sits by the greyed buttons', async ({ page }) => {
	await signInAs(page, f.lead.email);
	for (const width of [1280, 1366]) {
		await page.setViewportSize({ width, height: 800 });
		await open(page, '/sales/parked');
		if ((await page.getByTestId('parked-bring-back').count()) === 0) test.skip(true, 'nothing parked in the seed');
		const btn = page.getByTestId('parked-bring-back');
		expect((await btn.boundingBox())!.height).toBeLessThan(48);
		const why = page.locator('#parked-picked');
		await expect(why).toBeVisible();
		const by = (await why.boundingBox())!.y;
		const cy = (await btn.boundingBox())!.y;
		expect(by - cy, 'the reason is right under the buttons').toBeLessThan(80);
	}
});

test('Numbers: heading with a count pill, and the column words are on the page for a finger', async ({ page }) => {
	// A call makes a row (as the total's test in sales-team does).
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.setViewportSize({ width: 390, height: 844 });
	// The table is the sales manager's; a rep has their own dashboard.
	await signInAs(page, f.lead.email);
	await open(page, '/sales/numbers?view=calls');
	const head = page.getByTestId('numbers-count');
	await expect(head).toBeVisible();
	await expect(head.locator('.pill')).toHaveText(/^\d+$/);
	const means = page.getByTestId('numbers-means');
	// Open at the first visit (screen review 09, Numbers 4): open it only when it is shut.
	if (!(await means.evaluate((d) => (d as HTMLDetailsElement).open))) await means.locator('summary').click();
	await expect(means.getByText('Calls somebody answered')).toBeVisible();
});

test('the day settings have two short hour labels, in rows with their boxes at the same right edge', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/settings/sales/day');
	await expect(page.getByText('Working hours start', { exact: true })).toBeVisible();
	await expect(page.getByText('Working hours end', { exact: true })).toBeVisible();
	const a = (await page.getByTestId('day-start').boundingBox())!;
	const b = (await page.getByTestId('day-end').boundingBox())!;
	expect(Math.abs(a.x + a.width - (b.x + b.width))).toBeLessThan(2);
});

test('the People search placeholder fits its box for a lead at 1280', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.setViewportSize({ width: 1280, height: 800 });
	await open(page, '/sales/people');
	const input = page.getByTestId('people-search');
	const fits = await input.evaluate((el: HTMLInputElement) => {
		const c = document.createElement('canvas').getContext('2d')!;
		const s = getComputedStyle(el);
		c.font = s.font;
		const room = el.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight);
		return { text: c.measureText(el.placeholder).width, room, ok: c.measureText(el.placeholder).width <= room };
	});
	expect(fits.ok, JSON.stringify(fits)).toBe(true);
});

test('the WhatsApp list names its second column Language, and what it fills in', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/settings/sales/whatsapp');
	await expect(page.getByTestId('list-columns').locator('.col').nth(1)).toHaveText('Language, and what it fills in');
});

test('a fresh lead on Today says the job title the server now sends', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	const res = await page.request.get('/api/sales/today');
	expect(res.ok()).toBeTruthy();
	const fresh = ((await res.json()).sections as { key: string; items: { name: string; job_title?: string | null; reason: string }[] }[])
		.filter((s) => s.key === 'fresh')
		.flatMap((s) => s.items);
	test.skip(fresh.length === 0, 'no fresh lead in the seed');
	expect(fresh.every((i) => 'job_title' in i)).toBe(true);
	const titled = fresh.find((i) => i.job_title);
	test.skip(!titled, 'no fresh lead with a job title in the seed');
	await open(page, '/sales/today');
	await expect(page.locator('[data-testid^="today-row"]').filter({ hasText: titled!.name }).first()).toContainText(titled!.job_title!);
});

test('the company page has one "..." menu, with Rename and Mark onboarded in it', async ({ page }) => {
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	await open(page, `/companies/${p.company_id}`);
	await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
	const menus = page.getByRole('button', { name: /^More for/ });
	await expect(menus).toHaveCount(1);
	await menus.click();
	await expect(page.getByRole('menuitem', { name: 'Rename company…' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: 'Mark onboarded…' })).toBeVisible();
});
