/** TEMPORARY: screenshots of the round-2 area 7 sales fixes. Deleted before the final commit. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}
function dayIn(zone: string, days = 0): string {
	const d = new Date(Date.now() + days * 86_400_000);
	return new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}
function clockIn(zone: string, minutes: number): string {
	const d = new Date(Date.now() + minutes * 60_000);
	return new Intl.DateTimeFormat('en-GB', { timeZone: zone, hour: '2-digit', minute: '2-digit', hour12: false }).format(d);
}
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);
async function shot(page: Page, name: string, full = false) {
	await page.waitForTimeout(400);
	await page.screenshot({ path: test.info().outputPath(`${name}.png`), fullPage: full });
}
async function go(page: Page, url: string) {
	await page.goto(url);
	await hydrated(page);
	await page.waitForTimeout(600);
}
async function setUp(page: Page) {
	const [a, b, c, d] = mine();
	await signInAs(page, f.rep_a.email);
	for (const [p, body] of [
		[a, { code: 'CB', follow_up_on: dayIn('Asia/Kolkata', 0), follow_up_time: clockIn('Asia/Kolkata', 3) }],
		[b, { code: 'DC', follow_up_on: dayIn('Asia/Kolkata', 0) }],
		[c, { code: 'DC' }]
	] as const) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: body });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	return { a, b, c, d };
}

for (const [w, h, tag] of [
	[1366, 768, 'd'],
	[390, 844, 'm']
] as const) {
	test(`area 7 rep shots ${tag}`, async ({ page }) => {
		test.setTimeout(240_000);
		await page.setViewportSize({ width: w, height: h });
		const { a, b, d } = await setUp(page);
		await go(page, '/sales/today');
		await shot(page, `rep-${tag}-today`);
		if (tag === 'm') {
			await page.evaluate(() => document.scrollingElement?.scrollTo(0, document.scrollingElement.scrollHeight));
			await shot(page, `rep-${tag}-today-bottom`);
			await page.getByTestId('needs-email-pill').click();
		}
		await page.getByTestId('needs-email-show').click();
		await shot(page, `rep-${tag}-needs-email-open`);
		const row = page.getByTestId('needs-email-row').first();
		await row.getByTestId('needs-email-wont-share').click();
		await shot(page, `rep-${tag}-wont-share-toast`);
		if (tag === 'm') {
			await page.getByTestId('needs-email-close').click();
			await shot(page, `rep-${tag}-sheet-closed-toast`);
		}

		await go(page, '/sales/people');
		await shot(page, `rep-${tag}-people`);
		if (tag === 'd') {
			await page.getByTestId('filters-button').click();
			await shot(page, `rep-${tag}-people-filters`);
			await page.keyboard.press('Escape');
		}

		await go(page, `/sales/people/${d.id}`);
		await shot(page, `rep-${tag}-lead`);
		await go(page, `/sales/people/${b.id}`);
		await shot(page, `rep-${tag}-lead-dc`);
		const log = tag === 'm' ? page.getByTestId('lead-bar').getByTestId('log-outcome') : page.getByTestId('log-outcome').first();
		await log.click();
		await page.waitForTimeout(500);
		await shot(page, `rep-${tag}-outcome`);
		await page.getByTestId('outcome-form').getByTestId('status-MS').click();
		await shot(page, `rep-${tag}-outcome-meeting`);
		await page.getByTestId('outcome-form').getByTestId('outcome-email-input').fill('client@example.test');
		await shot(page, `rep-${tag}-outcome-meeting-email`);

		await go(page, '/help');
		await shot(page, `rep-${tag}-help`);
		await go(page, '/help/logging-a-call');
		await shot(page, `rep-${tag}-help-logging`);

		await go(page, `/sales/people/${a.id}`);
		await shot(page, `rep-${tag}-reminder`);
		expect(false, 'temporary shots spec').toBe(true);
	});

	test(`area 7 manager shots ${tag}`, async ({ page }) => {
		test.setTimeout(180_000);
		await page.setViewportSize({ width: w, height: h });
		await signInAs(page, f.lead.email);
		await go(page, '/sales/people');
		await shot(page, `manager-${tag}-people`);
		if (tag === 'd') {
			await page.setViewportSize({ width: 1280, height: 720 });
			await go(page, '/sales/people');
			await shot(page, `manager-1280-people`);
			await page.setViewportSize({ width: w, height: h });
		}
		if (tag === 'm') {
			await page.getByTestId('phone-select').click();
			await shot(page, `manager-${tag}-people-picking`);
		}
		await go(page, '/sales/companies');
		await shot(page, `manager-${tag}-companies`);
		await go(page, '/settings/sales/day');
		await shot(page, `manager-${tag}-settings-day`);
		await go(page, '/settings/sales/board');
		await shot(page, `manager-${tag}-settings-board`);
		expect(false, 'temporary shots spec').toBe(true);
	});
}
