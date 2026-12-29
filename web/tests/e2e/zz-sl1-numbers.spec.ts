/** Temporary: screenshots of the "numbers" quick wins at small-laptop sizes. Fails on purpose so
 *  the shots upload. Deleted before the branch is finished. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

const SIZES = [
	[1093, 615],
	[1280, 720],
	[1366, 768],
	[1536, 864]
] as const;

test('shots', async ({ page, context, request }, info) => {
	test.setTimeout(400_000);
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	const hydrated = (p: Page) => p.locator('html[data-hydrated]').waitFor();
	async function shoot(name: string, path: string, full = false) {
		for (const [width, height] of SIZES) {
			await page.setViewportSize({ width, height });
			await page.goto(path);
			await hydrated(page);
			await page.waitForTimeout(1200);
			await page.screenshot({ path: info.outputPath(`${name}__${width}x${height}.png`), fullPage: full });
		}
	}

	await signInAs(page, f.rep_a.email);
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const today = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
	for (const p of mine.slice(0, 2)) {
		const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: today } });
		expect.soft(set.ok(), await set.text()).toBeTruthy();
	}
	await shoot('rep-numbers', '/sales/numbers');
	await shoot('rep-today', '/sales/today');

	await signInAs(page, f.lead.email);
	await shoot('lead-day-on', '/settings/sales/day', true);
	await page.getByRole('switch', { name: 'Retries (Try again)' }).uncheck();
	await page.getByTestId('settings-save-bar-button').click();
	await expect(page.getByText('Day settings saved')).toBeVisible();
	await shoot('lead-day-off', '/settings/sales/day', true);
	await shoot('lead-numbers', '/sales/numbers');

	expect(false).toBe(true);
});
