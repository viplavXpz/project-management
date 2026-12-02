/**
 * Brief and references, Final delivery and Admin → Jobs (Plan 3, Task 19).
 *
 * Ready files come from `POST /api/test/media-fixture` (no worker needed) and a dead job from
 * `POST /api/test/dead-job`.
 *
 * - Tests that download (and the real upload from a phone) need signed URLs a browser can fetch,
 *   i.e. the API on the Garage store (`STORAGE_PROVIDER=s3`, CORS for the web origin). With the
 *   in-memory store (`memory://` URLs) they are skipped; the rest run on either store.
 * - The real upload also needs E2E_STORAGE=garage (see `media-upload.spec.ts`).
 * - Runs on Playwright's `chrome` channel (D28), like the other media specs.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

const FIXTURE_ORIGINAL = fileURLToPath(new URL('../fixtures/media/renditions/image/image_full.jpg', import.meta.url));

test.use({ channel: 'chrome' });

interface Seed {
	admin_email: string;
	lead_email: string;
	artist_email: string;
	client_email: string;
	client_user_id: string;
	project_visible: string;
	project_hidden: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	await page.context().clearCookies();
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

/** A ready brief image on the visible project, uploaded by the client. */
async function clientBrief(page: Page): Promise<string> {
	const made = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, kind: 'brief', fixture: 'image', uploaded_by: seed.client_user_id }
	});
	expect(made.ok(), 'brief fixture').toBeTruthy();
	return (await made.json()).file_id;
}

/** Skip when the API hands out `memory://` links, which a browser cannot download. */
async function needsRealStorage(page: Page, file: string) {
	const m = await (await page.request.get(`/api/projects/${seed.project_visible}/files/${file}/media`)).json();
	const url: string = m.sources?.[0]?.url ?? '';
	test.skip(!/^https?:/.test(url), 'needs the Garage object store (STORAGE_PROVIDER=s3), not memory://');
}

/** As the lead: start the final version on the delivery page and put a ready master on it. */
async function finalWithMaster(page: Page): Promise<{ version: string; file: string }> {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	await page.getByRole('button', { name: 'Add final files' }).click();
	const version = page.getByTestId('final-version').first();
	await expect(version.getByRole('heading', { name: /^Final 1/ })).toBeVisible();
	// A release needs the confirmed plan and the approved final review (Plan 4 D23, no override).
	const ready = await page.request.post('/api/test/decisions-fixture', {
		data: { project_id: seed.project_visible, state: 'ready_to_release' }
	});
	expect(ready.ok(), 'ready to release').toBeTruthy();
	const finals = await (await page.request.get(`/api/projects/${seed.project_visible}/delivery`)).json();
	const versionId: string = finals.finals[0].id;
	const made = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, version_id: versionId, fixture: 'image', slot_name: 'Hero still' }
	});
	expect(made.ok(), 'final fixture').toBeTruthy();
	return { version: versionId, file: (await made.json()).file_id };
}

