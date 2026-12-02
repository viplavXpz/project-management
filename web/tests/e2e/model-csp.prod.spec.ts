import { expect, test, type Page } from '@playwright/test';
import { PROD_API } from './stack';

// A textured (KTX2) model under the production Content-Security-Policy, which has no 'unsafe-eval'.
// The dev server sends no policy, so only this run can tell (scripts/patch-basis.mjs). Runs only with
// playwright.prod.config.ts.

let errors: string[];

async function openModel(page: Page) {
	expect((await page.request.post(`${PROD_API}/api/test/seed`)).ok(), 'the test seed must succeed').toBeTruthy();
	const made = await page.request.post('/api/test/review-fixture', { data: { state: 'shared', kind: 'model' } });
	expect(made.ok(), await made.text()).toBeTruthy();
	const f = await made.json();
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: f.client_lead.email } })).status()).toBe(204);
	errors = [];
	page.on('console', (m) => void (m.type() === 'error' && errors.push(m.text())));
	page.on('pageerror', (e) => void errors.push(e.message));
	const transcoder = page.waitForResponse((r) => r.url().endsWith('/vendor/basis/basis_transcoder.js'));
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await transcoder;
	return page.getByTestId('model-viewer');
}

test('ktx2_model_is_shown_under_the_production_csp', async ({ page }) => {
	const viewer = await openModel(page);
	await expect(viewer).toHaveAttribute('data-state', 'ready', { timeout: 30_000 });
	expect(errors).toEqual([]);
});

test('a_dead_transcoder_worker_ends_in_the_fallback_with_a_retry', async ({ page }) => {
	let broken = true;
	await page.route('**/vendor/basis/basis_transcoder.js', (r) =>
		broken ? r.fulfill({ contentType: 'text/javascript', body: 'throw new Error("no transcoder")' }) : r.continue()
	);
	const viewer = await openModel(page);
	await expect(viewer).toHaveAttribute('data-state', 'fallback', { timeout: 20_000 });
	await expect(page.getByTestId('model-fallback')).toContainText('could not be loaded');
	broken = false;
	await page.getByTestId('model-retry').click();
	await expect(viewer).toHaveAttribute('data-state', 'ready', { timeout: 30_000 });
});

test('a_silent_transcoder_is_given_up_after_a_minute', async ({ page }) => {
	await page.clock.install();
	await page.route('**/vendor/basis/basis_transcoder.js', (r) =>
		r.fulfill({ contentType: 'text/javascript', body: 'var BASIS = () => {};' })
	);
	const viewer = await openModel(page);
	await expect(viewer).toHaveAttribute('data-state', 'loading');
	await page.waitForTimeout(2_000);
	// The first failure fetches fresh links and tries once more; the second one is shown.
	await expect(async () => {
		await page.clock.fastForward(61_000);
		await expect(viewer).toHaveAttribute('data-state', 'fallback', { timeout: 1_000 });
	}).toPass({ timeout: 30_000 });
});
