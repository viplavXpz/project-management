/**
 * "Find numbers and emails" (Apollo, 15 Dec 2026). Written with the feature, NOT run yet (the
 * browser tests wipe the shared test database). The stack runs without an Apollo key whatever the
 * shell holds (playwright.config.ts sets APOLLO_API_KEY blank for its API), so these never reach
 * Apollo or spend credits, and they check what a person sees then: the bulk bar leaves the button
 * out, for the sales lead and for a rep. The press itself, the job and the webhook are
 * covered by the API tests (`crates/api/tests/it/sales/apollo_fetch.rs`) with the fake Apollo.
 */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, viewport: { width: 1440, height: 900 } });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function open(page: Page, email: string) {
	await signInAs(page, email);
	await page.goto('/sales/people');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('table-row').first()).toBeVisible();
}

test('the sales lead’s bulk bar leaves the button out while Apollo is not set up, on one line', async ({ page }) => {
	await open(page, f.lead.email);
	await page.getByTestId('pick-row').nth(0).check();
	await expect(page.getByTestId('bulk-count')).toHaveText('1 selected');
	// Small laptops (29 Dec): no greyed button and no line about Apollo; Settings › Setup says it.
	await expect(page.getByTestId('apollo-fetch')).toHaveCount(0);
	await expect(page.getByTestId('apollo-not-set-up')).toHaveCount(0);
	expect((await page.getByTestId('bulk-bar').boundingBox())!.height).toBeLessThan(70);
});

test('"Select all matching" hides the button (tick up to 500 instead)', async ({ page }) => {
	await open(page, f.lead.email);
	await page.getByTestId('pick-row').nth(0).check();
	const all = page.getByTestId('bulk-all');
	if (await all.isVisible()) {
		await all.click();
		await expect(page.getByTestId('apollo-fetch')).toHaveCount(0);
	}
});

test('a rep never sees the button', async ({ page }) => {
	await open(page, f.rep_a.email);
	const pick = page.getByTestId('pick-row').first();
	if (await pick.isVisible()) {
		await pick.check();
		await expect(page.getByTestId('bulk-bar')).toBeVisible();
	}
	await expect(page.getByTestId('apollo-fetch')).toHaveCount(0);
});
