/** Temporary: screenshots of Imports, Companies and a company page at the small-laptop sizes. */
import { expect, test } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { API, WEB } from './stack';
import { localOnly, salesFixture, signInAs } from './sales-helpers';

test.use({ baseURL: WEB });
const SHEET = fileURLToPath(new URL('../../../crates/api/tests/fixtures/sales/old_sheet_30.csv', import.meta.url));

test('shots', async ({ page, context, request }, info) => {
	test.setTimeout(240_000);
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	const go = async (path: string) => {
		await page.goto(path);
		await page.locator('html[data-hydrated]').waitFor();
		await page.waitForTimeout(500);
	};
	for (const [w, h] of [[1093, 615], [1280, 720], [1366, 768], [1536, 864]]) {
		await page.setViewportSize({ width: w, height: h });
		const shot = async (name: string) => page.screenshot({ path: info.outputPath(`${w}x${h}-${name}.png`) });
		await go('/sales/imports');
		await shot('imports');
		await page.getByTestId('import-open').click();
		await shot('imports-form');
		await page.getByTestId('import-file').setInputFiles(SHEET);
		await page.getByTestId('import-check').click();
		await expect(page.getByTestId('import-check-step')).toBeVisible();
		await shot('imports-check');
		await page.getByTestId('mapping-toggle').click();
		await expect.soft(page.getByTestId('import-start')).toBeInViewport();
		await shot('imports-mapping');
		await page.mouse.wheel(0, 700);
		await page.waitForTimeout(300);
		await expect.soft(page.getByTestId('import-start')).toBeInViewport();
		await shot('imports-mapping-scrolled');
		// Start with no market: the question it waits for comes into view.
		await page.getByTestId('import-start').click();
		await expect.soft(page.getByTestId('import-market-choice')).toBeInViewport();
		await shot('imports-market-missing');

		await go('/sales/companies');
		await shot('companies');
		const search = (await page.getByTestId('company-search').boundingBox())!;
		const menu = (await page.getByTestId('companies-menu').boundingBox())!;
		expect.soft(Math.abs(menu.y + menu.height / 2 - (search.y + search.height / 2)), `toolbar one line at ${w}`).toBeLessThan(6);

		await go(`/companies/${f.people[0] && (f.people[0] as { company_id: string }).company_id}`);
		await shot('company');
		await page.getByTestId('company-details-toggle').click();
		await shot('company-details-open');
	}
	expect(false).toBe(true);
});
