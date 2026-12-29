/** Temporary: screenshots for the 29 Dec phones change. Deleted before the last commit. */
import { expect, test } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { API, WEB } from './stack';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';

test.use({ baseURL: WEB });

const SHEET = fileURLToPath(new URL('../../../crates/api/tests/fixtures/sales/old_sheet_30.csv', import.meta.url));

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok()).toBeTruthy();
	f = await salesFixture(request);
});

test('shots', async ({ page }, info) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/imports');
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('import-open').click();
	await page.getByTestId('import-file').setInputFiles(SHEET);
	await page.getByTestId('import-check').click();
	await page.getByLabel('India', { exact: true }).check();
	await page.getByTestId('import-start').click();
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
	const shoot = async (name: string) => {
		for (const [width, height] of [[1366, 768], [1093, 615]]) {
			await page.setViewportSize({ width, height });
			await page.screenshot({ path: info.outputPath(`${name}-${width}x${height}.png`) });
		}
	};
	await page.getByTestId('import-summary').scrollIntoViewIfNeeded();
	await shoot('import-summary');
	await page.goto('/sales/people');
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('add-person').click();
	const dialog = page.getByRole('dialog', { name: 'Add a lead' });
	await dialog.getByTestId('new-name').fill('Landline Only');
	await dialog.getByTestId('new-phone').fill('080 4123 4567');
	await dialog.getByTestId('new-save').click();
	await expect(dialog).toContainText('This is a landline or customer-care number.');
	await shoot('add-lead-landline');
	expect(false).toBe(true);
});
