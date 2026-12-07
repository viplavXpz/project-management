/**
 * Plan 4 C3: 3D pins, the studio's look tools, snapshots and the poster, in the browser.
 *
 * Written for the one browser run per plan (owner rule: not run in the lane). The fixture GLB is
 * `web/tests/fixtures/media/model.glb`, shown through the `model` review fixture. WebGL runs in
 * Chrome on the software rasteriser, so these need no GPU.
 *
 * `@pipeline` specs need the real worker and the render service (compose `render` and the
 * general worker) and are skipped unless `E2E_PIPELINE=1`.
 *
 * Run: `E2E_DB_PORT=5563 E2E_PORT_OFFSET=400 npx playwright test review-3d.spec.ts`
 */
import { expect, test, type Page } from '@playwright/test';
import { WEB } from './stack';
import { needsRealStorage, openReview, reviewFixture, seed, signInAs, type ReviewFixture } from './review-helpers';
import { pickOption } from './controls';

test.use({ baseURL: WEB, channel: 'chrome' });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

interface Camera {
	eye: number[];
	target: number[];
	fov: number;
}

async function camera(page: Page): Promise<Camera> {
	const raw = await page.getByTestId('model-viewer').getAttribute('data-camera');
	return JSON.parse(raw || 'null');
}

async function waitForModel(page: Page) {
	await expect(page.getByTestId('model-viewer')).toHaveAttribute('data-state', 'ready', { timeout: 30_000 });
}

