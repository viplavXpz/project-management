import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { PROD_API } from './stack';

// XSEC-3: a download really saves the file under the production Content-Security-Policy (the dev
// server sends none, so only this run can tell), and a link that does not answer shows the
// sentence and leaves the app where it is. Runs only with playwright.prod.config.ts (Garage).

const STORAGE = 'http://localhost:3900';
const ORIGINAL = readFileSync(
	fileURLToPath(new URL('../fixtures/media/renditions/image/image_full.jpg', import.meta.url))
);
const SENTENCE = /This download link has expired, or the file is no longer in storage/;

interface Seed {
	admin_email: string;
	lead_email: string;
	client_email: string;
	client_user_id: string;
	project_visible: string;
}
let seed: Seed;
let violations: string[];

test.beforeEach(async ({ page }) => {
	const res = await page.request.post(`${PROD_API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
	violations = [];
	page.on('console', (m) => {
		if (/Content Security Policy|Refused to|violates/i.test(m.text())) violations.push(m.text());
	});
});

async function signInAs(page: Page, email: string) {
	await page.context().clearCookies();
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

/** A brief image and its Download button on the brief page. */
async function briefRow(page: Page) {
	await signInAs(page, seed.admin_email);
	const made = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, kind: 'brief', fixture: 'image', uploaded_by: seed.client_user_id }
	});
	expect(made.ok(), 'brief fixture').toBeTruthy();
	await open(page, `/projects/${seed.project_visible}/brief`);
	return page.getByTestId('brief-row').first();
}

async function savedBytes(page: Page, click: () => Promise<void>) {
	const download = page.waitForEvent('download', { timeout: 15_000 });
	await click();
	const d = await download;
	expect(await d.failure()).toBeNull();
	return { name: d.suggestedFilename(), bytes: readFileSync((await d.path())!) };
}

test('brief_file_is_saved_under_the_production_csp', async ({ page }) => {
	const row = await briefRow(page);
	const saved = await savedBytes(page, () => row.getByRole('button', { name: /Download/ }).click());
	expect(saved.name).toBe('grid_3000x2000.jpg');
	expect(saved.bytes.equals(ORIGINAL)).toBeTruthy();
	await expect(page).toHaveURL(/\/brief$/);
	await expect(row).toBeVisible();
	expect(page.context().pages()).toHaveLength(1);
	expect(violations).toEqual([]);
});

test('released_master_is_saved_under_the_production_csp', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	await page.getByRole('button', { name: 'Start the final version' }).click();
	const version = page.getByTestId('final-version').first();
	await expect(version.getByRole('heading', { name: /Final version 1/ })).toBeVisible();
	expect(
		(
			await page.request.post('/api/test/decisions-fixture', {
				data: { project_id: seed.project_visible, state: 'ready_to_release' }
			})
		).ok()
	).toBeTruthy();
	const finals = await (await page.request.get(`/api/projects/${seed.project_visible}/delivery`)).json();
	expect(
		(
			await page.request.post('/api/test/media-fixture', {
				data: {
					project_id: seed.project_visible,
					version_id: finals.finals[0].id,
					fixture: 'image',
					slot_name: 'Hero still'
				}
			})
		).ok()
	).toBeTruthy();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await version.getByRole('button', { name: 'Release to client' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Release to client' }).click();
	await expect(version).toContainText('Released to the client');

	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	const item = page.getByTestId('final-item').filter({ hasText: 'Hero still' });
	const saved = await savedBytes(page, () => item.getByRole('button', { name: /Download/ }).click());
	expect(saved.bytes.equals(ORIGINAL), 'the unwatermarked original').toBeTruthy();
	await expect(page).toHaveURL(/\/files#finals$/);
	expect(violations).toEqual([]);
});

for (const [what, spoil] of [
	// Garage answers 403 to a link whose signature does not hold, as it does to an expired one.
	['expired', (u: URL) => u.searchParams.set('X-Amz-Signature', '0'.repeat(64))],
	['unreachable', (u: URL) => (u.port = '3999')]
] as const) {
	test(`${what}_link_shows_the_sentence_and_stays_in_the_app`, async ({ page }) => {
		const row = await briefRow(page);
		await page.route('**/api/projects/*/files/*/download', async (route) => {
			const res = await route.fetch();
			const body = await res.json();
			const url = new URL(body.url);
			expect(url.origin).toBe(STORAGE);
			spoil(url);
			await route.fulfill({ response: res, json: { ...body, url: url.toString() } });
		});
		let downloads = 0;
		page.on('download', () => downloads++);
		const before = page.url();
		await row.getByRole('button', { name: /Download/ }).click();
		await expect(row).toContainText(SENTENCE);
		expect(page.url()).toBe(before);
		expect(page.context().pages()).toHaveLength(1);
		expect(downloads).toBe(0);
	});
}
