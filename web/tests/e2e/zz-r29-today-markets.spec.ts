/** Temporary: shots of the changed screens (29 Dec). Fails on purpose so they are uploaded. */
import { expect, test, type Page } from '@playwright/test';
import { call, hydrated } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.setTimeout(180_000);

test('shots', async ({ page, context, request }, info) => {
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await call(page, 'PUT', `/api/sales/reps/${f.rep_b.id}/day`, {
		day: { target: 50, working_days: [1, 2, 3, 4, 5, 6, 7], time_zone: 'Europe/London' },
		takes: {},
		away: [],
		market: 'international'
	});
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await call(page, 'POST', `/api/sales/people/${lead.id}/market`, { market: 'international', to: f.rep_b.id });
	const shot = async (name: string, path: string | null, act?: (p: Page) => Promise<void>) => {
		for (const [w, h] of [[1366, 768], [1093, 615], [390, 844]]) {
			await page.setViewportSize({ width: w, height: h });
			if (path) {
				await page.goto(path);
				await hydrated(page);
				await page.waitForLoadState('networkidle').catch(() => {});
			}
			await act?.(page);
			await page.screenshot({ path: info.outputPath(`${name}-${w}.png`) });
			await page.keyboard.press('Escape');
		}
	};
	await shot('today-me', '/sales/today');
	await shot('today-picker', '/sales/today', async (p) => p.getByRole('button', { name: /^Viewing:/ }).click());
	await shot('today-rep', `/sales/today?rep=${f.rep_a.id}`);
	await shot('leads-india', '/sales/people');
	await shot('leads-intl', '/sales/people?market=international');
	await shot('companies', '/sales/companies');
	await shot('companies-intl', '/sales/companies?market=international');
	expect(false).toBe(true);
});
