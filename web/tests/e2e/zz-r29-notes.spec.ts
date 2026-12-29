import { test, expect } from '@playwright/test';
import { hydrated, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });

test('shots', async ({ page, context, request }) => {
	await localOnly(context);
	await request.post(`${API}/api/test/seed`);
	const f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
	const p = f.people.filter((x) => x.owner_id === f.rep_a.id)[2];
	await signInAs(page, f.rep_a.email);
	for (const [w, h] of [[1366, 768], [1093, 615]]) {
		await page.setViewportSize({ width: w, height: h });
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		await page.getByTestId('note-text').fill('Wants a call after the trade fair.');
		page.once('dialog', (d) => void d.accept());
		await page.reload();
		await hydrated(page);
		await page.getByTestId('note-unsaved').scrollIntoViewIfNeeded();
		await page.screenshot({ path: `test-results/zz-shots/draft-${w}.png` });
		await page.getByTestId('note-unsaved-save').click();
		await expect(page.getByTestId('entry-saved').first()).toBeVisible();
		await page.getByTestId('entry-saved').first().scrollIntoViewIfNeeded();
		await page.screenshot({ path: `test-results/zz-shots/saved-${w}.png` });
	}
	expect(false).toBe(true);
});
