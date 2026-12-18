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
import { API, WEB } from './stack';
import { pickOption } from './controls';
import { bottomBar } from './nav';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

const MIB = 1024 * 1024;
const garage = process.env.E2E_STORAGE === 'garage';

test.use({ channel: 'chrome' });
test.describe.configure({ timeout: 120_000 });

interface Seed {
	lead_email: string;
	lead_user_id: string;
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

/** A small file on disk with an MP4 header. */
function mp4OnDisk(info: TestInfo, name: string, size = 2 * MIB): string {
	const path = info.outputPath(name);
	mkdirSync(dirname(path), { recursive: true });
	const data = Buffer.alloc(size, 3);
	data.write('\0\0\0\x18ftypisom', 0, 'latin1');
	writeFileSync(path, data);
	return path;
}

/** The side panel of one version ("Files and sharing"), opened by its address like a link. */
async function openDetails(page: Page, versionId: string) {
	await open(page, `${versionsPage()}?open=${versionId}`);
	await expect(page.getByTestId('version-detail')).toBeVisible();
	return page.getByTestId('version-detail');
}
const listRow = (page: Page, title: string) => page.getByTestId('version-row').filter({ hasText: title });

/** Add files to Layout review through the page: chooser first, then the one sheet. */
async function addFilesThroughPage(page: Page, files: string[], milestoneName = 'Layout review') {
	const section = page.getByTestId('milestone-versions').filter({ hasText: milestoneName });
	await section.getByTestId('add-files-input').setInputFiles(files);
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet).toBeVisible();
	await expect(sheet.getByTestId('add-files-start')).not.toHaveAttribute('aria-disabled', 'true', { timeout: 15_000 });
	return sheet;
}

test('lead_adds_files_the_draft_is_made_and_shared_once_every_file_arrived', async ({ page }, info) => {
	test.skip(!garage, 'real uploads need the API on Garage (E2E_STORAGE=garage)');
	await signInAs(page, seed.lead_email);
	await open(page, versionsPage());
	// Nothing was made yet: no draft, and the empty state says so.
	await expect(listRow(page, 'Draft')).toHaveCount(0);
	// The chooser comes first; names are neutral, never the file's name (it carries an artist's).
	const sheet = await addFilesThroughPage(page, [mp4OnDisk(info, 'hero_by_arjun.mp4'), mp4OnDisk(info, 'cutdown_by_arjun.mp4')]);
	const names = sheet.getByTestId('item-name-input');
	await expect(names).toHaveCount(2);
	await expect(names.nth(0)).toHaveValue('Item 1');
	await expect(names.nth(1)).toHaveValue('Item 2');
	// The button names the result.
	await expect(sheet.getByTestId('add-files-start')).toHaveText('Add Draft 1');
	await names.nth(0).fill('Hero 16:9');
	await names.nth(1).fill('Cutdown 9:16');
	await sheet.getByTestId('add-files-start').click();
	await expect(page.getByTestId('add-files-sheet')).toHaveCount(0);
	// The draft exists at once and its row says it is uploading, not shareable.
	await expect(listRow(page, 'Draft 1')).toBeVisible();
	const v = (await (await page.request.get(`${projectApi()}/versions`)).json())[0];
	await expect.poll(async () => ((await (await page.request.get(`${projectApi()}/versions/${v.id}`)).json()).items ?? []).length, { timeout: 90_000 }).toBe(2);
	const detail = await openDetails(page, v.id);
	await expect(detail.getByTestId('version-item')).toHaveCount(2);
	await expect(detail).not.toContainText('hero_by_arjun_does_not_show_as_name');
	await expect(detail.getByTestId('share-blocked')).toContainText(/still processing|could not be prepared|is uploading/);

	// The fixture endpoint gives ready files; put them into the same items, one at a time.
	const full = await (await page.request.get(`${projectApi()}/versions/${v.id}`)).json();
	for (const item of full.items as { slot_id: string }[]) {
		const ready = await (
			await page.request.post('/api/test/media-fixture', {
				data: { project_id: seed.project_visible, fixture: 'video', kind: 'review', uploaded_by: seed.lead_user_id }
			})
		).json();
		const put = await page.request.put(`${projectApi()}/versions/${v.id}/items/${item.slot_id}`, { data: { file_id: ready.file_id } });
		expect(put.ok()).toBeTruthy();
	}
	const ready = await openDetails(page, v.id);
	await expect(ready.getByTestId('share-blocked')).toHaveCount(0);
	await ready.getByTestId('share-button').click();
	const dialog = page.getByRole('dialog');
	// The same dialog as in the review room.
	await expect(dialog).toContainText(/Layout review, Draft \d+ becomes Version \d+ for /);
	await expect(dialog).toContainText('They will see Hero 16:9, Cutdown 9:16.');
	await expect(dialog).not.toContainText('hero_by_arjun');
	// P-6: it says how the client is told.
	await expect(dialog).toContainText('The client is notified by email');
	await dialog.getByRole('button', { name: 'Share with client' }).click();
	await expect(listRow(page, 'Version 1')).toContainText('With the client');
	await expect(ready.getByTestId('send-link')).toContainText('is notified by email');
	// Frozen now: no Delete or Replace; Take back instead.
	await expect(ready.getByTestId('delete-version')).toHaveCount(0);
	await expect(ready.getByTestId('replace-file')).toHaveCount(0);
	await ready.getByTestId('unshare-button').click();
	await page.getByRole('dialog').getByRole('button', { name: 'Take back' }).click();
	await expect(listRow(page, 'Version 1')).not.toContainText('With the client');
});