test('client_uploads_a_brief_on_phone', async ({ page }, info) => {
	test.skip(process.env.E2E_STORAGE !== 'garage', 'a real upload needs the API on Garage');
	await page.setViewportSize({ width: 375, height: 812 });
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}/brief`);
	const path = info.outputPath('brief.pdf');
	const pdf = Buffer.from('%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n');
	writeFileSync(path, pdf);
	const chooser = page.waitForEvent('filechooser');
	await page.getByRole('button', { name: 'Add files' }).click();
	await (await chooser).setFiles(path);
	// Said per file, before it goes: a client's note cannot be changed later.
	await page.getByLabel(/^brief\.pdf, .* What is this\?/).fill('Use the blue logo');
	await page.getByRole('button', { name: 'Add file' }).click();
	const row = page.getByTestId('brief-row').filter({ hasText: 'brief.pdf' });
	await expect(row).toBeVisible({ timeout: 60_000 });
	await expect(row).toContainText('Riya');
	await expect(row).toContainText('Use the blue logo');
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBeTruthy();
});

test('artist_on_project_downloads_client_brief', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	const file = await clientBrief(page);
	await signInAs(page, seed.artist_email);
	await open(page, `/projects/${seed.project_visible}/brief`);
	const row = page.getByTestId('brief-row').first();
	await expect(row).toContainText('grid_3000x2000.jpg');
	await expect(row).toContainText('Riya');
	// The artist did not upload it and has no project.edit: no Remove.
	await expect(row.getByRole('button', { name: /Remove/ })).toHaveCount(0);
	await needsRealStorage(page, file);
	const download = page.waitForEvent('download');
	await row.getByRole('button', { name: /Download/ }).click();
	expect((await download).suggestedFilename()).toBe('grid_3000x2000.jpg');
});

test('other_project_client_cannot_see_brief', async ({ page }) => {
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_hidden}/brief`);
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	await open(page, `/projects/${seed.project_hidden}/delivery`);
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('client_sees_no_finals_before_release', async ({ page }) => {
	await finalWithMaster(page);
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	await expect(page.getByTestId('finals-empty')).toContainText('They come here');
	await expect(page.getByRole('button', { name: /Download/ })).toHaveCount(0);
	await expect(page.locator('body')).not.toContainText('grid_3000x2000.jpg');
});

test('studio_releases_finals_and_client_downloads_unwatermarked', async ({ page }) => {
	const { file } = await finalWithMaster(page);
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	const version = page.getByTestId('final-version').first();
	await expect(version.getByTestId('final-item')).toContainText('Arrived intact');
	await version.getByRole('button', { name: 'Deliver to client' }).click();
	const dialog = page.getByRole('dialog');
	// P-1, P-6: the dialog is labelled with what the client will see, and says how the client is told (STUDIO-3: the e2e stack sends email and WhatsApp).
	await expect(dialog).toContainText('What the client will see:');
	await expect(dialog).toContainText('Hero still');
	await expect(dialog).not.toContainText('grid_3000x2000');
	await expect(dialog).toContainText('The client is notified by email and WhatsApp.');
	// Plan 3B D11: a release can be taken back, so the dialog no longer says it cannot.
	await expect(dialog).toContainText('You can take them back later; anything the client already downloaded stays with them.');
	await expect(dialog).not.toContainText('cannot be taken back');
	await dialog.getByRole('button', { name: 'Deliver to client' }).click();
	await expect(version).toContainText(/Delivered \d/);
	await expect(version.getByRole('button', { name: 'Deliver to client' })).toHaveCount(0);
	// Released: no more Rename, Replace or Remove, and a link to send.
	await expect(version.getByTestId('master-actions')).toHaveCount(0);
	await expect(version.getByTestId('send-link')).toContainText('is notified by email and WhatsApp');

	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	const item = page.getByTestId('final-item').filter({ hasText: 'Hero still' });
	await expect(item).toContainText('Image');
	// The old address landed on the one Files page.
	await expect(page).toHaveURL(new RegExp(`/projects/${seed.project_visible}/files#finals$`));
	// Clients never see the original file name.
	await expect(page.locator('body')).not.toContainText('grid_3000x2000.jpg');
	await needsRealStorage(page, file);
	const download = page.waitForEvent('download');
	await item.getByRole('button', { name: /Download/ }).click();
	const saved = await (await download).path();
	expect(readFileSync(saved!).equals(readFileSync(FIXTURE_ORIGINAL)), 'the unwatermarked original').toBeTruthy();

	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	const log = page.getByTestId('download-log');
	await expect(log).toContainText('Riya');
	// QA3-9: "Riya (client)", with the space.
	await expect(log).toContainText('Riya (client)');
	await expect(log.locator('time')).toHaveCount(1);
});

