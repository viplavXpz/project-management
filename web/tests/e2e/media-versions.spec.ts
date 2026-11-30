/**
 * Versions and review pages (Plan 3, Task 18): the studio's versions page (create, upload into
 * items, carry over, share and unshare, watermark, re-process, delete) and the review page for
 * studio and client, on desktop and at 375 px.
 *
 * - Ready files come from `POST /api/test/media-fixture` (no worker needed). Most tests run on
 *   the default e2e API with the in-memory store: they check page data, not playback.
 * - Tests that upload through the browser need the API on Garage (`E2E_STORAGE=garage`, see
 *   `media-upload.spec.ts`); the failed-file test also needs the worker (`E2E_WORKER=1`).
 * - The seed: Lead Lena, Artist Arjun (on KES-1), client lead Riya (KES-1 only); KES-1 has the
 *   milestones "Modelling" (internal), "Layout review" and "Final delivery".
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page, type TestInfo } from '@playwright/test';

const API = 'http://127.0.0.1:8080';
const MIB = 1024 * 1024;
const garage = process.env.E2E_STORAGE === 'garage';

test.use({ channel: 'chrome' });
test.describe.configure({ timeout: 120_000 });

interface Seed {
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

const projectApi = () => `/api/projects/${seed.project_visible}`;

async function milestone(req: APIRequestContext, name: string): Promise<string> {
	const list = (await (await req.get(`${projectApi()}/milestones`)).json()) as { id: string; name: string }[];
	const m = list.find((x) => x.name === name);
	expect(m, `milestone ${name}`).toBeTruthy();
	return m!.id;
}

async function newVersion(req: APIRequestContext, milestoneName = 'Layout review'): Promise<{ id: string; number: number }> {
	const res = await req.post(`${projectApi()}/versions`, {
		data: { milestone_id: await milestone(req, milestoneName), kind: 'review' }
	});
	expect(res.status()).toBe(201);
	return res.json();
}

/** A ready fixture file in a new item of the version. */
async function fixtureItem(
	req: APIRequestContext,
	versionId: string,
	fixture: 'video' | 'image' | 'image_alpha' | 'model',
	slotName: string
): Promise<{ file_id: string; slot_id: string }> {
	const res = await req.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, version_id: versionId, fixture, slot_name: slotName }
	});
	expect(res.ok(), `fixture ${fixture}`).toBeTruthy();
	return res.json();
}

async function open(page: Page, path: string) {
	const res = await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
	return res;
}

const versionsPage = () => `/projects/${seed.project_visible}/versions`;
const row = (page: Page, number: number) => page.locator(`[data-testid="version-row"][data-version="${number}"]`);

/** A small file on disk with an MP4 header. */
function mp4OnDisk(info: TestInfo, name: string, size = 2 * MIB): string {
	const path = info.outputPath(name);
	mkdirSync(dirname(path), { recursive: true });
	const data = Buffer.alloc(size, 3);
	data.write('\0\0\0\x18ftypisom', 0, 'latin1');
	writeFileSync(path, data);
	return path;
}

/** Add a new named item to the version row and upload a file into it through the page. */
async function uploadIntoNewItem(page: Page, number: number, itemName: string, file: string) {
	const r = row(page, number);
	await r.getByTestId('item-choice').selectOption({ label: 'A new item…' });
	await r.getByTestId('new-item-name').fill(itemName);
	await r.getByTestId('choose-item').click();
	await r.getByTestId('upload-input').setInputFiles(file);
	await expect(r.getByTestId('upload-row').first()).toHaveAttribute('data-state', /processing|ready/, { timeout: 90_000 });
}