test('share_disabled_until_ready_with_reason_text', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	const detail = await openDetails(page, v.id);
	const share = detail.getByTestId('share-button');
	await expect(share).toHaveAttribute('aria-disabled', 'true');
	const why = detail.getByTestId('share-blocked');
	await expect(why).toHaveText('Add at least one file before sharing.');
	// The reason is the button's description, and pressing it opens no dialog.
	expect(await share.getAttribute('aria-describedby')).toBe(await why.getAttribute('id'));
	await share.click({ force: true });
	await expect(page.getByRole('dialog')).toHaveCount(0);
	// The API agrees.
	const res = await page.request.post(`${projectApi()}/versions/${v.id}/share`);
	expect(res.status()).toBe(422);
	expect((await res.json()).error).toBe('empty_version');
});

// Critique M2: whoever sends it, from whichever browser, a half-arrived draft is not shared.
test('a_draft_waits_for_a_file_another_browser_still_sends', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	const artist = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(artist, seed.artist_email);
	const begun = await artist.request.post(`${projectApi()}/uploads`, {
		data: { purpose: 'review', filename: 'hero.mp4', size: 4096, version_id: v.id, slot_name: 'Hero 16:9' }
	});
	expect(begun.status()).toBe(201);

	await open(page, '/');
	await expect(page.getByTestId('needs-you').getByText('Draft 1 of Layout review is ready')).toHaveCount(0);
	const detail = await openDetails(page, v.id);
	await expect(listRow(page, 'Draft 1')).toContainText('Files arriving');
	await expect(detail.getByTestId('share-blocked')).toHaveText('Arjun is still sending files to this draft.');
	const res = await page.request.post(`${projectApi()}/versions/${v.id}/share`);
	expect([res.status(), (await res.json()).error]).toEqual([422, 'upload_unfinished']);
	// The review room says the same, and has no Share button yet.
	await open(page, `${versionsPage()}/${v.id}`);
	await expect(page.getByTestId('review-actions')).toContainText('Arjun is still sending files to this draft.');
	await expect(page.getByTestId('share')).toHaveCount(0);

	// Nobody will finish it: the Lead stops waiting, and may share what is there.
	await page.getByTestId('review-actions').getByRole('button', { name: 'More for Review' }).click();
	await page.getByRole('menuitem', { name: 'Stop waiting for Arjun' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Stop waiting' }).click();
	await expect(page.getByTestId('share')).toBeVisible();
	await page.getByTestId('share').click();
	await page.getByTestId('share-confirm').click();
	await expect(page.getByTestId('review-actions')).toContainText(/^With /);
	await artist.context().close();
});

test('artist_shares_only_a_version_they_made', async ({ page }) => {
	// The team runs itself (D11): an artist may share a review version they made, never one of a colleague's.
	await signInAs(page, seed.lead_email);
	const theirs = await newVersion(page.request);
	await fixtureItem(page.request, theirs.id, 'image', 'Still 06');
	await signInAs(page, seed.artist_email);
	const others = await openDetails(page, theirs.id);
	await expect(others.getByTestId('share-button')).toHaveCount(0);
	// The API refuses too (uniform 404 without the right).
	expect((await page.request.post(`${projectApi()}/versions/${theirs.id}/share`)).status()).toBe(404);

	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	const detail = await openDetails(page, v.id);
	await expect(detail.getByTestId('replace-file')).toBeVisible();
	await expect(detail.getByTestId('share-button')).toHaveCount(1);
	await expect(detail.getByTestId('unshare-button')).toHaveCount(0);
	// P-7: the artist made this version, so they may delete it while it was never shared.
	await expect(detail.getByTestId('delete-version')).toHaveCount(1);
	await expect(detail.getByTestId('version-watermark')).toHaveCount(0);
	await expect(page.getByTestId('project-watermark')).toHaveCount(0);
});

test('carry_over_item_shows_carried_badge', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const v1 = await newVersion(page.request);
	await fixtureItem(page.request, v1.id, 'image', 'Hero 16:9');
	const v2 = await newVersion(page.request);
	const detail = await openDetails(page, v2.id);
	await detail.getByTestId('carry-over').filter({ hasText: 'Same as Draft 1: Hero 16:9' }).click();
	await expect(detail.getByTestId('version-item')).toHaveCount(1);
	await expect(detail.getByTestId('carried-badge')).toHaveText('Carried over from Draft 1');
	// Nothing left to carry over into this one.
	await expect(detail.getByTestId('carry-over')).toHaveCount(0);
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
	// The client sees milestone names once the plan has been sent (a never-sent plan is the
	// studio's private draft), as on a real project with versions to review.
	expect((await page.request.post(`${projectApi()}/plan/send`)).status()).toBe(200);
	const shared = await page.request.post(`${projectApi()}/versions/${v3.id}/share`);
	expect(shared.ok()).toBeTruthy();
	// A share waits 5 minutes; the test runs the waiting shares now.
	expect((await page.request.post(`${API}/api/test/run-shares`)).ok()).toBeTruthy();

	const client = await browser.newPage();
	await signInAs(client, seed.client_email);
	await open(client, `/projects/${seed.project_visible}`);
	await client.getByRole('link', { name: 'Layout review, Version 1', exact: true }).click();
	await expect(client).toHaveURL(new RegExp(`/versions/${v3.id}`));
	await client.locator('html[data-hydrated]').waitFor();
	// P-13: every milestone counts its own versions, so the milestone name comes with the number.
	await expect(client.getByTestId('review-title')).toHaveText('Layout review · Version 1');
	// Plan 4: the comment panel replaced the "comments arrive soon" notes.
	await expect(client.getByTestId('comment-panel')).toBeVisible();
	await expect(client.getByTestId('feedback-for-now')).toHaveCount(0);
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
	const sheet = await addFilesThroughPage(page, ['tests/fixtures/media/model_invalid.glb']);
	await sheet.getByTestId('item-name-input').fill('Product 3D');
	await sheet.getByTestId('add-files-start').click();
	// The upload runs in this page: leave it only once the file has arrived.
	await expect(page.getByTestId('upload-row').first()).toHaveAttribute('data-state', /processing|ready|failed/, { timeout: 60_000 });
	const detail = await openDetails(page, v.id);
	const item = detail.getByTestId('version-item');
	await expect(item).toHaveAttribute('data-status', 'failed', { timeout: 120_000 });
	await expect(item.getByTestId('item-status')).toContainText('Failed: This 3D model has errors.');
	await expect(item.getByTestId('reprocess')).toBeVisible();
	await expect(detail.getByTestId('share-blocked')).toContainText('could not be prepared (Product 3D)');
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
	const bar = page.getByTestId('review-actions');
	await expect(bar).toBeVisible();
	const box = await bar.boundingBox();
	expect(box!.y + box!.height).toBeLessThanOrEqual(812 + 1);
	for (const name of ['Previous frame', 'Next frame']) {
		const b = await page.getByRole('button', { name }).boundingBox();
		expect(b!.width).toBeGreaterThanOrEqual(44);
		expect(b!.height).toBeGreaterThanOrEqual(44);
	}
	// The thumbnails move to the next item.
	await page.getByTestId('item-strip').getByRole('button', { name: /^Still 07/ }).click();
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'image');
	// The versions page fits too.
	await open(page, versionsPage());
	const overflow2 = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
	expect(overflow2).toBeLessThanOrEqual(0);
	// QA3-17: the header's words stay whole (one line each), never broken letter by letter.
	// The phone's header is the top strip, and the menu's words are the bottom bar's.
	const header = page.getByTestId('top-strip');
	expect((await header.boundingBox())!.height, 'one header row').toBeLessThanOrEqual(56);
	for (const el of await bottomBar(page).locator('.word').all()) {
		const name = await el.innerText();
		const lineHeight = await el.evaluate((n) => parseFloat(getComputedStyle(n).lineHeight) || 24);
		const textHeight = await el.evaluate((n) => {
			const r = document.createRange();
			r.selectNodeContents(n);
			return r.getBoundingClientRect().height;
		});
		expect(textHeight, `${name} on one line`).toBeLessThan(lineHeight * 1.6);
	}
	// QA3-6: the colour-view label is not squeezed either (EXR files only; none here, so the
	// version row's actions simply fit).
	const overflowRow = await listRow(page, `Draft ${v.number}`).evaluate((el) => el.scrollWidth - el.clientWidth);
	expect(overflowRow).toBeLessThanOrEqual(0);
});