test('final_files_stand_on_the_project_page_and_stay_after_the_download', async ({ page }) => {
	const { version, file } = await finalWithMaster(page);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/versions/${version}/release`)).ok()).toBeTruthy();
	await needsRealStorage(page, file);
	await signInAs(page, seed.client_email);
	// One project: the home is its page, with the files on top and one tap to each.
	await open(page, '/');
	const card = page.getByTestId('finals-card');
	await expect(card.getByRole('heading')).toHaveText('Your final files are ready');
	await expect(card).toContainText(/\d+(\.\d)? KB/);
	await expect(page.locator('body')).not.toContainText('grid_3000x2000.jpg');
	const download = page.waitForEvent('download');
	await card.getByRole('button', { name: 'Download, Hero still' }).click();
	expect(readFileSync((await (await download).path())!).equals(readFileSync(FIXTURE_ORIGINAL))).toBeTruthy();
	await expect(card.getByRole('button', { name: 'Download again, Hero still' })).toBeVisible();
	// The next visit: one line, and still there.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(card).toContainText('Download started');
	await card.getByRole('button', { name: 'Download again' }).click();
	await expect(card.getByRole('button', { name: 'Download again, Hero still' })).toBeVisible();
});

test('admin_replays_a_dead_job', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	const file = await clientBrief(page);
	const dead = await page.request.post('/api/test/dead-job', { data: { file_id: file } });
	expect(dead.ok()).toBeTruthy();
	await open(page, '/admin');
	await page.getByRole('navigation', { name: 'Admin' }).getByRole('link', { name: 'Health' }).click();
	const stopped = page.getByTestId('problem-row').filter({ hasText: 'Process image stopped' });
	// QA3-5: a dead job does not retry on its own, and has no "next try".
	await expect(stopped).toContainText('will not run again on its own');
	await expect(stopped).not.toContainText('Next try');
	// The facts are one click away.
	await page.getByRole('button', { name: 'Details' }).click();
	const row = page.getByTestId('job-row').first();
	await expect(row).toContainText('Process image');
	await expect(row).toContainText('Attempts 5 of 5');
	await expect(row).toContainText('tool_failed');
	await stopped.getByRole('button', { name: /Try again/ }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Try again' }).click();
	await expect(page.getByTestId('problem-row').filter({ hasText: 'Process image stopped' })).toHaveCount(0);
});

test('replace_master_opens_its_uploader', async ({ page }) => {
	// Opening Replace once crashed the page (the uploader's `busy` was bound to undefined).
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await finalWithMaster(page);
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	const item = page.getByTestId('final-version').first().getByTestId('final-item');
	await item.getByTestId('replace-master').click();
	await expect(item.getByTestId('upload-input')).toBeAttached();
	await expect(page.getByRole('heading', { name: 'Something went wrong' })).toHaveCount(0);
	expect(errors).toEqual([]);
});

test('unreleased_master_is_renamed_removed_and_final_deleted (P-1, P-2)', async ({ page }) => {
	await finalWithMaster(page);
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	const version = page.getByTestId('final-version').first();
	// The one master (not filtered by its name, which this test changes).
	const item = version.getByTestId('final-item');
	await expect(item).toHaveCount(1);
	await expect(item).toContainText('Hero still');
	// Rename before release: the name is what the client's download is called.
	await item.getByTestId('rename-item-button').click();
	await item.getByLabel(/New name for/).fill('Hero 16:9');
	await item.getByRole('button', { name: 'Save name' }).click();
	await expect(item.getByTestId('slot-name').filter({ hasText: 'Hero 16:9' })).toBeVisible();
	// A wrong master can be taken out…
	await item.getByTestId('remove-master').click();
	await page.getByRole('dialog').getByRole('button', { name: 'Remove file' }).click();
	await expect(version.getByTestId('final-item')).toHaveCount(0);
	// …and a mistaken (now empty) final version deleted.
	await version.getByTestId('delete-final').click();
	await page.getByRole('dialog').getByRole('button', { name: 'Delete it' }).click();
	await expect(page.getByTestId('no-finals')).toBeVisible();
	await expect(page.getByRole('button', { name: 'Add final files' })).toBeVisible();
});

test('delivery_upload_asks_for_item_names_and_defaults_to_final_file_n (P-1, S-1)', async ({ page }, info) => {
	test.skip(process.env.E2E_STORAGE !== 'garage', 'a real upload needs the API on Garage');
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/delivery`);
	await page.getByRole('button', { name: 'Add final files' }).click();
	// The old address lands on the one Files page.
	await expect(page).toHaveURL(new RegExp(`/projects/${seed.project_visible}/files#finals$`));
	const version = page.getByTestId('final-version').first();
	const path = info.outputPath('hero_by_arjun_v0042.jpg');
	writeFileSync(path, readFileSync(FIXTURE_ORIGINAL));
	await version.getByTestId('upload-input').last().setInputFiles(path);
	// The naming step: one field per file, empty (the server names it), never the file's stem.
	const naming = version.getByTestId('name-items');
	await expect(naming).toContainText('The client sees these names');
	const field = naming.getByTestId('item-name-input');
	await expect(field).toHaveValue('');
	await naming.getByTestId('start-named-upload').click();
	await expect(version.getByTestId('upload-row').first()).toHaveAttribute('data-state', /processing|ready/, { timeout: 90_000 });
	// A row shows "processing" as soon as its upload completes, while the browser is still putting
	// the file into its item, so wait for the final version to hold it.
	const itemNames = async (): Promise<string[]> => {
		const finals = await (await page.request.get(`/api/projects/${seed.project_visible}/delivery`)).json();
		return finals.finals[0].items.map((i: { slot_name: string }) => i.slot_name);
	};
	await expect.poll(async () => (await itemNames()).length, { timeout: 30_000 }).toBe(1);
	const names = await itemNames();
	expect(names).toEqual([expect.stringMatching(/^Final file \d+$/)]);
	expect(names.join(' ')).not.toContain('arjun');
});