test('lead_creates_version_uploads_two_slots_and_shares', async ({ page }, info) => {
	test.skip(!garage, 'real uploads need the API on Garage (E2E_STORAGE=garage)');
	await signInAs(page, seed.lead_email);
	await open(page, versionsPage());
	const review = page.getByTestId('milestone-versions').filter({ hasText: 'Layout review' });
	await review.getByTestId('new-version').click();
	await expect(row(page, 1)).toBeVisible();

	await uploadIntoNewItem(page, 1, 'Hero 16:9', mp4OnDisk(info, 'hero_by_arjun.mp4'));
	await uploadIntoNewItem(page, 1, 'Cutdown 9:16', mp4OnDisk(info, 'cutdown_by_arjun.mp4'));
	// Both attached: neither upload dropped the other's item.
	await expect(row(page, 1).getByTestId('version-item')).toHaveCount(2);

	// Not ready yet (no worker in this suite): Share is blocked, with the reason as text.
	await expect(row(page, 1).getByTestId('share-blocked')).toContainText('still processing');

	// The fixture endpoint gives ready files; put them into the same items, one at a time.
	const versions = await (await page.request.get(`${projectApi()}/versions`)).json();
	const v = versions.find((x: { number: number }) => x.number === 1);
	for (const item of v.items as { slot_id: string }[]) {
		const ready = await (
			await page.request.post('/api/test/media-fixture', {
				data: { project_id: seed.project_visible, fixture: 'video', kind: 'review' }
			})
		).json();
		const put = await page.request.put(`${projectApi()}/versions/${v.id}/items/${item.slot_id}`, {
			data: { file_id: ready.file_id }
		});
		expect(put.ok()).toBeTruthy();
	}
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(row(page, 1).getByTestId('share-blocked')).toHaveCount(0);

	await row(page, 1).getByTestId('share-button').click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Share V1 with the client?');
	await expect(dialog).toContainText('2 items');
	await expect(dialog).toContainText('Hero 16:9');
	await expect(dialog).not.toContainText('hero_by_arjun');
	await dialog.getByRole('button', { name: 'Share with client' }).click();
	await expect(row(page, 1).getByTestId('version-visibility')).toContainText('Shared');
	await expect(row(page, 1).locator('h3')).toContainText('V1 (client: Version 1)');
	// Frozen now: no more editing, no Delete; Unshare instead.
	await expect(row(page, 1).getByTestId('version-editor')).toHaveCount(0);
	await expect(row(page, 1).getByTestId('delete-version')).toHaveCount(0);
	await row(page, 1).getByTestId('unshare-button').click();
	await page.getByRole('dialog').getByRole('button', { name: 'Unshare' }).click();
	await expect(row(page, 1).getByTestId('version-visibility')).toContainText('Internal (was shared');
});

test('share_disabled_until_ready_with_reason_text', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await open(page, versionsPage());
	const share = row(page, v.number).getByTestId('share-button');
	await expect(share).toHaveAttribute('aria-disabled', 'true');
	const why = row(page, v.number).getByTestId('share-blocked');
	await expect(why).toHaveText('Add at least one file before sharing.');
	// The reason is the button's description, and pressing it opens no dialog.
	const describedBy = await share.getAttribute('aria-describedby');
	expect(describedBy).toBe(await why.getAttribute('id'));
	// Playwright treats aria-disabled as disabled and would wait for it to enable: force the click.
	await share.click({ force: true });
	await expect(page.getByRole('dialog')).toHaveCount(0);
	// The API agrees.
	const res = await page.request.post(`${projectApi()}/versions/${(v as { id: string }).id}/share`);
	expect(res.status()).toBe(422);
	expect((await res.json()).error).toBe('empty_version');
});

test('artist_uploads_internal_version_cannot_share', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	await open(page, versionsPage());
	const r = row(page, v.number);
	await expect(r).toBeVisible();
	await expect(r.getByTestId('version-editor')).toBeVisible();
	await expect(r.getByTestId('share-button')).toHaveCount(0);
	await expect(r.getByTestId('unshare-button')).toHaveCount(0);
	await expect(r.getByTestId('delete-version')).toHaveCount(0);
	await expect(r.getByTestId('version-watermark')).toHaveCount(0);
	await expect(page.getByTestId('project-watermark')).toHaveCount(0);
	// The API refuses too (uniform 404 without version.share).
	const res = await page.request.post(`${projectApi()}/versions/${v.id}/share`);
	expect(res.status()).toBe(404);
});