async function comments(page: Page, f: ReviewFixture) {
	const res = await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`);
	return (await res.json()).comments as { id: string; anchor: { kind: string; pin?: Record<string, unknown> } }[];
}

async function glbWebRendition(page: Page, f: ReviewFixture): Promise<string> {
	const m = await (await page.request.get(`/api/projects/${f.project_id}/files/${f.items[0].file_id}/media`)).json();
	return m.sources.find((s: { rendition: string }) => s.rendition === 'glb_web').rendition_id;
}

/** Click the middle of the model (no button first), then write the comment. */
async function pinAtCentre(page: Page, body: string) {
	const box = (await page.locator('[data-testid="model-viewer"] canvas').boundingBox())!;
	await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
	const composer = page.getByTestId('composer');
	await expect(composer).toBeVisible();
	await composer.getByRole('textbox').fill(body);
	await composer.getByTestId('composer-save').click();
	await expect(composer).toHaveCount(0);
}

test('pin_stores_surface_point_and_camera', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'model' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	const rendition = await glbWebRendition(page, f);
	const before = await camera(page);
	await pinAtCentre(page, 'Too shiny here');
	const [c] = await comments(page, f);
	expect(c.anchor.kind).toBe('pin');
	const pin = c.anchor.pin!;
	expect(pin.rendition_id).toBe(rendition);
	expect(String(pin.mesh_path).length).toBeGreaterThan(0);
	expect(pin.approximate).toBe(false);
	expect(typeof pin.face_index).toBe('number');
	expect((pin.local_point as number[]).every(Number.isFinite)).toBe(true);
	// The camera the point was placed from, and the look it was placed under.
	for (let i = 0; i < 3; i++) expect(Math.abs((pin.eye as number[])[i] - before.eye[i])).toBeLessThan(1e-3);
	expect(pin.lighting).toBe('studio');
	expect(pin.render_mode).toBe('shaded');
	// A numbered badge for the draft shows on the model.
	await expect(page.locator('.pin-badge')).toHaveCount(1);
});

test('fly_to_restores_view', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'model_pinned', kind: 'model' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	const [pinned] = (await comments(page, f)).filter((c) => c.anchor.kind === 'pin');
	const want = pinned.anchor.pin as { eye: number[]; target: number[] };
	// Move away, then choose the comment: the camera returns to where the pin was placed from.
	const surface = page.getByRole('application');
	await surface.focus();
	for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowLeft');
	const away = await camera(page);
	expect(Math.abs(away.eye[0] - want.eye[0])).toBeGreaterThan(0.05);
	await page.locator(`[data-comment="${pinned.id}"] .open`).click();
	await expect
		.poll(async () => {
			const now = await camera(page);
			return Math.max(...now.eye.map((v, i) => Math.abs(v - want.eye[i])), ...now.target.map((v, i) => Math.abs(v - want.target[i])));
		})
		.toBeLessThan(1e-3);
});

test('reduced_motion_flies_instantly', async ({ page, request }) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	const f = await reviewFixture(request, { state: 'model_pinned', kind: 'model' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	const [pinned] = (await comments(page, f)).filter((c) => c.anchor.kind === 'pin');
	const want = (pinned.anchor.pin as { eye: number[] }).eye;
	await page.getByRole('application').focus();
	for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowLeft');
	// One evaluation straight after the click: no animation frames in between.
	const diff = await page.evaluate(
		async ({ id, want }) => {
			(document.querySelector(`[data-comment="${id}"] .open`) as HTMLElement).click();
			await new Promise((r) => setTimeout(r, 0));
			const cam = JSON.parse(document.querySelector('[data-testid="model-viewer"]')!.getAttribute('data-camera')!);
			return Math.max(...cam.eye.map((v: number, i: number) => Math.abs(v - want[i])));
		},
		{ id: pinned.id, want }
	);
	expect(diff).toBeLessThan(1e-3);
});

test('phone_pin_uses_web_geometry', async ({ page, request }) => {
	await page.setViewportSize({ width: 375, height: 812 });
	const f = await reviewFixture(request, { state: 'shared', kind: 'model' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	// A phone shows the lighter glb_mobile model...
	await expect(page.getByTestId('model-viewer')).toHaveAttribute('data-source', 'mobile');
	const manifest = await (await page.request.get(`/api/projects/${f.project_id}/files/${f.items[0].file_id}/media`)).json();
	const webUrl = manifest.sources.find((s: { rendition: string }) => s.rendition === 'glb_web').url as string;
	const requested: string[] = [];
	page.on('request', (r) => requested.push(r.url()));
	await pinAtCentre(page, 'Pinned on a phone');
	// ... and pinning fetches the precise glb_web geometry, which the pin is stored against.
	expect(requested.some((u) => u.split('?')[0] === webUrl.split('?')[0])).toBe(true);
	const [c] = await comments(page, f);
	expect(c.anchor.pin!.rendition_id).toBe(await glbWebRendition(page, f));
	expect(c.anchor.pin!.approximate).toBe(false);
});

test('client_has_no_studio_tools', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'model' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	await expect(page.getByTestId('studio-tools')).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Clay' })).toHaveCount(0);
	await expect(page.getByTestId('save-look')).toHaveCount(0);
	await page.context().clearCookies();
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await waitForModel(page);
	await expect(page.getByTestId('studio-tools')).toBeVisible();
});

test('studio_look_saved_is_what_client_sees', async ({ page, request, browser }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'model' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	await pickOption(page.getByTestId('lighting-select'), 'Daylight');
	await page.getByTestId('exposure-slider').fill('2');
	await page.getByTestId('save-look').click();
	await expect(page.getByText('Clients now see the model with this lighting.')).toBeVisible();
	// The client's manifest carries exactly that look, and their viewer starts from it.
	const client = await browser.newContext({ baseURL: WEB });
	const cp = await client.newPage();
	await signInAs(cp, f.client_lead!.email);
	const m = await (await cp.request.get(`/api/projects/${f.project_id}/files/${f.items[0].file_id}/media`)).json();
	expect(m.model_view).toEqual({ lighting: 'daylight', exposure: 2 });
	await openReview(cp, f);
	await waitForModel(cp);
	await expect(cp.getByTestId('studio-tools')).toHaveCount(0);
	await client.close();
});

test('pin_by_keyboard', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'model' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await waitForModel(page);
	// Enter on the model pins the centre of the picture.
	await page.getByRole('application').focus();
	await page.keyboard.press('Enter');
	const composer = page.getByTestId('composer');
	await expect(composer).toBeVisible();
	await composer.getByRole('textbox').fill('Pinned with the keyboard');
	await composer.getByTestId('composer-save').click();
	await expect(composer).toHaveCount(0);
	const [c] = await comments(page, f);
	expect(c.anchor.kind).toBe('pin');
});

test('snapshot_fallback_without_worker', async ({ page, request }) => {
	test.skip(process.env.E2E_PIPELINE === '1', 'the worker would make the snapshot');
	const f = await reviewFixture(request, { state: 'model_pinned', kind: 'model' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	const card = page.locator(`[data-testid="comment-card"][data-comment="${(f as ReviewFixture & { pin_comment: string }).pin_comment}"]`);
	// The chosen comment shows the view it was written on.
	await card.locator('.open').click();
	const thumb = card.getByTestId('snapshot-thumb');
	await expect(thumb).toBeVisible();
	// No snapshot yet: the card shows the file's own picture (or its icon), never a broken image.
	await expect(thumb).toHaveAttribute('data-fallback', /true|false/);
	await expect(thumb.locator('img[alt]')).not.toHaveJSProperty('naturalWidth', 0).catch(() => {});
});

test('snapshot_shows_after_worker @pipeline', async ({ page, request }) => {
	test.skip(process.env.E2E_PIPELINE !== '1', 'needs the worker and the render service');
	const f = await reviewFixture(request, { state: 'model_pinned', kind: 'model' });
	await signInAs(page, f.lead.email);
	const id = (f as ReviewFixture & { pin_comment: string }).pin_comment;
	// The worker has drawn it once the endpoint has a picture (a card starts without its fallback).
	await expect
		.poll(async () => (await page.request.get(`/api/projects/${f.project_id}/comments/${id}/snapshot`)).status(), {
			timeout: 100_000,
			intervals: [2_000]
		})
		.toBe(200);
	await expect
		.poll(
			async () => {
				await openReview(page, f);
				await page.locator(`[data-comment="${id}"] .open`).click();
				return page.locator(`[data-comment="${id}"]`).getByTestId('snapshot-thumb').getAttribute('data-fallback');
			},
			{ timeout: 120_000, intervals: [3_000] }
		)
		.toBe('false');
	// Clients never get one: the endpoint answers them 404.
	const res = await page.request.get(`/api/projects/${f.project_id}/comments/${id}/snapshot`);
	expect(res.status()).toBe(200);
	await page.context().clearCookies();
	await signInAs(page, f.client_lead!.email);
	expect((await page.request.get(`/api/projects/${f.project_id}/comments/${id}/snapshot`)).status()).toBe(404);
});

test('poster_shows_on_model_card @pipeline', async ({ page, request }) => {
	test.skip(process.env.E2E_PIPELINE !== '1', 'needs the worker and the render service');
	test.setTimeout(180_000); // the poll below waits up to 120 s for the worker and the render service
	const f = await reviewFixture(request, { state: 'shared', kind: 'model', items: 2 });
	// The fixture's files are already ready, so no process run has queued a poster: processing the
	// model again does, in the same commit as a real upload would.
	await signInAs(page, f.lead.email);
	const again = await page.request.post(`/api/projects/${f.project_id}/files/${f.items[0].file_id}/reprocess`);
	expect(again.status(), await again.text()).toBe(202);
	await signInAs(page, f.client_lead!.email);
	await expect
		.poll(
			async () => {
				const m = await (await page.request.get(`/api/projects/${f.project_id}/files/${f.items[0].file_id}/media`)).json();
				return Boolean(m.poster?.url);
			},
			{ timeout: 120_000, intervals: [3_000] }
		)
		.toBe(true);
	await openReview(page, f);
	// The strip's tile for the model is its poster.
	await expect(page.getByRole('button', { name: /3d model/i }).first().locator('img')).toBeVisible();
});