test('studio_brief_upload_warns_that_clients_see_file_names (S-2) and previews images only (P-9)', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await clientBrief(page);
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/brief`);
	await expect(page.getByTestId('brief-names-hint')).toContainText('the client included, sees these files under their own file names');
	const row = page.getByTestId('brief-row').first();
	await expect(row.getByRole('button', { name: /^Look at / })).toBeVisible();
});

test('lead_without_settings_manage_has_no_jobs_page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/admin/jobs');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('brief_and_delivery_axe_clean', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await clientBrief(page);
	await finalWithMaster(page);
	for (const email of [seed.lead_email, seed.client_email]) {
		await signInAs(page, email);
		for (const path of ['brief', 'delivery']) {
			await open(page, `/projects/${seed.project_visible}/${path}`);
			const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
			expect(results.violations, `${email} ${path}`).toEqual([]);
		}
	}
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/jobs');
	expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

test('delivery_usable_at_375px', async ({ page }) => {
	const { version } = await finalWithMaster(page);
	await page.request.post(`/api/projects/${seed.project_visible}/versions/${version}/release`);
	await page.setViewportSize({ width: 375, height: 812 });
	for (const email of [seed.lead_email, seed.client_email]) {
		await signInAs(page, email);
		for (const path of ['brief', 'delivery']) {
			await open(page, `/projects/${seed.project_visible}/${path}`);
			expect(
				await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
				`${email} ${path}: no horizontal scroll`
			).toBeTruthy();
		}
		const buttons = page.getByRole('button', { name: /Download/ });
		for (let i = 0; i < (await buttons.count()); i++) {
			const box = await buttons.nth(i).boundingBox();
			expect(box!.height).toBeGreaterThanOrEqual(44);
		}
	}
});