test('a_new_draft_starts_with_all_the_items_of_the_version_before_it', async ({ page }, info) => {
	test.skip(!garage, 'real uploads need the API on Garage (E2E_STORAGE=garage)');
	// P-5: a new round of 100 stills is one upload of what changed, not 100 carry-overs.
	await signInAs(page, seed.lead_email);
	const v1 = await newVersion(page.request);
	await fixtureItem(page.request, v1.id, 'image', 'Still 01');
	await fixtureItem(page.request, v1.id, 'image', 'Still 02');
	expect((await page.request.post(`${projectApi()}/versions/${v1.id}/share`)).ok()).toBeTruthy();
	await open(page, versionsPage());
	// One file, named after nothing: it becomes a new item next to the two that came along.
	const sheet = await addFilesThroughPage(page, [mp4OnDisk(info, 'extra.mp4')]);
	await expect(sheet.getByTestId('add-files-start')).toHaveText('Add Draft 2');
	await sheet.getByTestId('add-files-start').click();
	await expect(listRow(page, 'Draft 2')).toBeVisible();
	const versions = await (await page.request.get(`${projectApi()}/versions`)).json();
	const v2 = versions.find((x: { number: number }) => x.number === 2);
	const names = (v2.items as { slot_name: string }[]).map((i) => i.slot_name);
	expect(names).toEqual(expect.arrayContaining(['Still 01', 'Still 02']));
	const detail = await openDetails(page, v2.id);
	await expect(detail.getByTestId('carried-badge').first()).toHaveText('Carried over from Version 1');
});