test('carry_over_item_shows_carried_badge', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const v1 = await newVersion(page.request);
	await fixtureItem(page.request, v1.id, 'image', 'Hero 16:9');
	const v2 = await newVersion(page.request);
	await open(page, versionsPage());
	const r2 = row(page, v2.number);
	await r2.getByTestId('carry-over').filter({ hasText: 'Carry over Hero 16:9 from V1' }).click();
	await expect(r2.getByTestId('version-item')).toHaveCount(1);
	await expect(r2.getByTestId('carried-badge')).toHaveText('Carried over from V1');
	// Nothing left to carry over into V2.
	await expect(r2.getByTestId('carry-over')).toHaveCount(0);
});

test('client_sees_version_1_not_v3_and_no_filenames_or_artist_names', async ({ page, browser }) => {
	// Three versions by the artist; only the third is shared.
	await signInAs(page, seed.artist_email);
	await newVersion(page.request);
	await newVersion(page.request);
	const v3 = await newVersion(page.request);
	await fixtureItem(page.request, v3.id, 'video', 'Hero 16:9');
	await fixtureItem(page.request, v3.id, 'image', 'Still 07');
	await signInAs(page, seed.lead_email);
	const shared = await page.request.post(`${projectApi()}/versions/${v3.id}/share`);
	expect(shared.ok()).toBeTruthy();
	expect((await shared.json()).client_number).toBe(1);

	const client = await browser.newPage();
	await signInAs(client, seed.client_email);
	await open(client, `/projects/${seed.project_visible}`);
	await client.getByTestId('latest-version-link').click();
	await expect(client).toHaveURL(new RegExp(`/versions/${v3.id}`));
	await client.locator('html[data-hydrated]').waitFor();
	await expect(client.getByTestId('review-title')).toHaveText('Version 1');
	await expect(client.getByTestId('comments-placeholder')).toHaveCount(0);
	const texts = [await client.locator('body').innerText()];
	await open(client, versionsPage());
	await expect(client.getByTestId('client-version')).toHaveCount(1);
	texts.push(await client.locator('body').innerText());
	for (const text of texts) {
		expect(text).toContain('Version 1');
		expect(text).not.toMatch(/\bV3\b/);
		expect(text).not.toContain('Arjun');
		expect(text).not.toContain('luma_23976');
		expect(text).not.toContain('grid_3000x2000');
	}
	await client.close();
});

test('client_opening_internal_version_gets_not_found', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	const client = await browser.newPage();
	await signInAs(client, seed.client_email);
	const res = await client.goto(`/projects/${seed.project_visible}/versions/${v.id}`);
	expect(res?.status()).toBe(404);
	await expect(client.getByRole('heading', { level: 1 })).toContainText(/not found/i);
	await expect(client.locator('body')).not.toContainText('Still 07');
	await client.close();
});

test('failed_file_shows_reason_and_reprocess', async ({ page }) => {
	test.skip(!garage || process.env.E2E_WORKER !== '1', 'needs real uploads and the worker (E2E_STORAGE=garage, E2E_WORKER=1)');
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await open(page, versionsPage());
	const r = row(page, v.number);
	await r.getByTestId('item-choice').selectOption({ label: 'A new item…' });
	await r.getByTestId('new-item-name').fill('Product 3D');
	await r.getByTestId('choose-item').click();
	await r.getByTestId('upload-input').setInputFiles('tests/fixtures/media/model_invalid.glb');
	const item = r.getByTestId('version-item');
	await expect(item).toHaveAttribute('data-status', 'failed', { timeout: 120_000 });
	await expect(item.getByTestId('item-status')).toContainText('Failed: This 3D model has errors.');
	await expect(item.getByTestId('reprocess')).toBeVisible();
	await expect(r.getByTestId('share-blocked')).toContainText('could not be prepared (Product 3D)');
});

