/** Temporary: first screens of the lead page and the bulk status box. Fails on purpose. */
import { expect, test } from '@playwright/test';
import { pickOption } from './controls';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

const SIZES = [
	[1093, 615],
	[1280, 720],
	[1366, 768],
	[1536, 864]
];

test('shots', async ({ page, context, request }) => {
	test.setTimeout(180_000);
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	for (const [who, email] of [['rep', f.rep_a.email], ['manager', f.lead.email]]) {
		await context.clearCookies();
		await signInAs(page, email);
		for (const [w, h] of SIZES) {
			await page.setViewportSize({ width: w, height: h });
			await page.goto(`/sales/people/${lead.id}`);
			await page.locator('html[data-hydrated]').waitFor();
			await page.screenshot({ path: `test-results/shots/${who}-lead-${w}.png` });
			await page.goto('/sales/people');
			await page.locator('html[data-hydrated]').waitFor();
			await expect(page.getByTestId('table-row').first()).toBeVisible();
			const id = (await page.locator('[data-col="name"][role="gridcell"] a').first().evaluate((a) => (a as HTMLAnchorElement).href.split('/').pop()))!;
			const { updated_at } = (await (await page.request.get(`/api/sales/people/${id}`)).json()) as { updated_at: string };
			await page.request.patch(`/api/sales/people/${id}`, { data: { updated_at, follow_up_on: '2027-03-01' }, headers: { origin: WEB } });
			await page.reload();
			await page.locator('html[data-hydrated]').waitFor();
			await page.getByTestId('pick-row').nth(0).check();
			await page.getByTestId('pick-row').nth(1).check();
			await page.getByTestId('bulk-status').click();
			await pickOption(page.getByLabel('New status'), /Not interested/);
			await expect(page.getByTestId('keep-next-action')).toBeVisible();
			await page.screenshot({ path: `test-results/shots/${who}-bulk-${w}.png` });
		}
	}
	expect(false).toBe(true);
});