test('items_are_renamed_and_unused_ones_removed', async ({ page }) => {
	// P-1, QA3-15: item names are what clients see; leftovers can go.
	await signInAs(page, seed.lead_email);
	const v1 = await newVersion(page.request);
	await fixtureItem(page.request, v1.id, 'image', 'hero_by_arjun_v0042');
	const ms = await milestone(page.request, 'Layout review');
	const leftover = await page.request.post(`${projectApi()}/milestones/${ms}/slots`, { data: { name: 'Leftover' } });
	expect(leftover.status()).toBe(201);
	const detail = await openDetails(page, v1.id);
	const item = detail.getByTestId('version-item');
	await item.getByTestId('rename-item-button').click();
	const form = item.getByTestId('rename-item');
	await form.getByLabel(/New name for/).fill('Hero still');
	await form.getByRole('button', { name: 'Save name' }).click();
	await expect(item.locator('.item-name')).toContainText('Hero still');
	// The milestone's items: the unused one can be removed, the one the draft holds cannot.
	const items = page.getByTestId('milestone-versions').filter({ hasText: 'Layout review' }).getByTestId('milestone-items');
	await items.locator('summary').click();
	const left = items.getByTestId('milestone-item').filter({ hasText: 'Leftover' });
	await expect(left).toContainText('In no version');
	await expect(items.getByTestId('milestone-item').filter({ hasText: 'Hero still' }).getByRole('button', { name: /Remove/ })).toHaveCount(0);
	await left.getByRole('button', { name: /Remove/ }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Remove item' }).click();
	await expect(items.getByTestId('milestone-item').filter({ hasText: 'Leftover' })).toHaveCount(0);
	// The API refuses removing an item a version holds (fix contract 1).
	const held = (await (await page.request.get(`${projectApi()}/versions/${v1.id}`)).json()).items[0].slot_id;
	const refused = await page.request.delete(`${projectApi()}/milestones/${ms}/slots/${held}`);
	expect(refused.status()).toBe(422);
	expect((await refused.json()).error).toBe('slot_in_use');
});

test('an_uploaded_file_is_added_from_the_version (P-3)', async ({ page }) => {
	// A review file the lead uploaded that no version holds (an attach that failed earlier).
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	const loose = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, fixture: 'video', kind: 'review', uploaded_by: seed.lead_user_id }
	});
	expect(loose.ok()).toBeTruthy();
	const detail = await openDetails(page, v.id);
	await detail.getByTestId('attach-uploaded').click();
	await expect(detail.getByRole('group', { name: 'Your uploaded files that no version holds' })).toBeVisible();
	const panel = detail.getByTestId('attach-panel');
	await pickOption(panel.getByLabel('Into the item'), 'A new item…');
	await panel.getByLabel('Name of the new item').fill('Hero 16:9');
	await panel.getByRole('button', { name: `Add to Draft ${v.number}` }).click();
	await expect(detail.getByTestId('version-item')).toHaveCount(1);
	await expect(detail.getByTestId('version-item')).toContainText('Hero 16:9');
});

