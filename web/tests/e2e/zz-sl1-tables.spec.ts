/** TEMPORARY: first-screen shots of Leads at the four small-laptop sizes. Deleted before the end. */
import { expect, test } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { istDay, setStatus } from './sales-crawl-world';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

const SIZES = [[1093, 615], [1280, 720], [1366, 768], [1536, 864]] as const;

test('zz shots of Leads', async ({ page, context, request }, info) => {
	test.setTimeout(240_000);
	await localOnly(context);
	await request.post(`${API}/api/test/seed`);
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	const bodies = [{ code: 'FU' }, { code: 'CB', follow_up_on: istDay(9) }, { code: 'CB', follow_up_on: istDay(0) }, { code: 'FU' }, { code: 'NC' }, { code: 'FP', follow_up_on: istDay(40) }];
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	for (const [i, p] of mine.entries()) {
		const said = await setStatus(page, p.id, bodies[i % bodies.length]);
		if (said) console.log(said);
		if (i % 2 === 0) await page.request.patch(`/api/sales/people/${p.id}`, { data: { follow_up_on: istDay(-4) } });
	}
	for (const who of ['lead', 'rep'] as const) {
		await context.clearCookies();
		await signInAs(page, who === 'lead' ? f.lead.email : f.rep_a.email);
		for (const [width, height] of SIZES) {
			await page.setViewportSize({ width, height });
			await page.goto('/sales/people');
			await page.locator('html[data-hydrated]').waitFor();
			await expect(page.getByTestId('table-row').first()).toBeVisible();
			await page.waitForTimeout(600);
			await page.screenshot({ path: info.outputPath(`${who}-${width}-default.png`) });
			for (let i = 0; i < 3; i++) await page.getByTestId('pick-row').nth(i).check();
			await page.waitForTimeout(400);
			await page.screenshot({ path: info.outputPath(`${who}-${width}-bulk.png`) });
			console.log(who, width, 'bulk height', (await page.getByTestId('bulk-bar').boundingBox())!.height);
			await page.getByTestId('bulk-clear').click();
		}
	}
	expect(false).toBe(true);
});
