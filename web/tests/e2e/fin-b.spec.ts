/**
 * Finishing round FIN-B: browser tests for
 * - CLIENT-6: unsent comment text survives the session ending and signing in again;
 * - STUDIO-8: a shared version emptied by an Admin's media delete says why (and what to do);
 * - reprocess: a failed file can be processed again from the versions page (needs Garage and the
 *   media worker: E2E_STORAGE=garage, E2E_WORKER=1).
 */
import { expect, test } from '@playwright/test';
import { API, WEB } from './stack';
import { openReview, reviewFixture, seed, signInAs } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });
test.describe.configure({ timeout: 120_000 });

const garage = process.env.E2E_STORAGE === 'garage';

test('unsent_comment_text_survives_the_session_ending (CLIENT-6)', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await page.getByTestId('comment-whole').click();
	const box = page.getByTestId('composer').getByRole('textbox');
	await box.fill('Keep this unsent note');

	// The session ends while the person types: saving says so and offers the way back.
	await page.context().clearCookies();
	await page.getByTestId('composer-save').click();
	const message = page.getByTestId('form-message');
	await expect(message).toContainText('Your session has ended');
	const link = message.getByRole('link', { name: 'Sign in again' });
	await expect(link).toBeVisible();
	await expect(page.getByTestId('composer-kept')).toContainText('Your text is kept');

	// Signing in again and coming back to the version: the text is in the composer.
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('Keep this unsent note');

	// Saving it clears what was kept: the next composer starts empty.
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('');
});

test('shared_version_emptied_by_a_media_delete_says_why (STUDIO-8)', async ({ page, browser, request }) => {
	const s = await seed(request);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	// An Admin archives the project and deletes its media.
	const admin = await browser.newContext({ baseURL: WEB });
	const ap = await admin.newPage();
	await signInAs(ap, s.admin_email);
	const project = await (await ap.request.get(`/api/projects/${f.project_id}`)).json();
	expect((await ap.request.post(`/api/projects/${f.project_id}/archive`)).ok()).toBeTruthy();
	const del = await ap.request.post(`/api/admin/projects/${f.project_id}/media/delete`, {
		data: { confirm_code: project.code }
	});
	expect(del.ok(), await del.text()).toBeTruthy();
	await admin.close();

	// The Lead opens the version that is still shared, now with no files.
	await signInAs(page, f.lead.email);
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await page.locator('html[data-hydrated]').waitFor();
	const empty = page.getByTestId('no-items');
	await expect(empty).toContainText('This version is shared but has no files');
	await expect(empty).toContainText('an Admin can restore it from the project page for 30 days');
});

test('a_failed_file_is_processed_again_from_the_versions_page', async ({ page, request }) => {
	test.skip(
		!garage || process.env.E2E_WORKER !== '1',
		'needs real uploads and the worker (E2E_STORAGE=garage, E2E_WORKER=1)'
	);
	const s = await seed(request);
	await signInAs(page, s.lead_email);
	const ms = (await (await page.request.get(`/api/projects/${s.project_visible}/milestones`)).json()) as {
		id: string;
		name: string;
	}[];
	const m = ms.find((x) => x.name === 'Layout review')!;
	const v = await (
		await page.request.post(`/api/projects/${s.project_visible}/versions`, {
			data: { milestone_id: m.id, kind: 'review' }
		})
	).json();
	await page.goto(`/projects/${s.project_visible}/versions`);
	await page.locator('html[data-hydrated]').waitFor();
	const add = page.getByTestId('milestone-versions').filter({ hasText: 'Layout review' });
	await add.getByTestId('add-files-input').setInputFiles('tests/fixtures/media/model_invalid.glb');
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet.getByTestId('add-files-start')).not.toHaveAttribute('aria-disabled', 'true', { timeout: 15_000 });
	await sheet.getByTestId('item-name-input').fill('Product 3D');
	await sheet.getByTestId('add-files-start').click();
	await expect(add.getByTestId('upload-row').first()).toHaveAttribute('data-state', /processing|ready|failed/, { timeout: 60_000 });
	await page.goto(`/projects/${s.project_visible}/versions?open=${v.id}`);
	const row = page.getByTestId('version-detail');
	const item = row.getByTestId('version-item');
	await expect(item).toHaveAttribute('data-status', 'failed', { timeout: 120_000 });
	// Process again: the button queues another run (a second job for the file), which fails the
	// same way for the same broken model, and the item says so again.
	const reprocess = page.waitForResponse((r) => r.url().includes('/reprocess') && r.request().method() === 'POST');
	await item.getByTestId('reprocess').click();
	expect((await reprocess).status()).toBe(202);
	await expect(item).toHaveAttribute('data-status', 'failed', { timeout: 120_000 });
	await expect(item.getByTestId('item-status')).toContainText('Failed: This 3D model has errors.');
});