test('replace_file_opens_the_chooser_and_names_the_item_it_replaces', async ({ page }, info) => {
	test.skip(!garage, 'real uploads need the API on Garage (E2E_STORAGE=garage)');
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	const detail = await openDetails(page, v.id);
	// Replace opens the file chooser at once (no name to pick again): choose, and the sheet says what it replaces.
	const chooser = page.waitForEvent('filechooser');
	await detail.getByRole('button', { name: 'Replace file of Still 07' }).click();
	await (await chooser).setFiles(mp4OnDisk(info, 'new_cut.mp4'));
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet).toContainText('Replaces Still 07');
	await sheet.getByRole('button', { name: 'Cancel' }).click();
	await expect(page.getByRole('heading', { name: 'Something went wrong' })).toHaveCount(0);
	expect(errors).toEqual([]);
});

test('creator_deletes_own_unshared_version', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	const mine = await newVersion(page.request);
	const detail = await openDetails(page, mine.id);
	// The artist cannot delete just any version, but this one is theirs (`created_by_me`).
	await detail.getByTestId('delete-version').click();
	await page.getByRole('dialog').getByRole('button', { name: 'Delete version' }).click();
	await expect(listRow(page, `Draft ${mine.number}`)).toHaveCount(0);
});

test('client_versions_list_leaves_out_released_finals (QA3-1)', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	const delivery = await milestone(page.request, 'Final delivery');
	const final = await page.request.post(`${projectApi()}/versions`, { data: { milestone_id: delivery, kind: 'final' } });
	expect(final.status()).toBe(201);
	const finalId = (await final.json()).id;
	await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, version_id: finalId, fixture: 'image', slot_name: 'Film master' }
	});
	// A release needs the confirmed plan and the approved final review (Plan 4 D23, no override).
	expect((await page.request.post('/api/test/decisions-fixture', { data: { project_id: seed.project_visible, state: 'ready_to_release' } })).ok()).toBeTruthy();
	expect((await page.request.post(`${projectApi()}/versions/${finalId}/release`)).ok()).toBeTruthy();
	const client = await browser.newPage();
	await signInAs(client, seed.client_email);
	await open(client, versionsPage());
	// Finals are on Final delivery ("Final 1"), never listed here as "Version 1". The one version
	// listed is the shared review the release fixture approved (what lets the release through).
	await expect(client.getByTestId('client-version')).toHaveCount(1);
	await expect(client.getByTestId('client-version')).not.toContainText(/Final 1|Film master/);
	await expect(client.getByTestId('no-versions')).toHaveCount(0);
	await client.close();
});