test('review_page_phone_layout_at_375px', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'video', 'Hero 16:9');
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	await page.setViewportSize({ width: 375, height: 812 });
	await open(page, `/projects/${seed.project_visible}/versions/${v.id}`);
	await expect(page.getByTestId('media-stage')).toBeVisible();
	const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
	expect(overflow).toBeLessThanOrEqual(0);
	const bar = page.getByTestId('bottom-bar');
	await expect(bar).toBeVisible();
	const box = await bar.boundingBox();
	expect(box!.y + box!.height).toBeLessThanOrEqual(812 + 1);
	for (const name of ['Previous frame', 'Next frame']) {
		const b = await page.getByRole('button', { name }).boundingBox();
		expect(b!.width).toBeGreaterThanOrEqual(44);
		expect(b!.height).toBeGreaterThanOrEqual(44);
	}
	// The bottom bar moves to the next item.
	await bar.getByRole('button', { name: 'Next item' }).click();
	await expect(page.getByTestId('file-details')).toContainText('Still 07');
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'image');
	// The versions page fits too.
	await open(page, versionsPage());
	const overflow2 = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
	expect(overflow2).toBeLessThanOrEqual(0);
});

test('versions_page_keyboard_only_journey', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, versionsPage());
	// Tab to "New version" on Layout review and press Enter.
	const create = page
		.getByTestId('milestone-versions')
		.filter({ hasText: 'Layout review' })
		.getByTestId('new-version');
	for (let i = 0; i < 40 && !(await create.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(create).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(row(page, 1)).toBeVisible();
	// Focus stays on the button (no jump to the top of the page).
	await expect(create).toBeFocused();
	// On to the new version's item form: choose "A new item…", name it, submit with Enter.
	const choice = row(page, 1).getByTestId('item-choice');
	for (let i = 0; i < 40 && !(await choice.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(choice).toBeFocused();
	await page.keyboard.press('Tab');
	await expect(row(page, 1).getByTestId('new-item-name')).toBeFocused();
	await page.keyboard.type('Hero 16:9');
	await page.keyboard.press('Enter');
	// Straight to the item's file chooser.
	await expect(row(page, 1).getByRole('button', { name: 'Choose a file' })).toBeFocused();
	await expect(row(page, 1).getByRole('heading', { name: 'Upload into Hero 16:9' })).toBeVisible();
	// An empty name is refused with a sentence linked to the field.
	await row(page, 1).getByTestId('new-item-name').fill('');
	await row(page, 1).getByTestId('new-item-name').press('Enter');
	await expect(row(page, 1).getByTestId('new-item-name')).toHaveAttribute('aria-invalid', 'true');
});

test('versions_axe_clean', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	await fixtureItem(page.request, v.id, 'video', 'Hero 16:9');
	await page.request.post(`${projectApi()}/versions/${v.id}/share`);
	await newVersion(page.request);
	const scan = async (p: Page, path: string) => {
		await open(p, path);
		const result = await new AxeBuilder({ page: p })
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.exclude('[data-testid="watermark"]')
			.analyze();
		expect(result.violations, `${path}: ${JSON.stringify(result.violations.map((x) => x.id))}`).toEqual([]);
	};
	await scan(page, versionsPage());
	await scan(page, `${versionsPage()}/${v.id}`);
	// axe needs a page from a context it can open its own frames in (not browser.newPage()).
	const ctx = await browser.newContext();
	const client = await ctx.newPage();
	await signInAs(client, seed.client_email);
	await scan(client, versionsPage());
	await scan(client, `${versionsPage()}/${v.id}`);
	await ctx.close();
});