test('versions_page_keyboard_only_journey', async ({ page }, info) => {
	await signInAs(page, seed.lead_email);
	await open(page, versionsPage());
	// Tab to "Add a version to…" (one button for the milestones without versions) and choose Layout review: the chooser opens.
	const add = page.getByTestId('add-version-to');
	for (let i = 0; i < 60 && !(await add.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(add).toBeFocused();
	await page.keyboard.press('Enter');
	await page.getByRole('menuitem', { name: 'Layout review' }).focus();
	const chooser = page.waitForEvent('filechooser');
	await page.keyboard.press('Enter');
	await (await chooser).setFiles(mp4OnDisk(info, 'hero.mp4'));
	// The sheet is a dialog: focus is inside it, Escape closes it and focus comes back to the button.
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet).toBeVisible();
	await expect(sheet.getByTestId('add-files-start')).not.toHaveAttribute('aria-disabled', 'true', { timeout: 15_000 });
	// An empty item name is refused with a sentence linked to the field.
	const name = sheet.getByTestId('item-name-input');
	await name.fill('');
	await name.press('Enter');
	await expect(name).toHaveAttribute('aria-invalid', 'true');
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(add).toBeFocused();
});

test('versions_axe_clean', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	const v = await newVersion(page.request);
	await fixtureItem(page.request, v.id, 'image', 'Still 07');
	await fixtureItem(page.request, v.id, 'video', 'Hero 16:9');
	await page.request.post(`${projectApi()}/versions/${v.id}/share`);
	const draft = await newVersion(page.request);
	const scan = async (p: Page, path: string) => {
		// Buttons fade their colour when they change; scan with motion reduced so none is caught mid-fade.
		await p.emulateMedia({ reducedMotion: 'reduce' });
		await open(p, path);
		const result = await new AxeBuilder({ page: p })
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.exclude('[data-testid="watermark"]')
			.analyze();
		expect(result.violations, `${path}: ${JSON.stringify(result.violations.map((x) => x.id))}`).toEqual([]);
	};
	await scan(page, versionsPage());
	await scan(page, `${versionsPage()}?open=${draft.id}`);
	await scan(page, `${versionsPage()}/${v.id}`);
	// axe needs a page from a context it can open its own frames in (not browser.newPage()).
	const ctx = await browser.newContext();
	const client = await ctx.newPage();
	await signInAs(client, seed.client_email);
	await scan(client, versionsPage());
	await scan(client, `${versionsPage()}/${v.id}`);
	await ctx.close();
});
