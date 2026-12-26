/**
 * Player journeys (Task 17) on the test harness page `/dev/media-harness` (served only with
 * PUBLIC_TEST_HARNESS=1), with ready files made by `POST /api/test/media-fixture` from the
 * committed renditions (no worker needed).
 *
 * - Runs on Playwright's `chrome` channel (D28): the bundled Chromium has no H.264.
 *   Install it once with `npx playwright install chrome`.
 * - Needs real signed URLs, i.e. the API on the Garage store (`STORAGE_PROVIDER=s3`, CORS for
 *   the web origin). With the in-memory store (`memory://` URLs) every test here is skipped.
 * - The video fixture (`renditions/video`) is the luma-coded 23.976 fps proxy: 47 frames,
 *   frame N a flat grey of luma 16 + mod(N × 37, 220).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { pickOption } from './controls';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

const LAST = 46; // 47 frames: 0 … 46

test.use({ channel: 'chrome' });

let seed: { admin_email: string; project_visible: string };

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

type Fixture = 'video' | 'image' | 'image_alpha' | 'model';

/** Sign in as the admin, make a review version on "Layout review" and put fixtures on it. */
async function setup(page: Page, fixtures: Fixture[]): Promise<string[]> {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	const project = seed.project_visible;
	const milestones = await (await page.request.get(`/api/projects/${project}/milestones`)).json();
	const review = milestones.find((m: { name: string }) => m.name === 'Layout review');
	const version = await page.request.post(`/api/projects/${project}/versions`, {
		data: { kind: 'review', milestone_id: review.id }
	});
	expect(version.status()).toBe(201);
	const { id: versionId } = await version.json();
	const files: string[] = [];
	for (const fixture of fixtures) {
		const made = await page.request.post('/api/test/media-fixture', {
			data: { project_id: project, version_id: versionId, fixture }
		});
		expect(made.ok(), `fixture ${fixture}`).toBeTruthy();
		files.push((await made.json()).file_id);
	}
	const manifest = await (await page.request.get(`/api/projects/${project}/files/${files[0]}/media`)).json();
	const url: string = manifest.sources[0]?.url ?? '';
	test.skip(!/^https?:/.test(url), 'needs the Garage object store (STORAGE_PROVIDER=s3), not memory://');
	return files;
}

/** Open the harness on these files and wait for the page's JavaScript. */
async function openHarness(page: Page, files: string[], names: string[] = []) {
	const q = new URLSearchParams({ project: seed.project_visible, files: files.join(',') });
	if (names.length) q.set('names', names.join('|'));
	await page.goto(`/dev/media-harness?${q}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('media-stage')).toBeVisible();
}

/** Expected mean red value of frame N once the browser has turned limited-range luma into RGB. */
function expectedGrey(n: number): number {
	return Math.min(255, (((n * 37) % 220) * 255) / 219);
}

/** The mean red value of the frame the <video> shows (drawn to a canvas). */
async function shownGrey(page: Page): Promise<number> {
	return page.evaluate(async () => {
		const v = document.querySelector('video')!;
		if (v.seeking || v.readyState < 2) return -1;
		const c = document.createElement('canvas');
		c.width = v.videoWidth;
		c.height = v.videoHeight;
		const g = c.getContext('2d', { willReadFrequently: true })!;
		g.drawImage(v, 0, 0);
		const d = g.getImageData(0, 0, c.width, c.height).data;
		let sum = 0;
		for (let i = 0; i < d.length; i += 4) sum += d[i];
		return sum / (d.length / 4);
	});
}

async function expectFrame(page: Page, n: number) {
	// `n` is the 0-based frame index; the readout counts from 1 (QA3-14).
	await expect(page.getByTestId('frame-display')).toHaveText(new RegExp(`^Frame ${n + 1} / 47 · `));
	await expect
		.poll(async () => Math.abs((await shownGrey(page)) - expectedGrey(n)), { timeout: 10_000 })
		.toBeLessThanOrEqual(6);
}

async function videoReady(page: Page) {
	await expect.poll(() => page.evaluate(() => document.querySelector('video')?.readyState ?? 0)).toBeGreaterThanOrEqual(2);
}

test('frame_step_lands_on_exact_frame', async ({ page }) => {
	const [video] = await setup(page, ['video']);
	await openHarness(page, [video]);
	await videoReady(page);
	const player = page.getByTestId('video-player');
	await player.focus();

	await page.keyboard.press('Home');
	await expectFrame(page, 0);
	await page.keyboard.press('ArrowRight');
	await expectFrame(page, 1);
	await expect(page.getByTestId('frame-display')).toHaveText('Frame 2 / 47 · 00:00:00:01');
	// One second at 23.976 fps is 24 frames.
	await page.keyboard.press('Shift+ArrowRight');
	await expectFrame(page, 25);
	await page.keyboard.press('ArrowLeft');
	await expectFrame(page, 24);
	// Frame 47 does not exist: End and stepping past it land on the last frame, 46.
	await page.keyboard.press('End');
	await expectFrame(page, LAST);
	await page.keyboard.press('ArrowRight');
	await expectFrame(page, LAST);
	// The last frame reads N / N.
	await expect(page.getByTestId('frame-display')).toHaveText('Frame 47 / 47 · 00:00:01:22');
	// The bound frame reaches the page too.
	await expect(page.getByTestId('harness-frame')).toHaveText('Bound frame: 46');
	// The buttons step as well.
	await page.getByRole('button', { name: 'Previous frame' }).click();
	await expectFrame(page, 45);
});

test('seek_via_scrubber_keyboard', async ({ page }) => {
	const [video] = await setup(page, ['video']);
	await openHarness(page, [video]);
	await videoReady(page);
	const slider = page.getByRole('slider', { name: 'Position' });
	await slider.focus();
	await page.keyboard.press('End');
	await expect(slider).toHaveAttribute('aria-valuenow', String(LAST));
	await expect(slider).toHaveAttribute('aria-valuetext', 'Frame 47 of 47, 1.9 seconds');
	await page.keyboard.press('PageDown');
	await expect(slider).toHaveAttribute('aria-valuenow', '22');
	await page.keyboard.press('ArrowLeft');
	await expect(slider).toHaveAttribute('aria-valuenow', '21');
	await expectFrame(page, 21);
	await page.keyboard.press('Home');
	await expect(slider).toHaveAttribute('aria-valuetext', 'Frame 1 of 47, 0.0 seconds');
	await expectFrame(page, 0);
	// Hovering shows a sprite thumbnail with the timecode.
	const box = (await slider.boundingBox())!;
	await page.mouse.move(box.x + box.width * 0.9, box.y + box.height / 2);
	await expect(slider.locator('.preview .tile')).toBeVisible();
});

test('quality_switch_keeps_frame', async ({ page }) => {
	const [video] = await setup(page, ['video']);
	// The fixture has one proxy; offer it a second time as "1080p" (same signed URL plus a
	// fragment, which is never sent) so the menu has something to switch between.
	await page.route('**/api/projects/*/files/*/media', async (route) => {
		const res = await route.fetch();
		const m = await res.json();
		const proxy = m.sources.find((s: { rendition: string }) => s.rendition === 'video_720');
		if (proxy) m.sources.push({ ...proxy, rendition: 'video_1080', url: `${proxy.url}#hd` });
		await route.fulfill({ response: res, json: m });
	});
	await openHarness(page, [video]);
	await videoReady(page);
	await page.getByTestId('video-player').focus();
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+ArrowRight');
	await page.keyboard.press('ArrowRight');
	await expectFrame(page, 25);

	const quality = page.getByLabel('Quality');
	// The app's list shows the label ("1080p"), not the rendition's name.
	const before = ((await quality.textContent()) ?? '').trim();
	const other = before === '1080p' ? '720p' : '1080p';
	const srcBefore = await page.evaluate(() => document.querySelector('video')!.currentSrc);
	await pickOption(quality, other);
	await expect.poll(() => page.evaluate(() => document.querySelector('video')!.currentSrc)).not.toBe(srcBefore);
	await videoReady(page);
	await expectFrame(page, 25);
});

test('expired_url_refreshes_and_resumes', async ({ page }) => {
	// Ruling: the API has no test clock for playback URLs (they live 1 h), so expiry is simulated:
	// the old URL starts answering 403, as storage does for an expired signature, and the
	// element reports the error. The player must fetch a fresh manifest and put the frame back.
	const [video] = await setup(page, ['video']);
	let manifestFetches = 0;
	page.on('request', (r) => {
		if (/\/files\/[^/]+\/media$/.test(new URL(r.url()).pathname)) manifestFetches += 1;
	});
	await openHarness(page, [video]);
	await videoReady(page);
	await page.getByTestId('video-player').focus();
	await page.keyboard.press('Home');
	await page.keyboard.press('Shift+ArrowRight');
	for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
	await expectFrame(page, 20);

	const oldSrc = await page.evaluate(() => document.querySelector('video')!.currentSrc);
	await page.route((url) => url.href === oldSrc, (route) => route.fulfill({ status: 403, body: 'expired' }));
	// A new signature differs once the signing second has changed.
	await page.waitForTimeout(1_100);
	const fetchesBefore = manifestFetches;
	await page.evaluate(() => document.querySelector('video')!.dispatchEvent(new Event('error')));

	await expect.poll(() => manifestFetches).toBeGreaterThan(fetchesBefore);
	await expect.poll(() => page.evaluate(() => document.querySelector('video')!.currentSrc)).not.toBe(oldSrc);
	await videoReady(page);
	await expectFrame(page, 20);
	// And it plays from there.
	await page.getByRole('button', { name: 'Play' }).click();
	await expect.poll(() => page.evaluate(() => !document.querySelector('video')!.paused || document.querySelector('video')!.ended)).toBe(true);
});

test('watermark_visible_in_fullscreen_and_shows_viewer', async ({ page }) => {
	const [video] = await setup(page, ['video']);
	await openHarness(page, [video]);
	const mark = page.getByTestId('watermark');
	await expect(mark).toBeAttached();
	await expect(mark).toHaveAttribute('aria-hidden', 'true');
	await expect(mark.locator('.tile').first()).toContainText('Asha');
	await expect(mark.locator('.tile').first()).toContainText('asha@xperie.nz');
	await expect(mark.locator('.tile').first()).toContainText('Alpha');
	expect(await mark.evaluate((el) => getComputedStyle(el).pointerEvents)).toBe('none');

	await page.getByRole('button', { name: 'Fullscreen' }).click();
	await expect
		.poll(() => page.evaluate(() => document.fullscreenElement?.getAttribute('data-testid') ?? null))
		.toBe('media-stage');
	// The overlay is inside the fullscreen element, covering it.
	expect(await page.evaluate(() => !!document.fullscreenElement?.querySelector('[data-testid="watermark"]'))).toBe(true);
	const size = await mark.boundingBox();
	const viewport = page.viewportSize()!;
	expect(size!.width).toBeGreaterThanOrEqual(viewport.width - 2);
	expect(size!.height).toBeGreaterThanOrEqual(viewport.height - 2);
	await page.getByRole('button', { name: 'Exit fullscreen' }).click();
	await expect.poll(() => page.evaluate(() => document.fullscreenElement)).toBeNull();
});

test('watermark_covers_the_whole_stage_on_a_phone', async ({ page }) => {
	// QA3-4: tile spacing follows the stage, so a 375 px phone is covered edge to edge.
	await page.setViewportSize({ width: 375, height: 812 });
	const [image] = await setup(page, ['image']);
	await openHarness(page, [image]);
	const mark = page.getByTestId('watermark');
	await expect(mark).toBeAttached();
	const uncovered = await mark.evaluate((el) => {
		const stage = el.getBoundingClientRect();
		const tiles = [...el.querySelectorAll('.tile span')].map((s) => s.getBoundingClientRect());
		const misses: string[] = [];
		// A 4 × 4 grid of points over the stage: each lies within 80 px of some watermark text.
		for (let i = 0; i < 4; i++) {
			for (let j = 0; j < 4; j++) {
				const x = stage.left + ((i + 0.5) * stage.width) / 4;
				const y = stage.top + ((j + 0.5) * stage.height) / 4;
				const near = tiles.some((r) => x >= r.left - 80 && x <= r.right + 80 && y >= r.top - 80 && y <= r.bottom + 80);
				if (!near) misses.push(`${Math.round(x)},${Math.round(y)}`);
			}
		}
		return misses;
	});
	expect(uncovered).toEqual([]);
});

test('watermark_off_hides_it', async ({ page }) => {
	const [image] = await setup(page, ['image']);
	const off = await page.request.put(`/api/projects/${seed.project_visible}/watermark`, { data: { enabled: false } });
	expect(off.status()).toBe(204);
	await openHarness(page, [image]);
	await expect(page.getByTestId('image-viewer')).toBeVisible();
	await expect(page.getByTestId('watermark')).toHaveCount(0);
});

test('image_zoom_loads_full_rendition_and_keyboard_pans', async ({ page }) => {
	const [image] = await setup(page, ['image']);
	const fullRequested = page.waitForRequest((r) => /\/r\/[^/]+\/image_full\.jpg/.test(new URL(r.url()).pathname));
	await openHarness(page, [image]);
	const img = page.getByTestId('image-viewer').locator('img');
	await expect(img).toHaveAttribute('data-rendition', 'image_review');
	const surface = page.getByRole('application', { name: /zoom/ });
	await surface.focus();
	await page.keyboard.press('+');
	await fullRequested;
	await expect(img).toHaveAttribute('data-rendition', 'image_full');

	const translateX = () => img.evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).m41);
	// Zoomed in far enough that one arrow step (10 % of the box) never reaches the pan limit,
	// so Right then Left comes back to the same place.
	for (let i = 0; i < 4; i++) await page.keyboard.press('+');
	const before = await translateX();
	await page.keyboard.press('ArrowRight');
	await expect.poll(translateX).toBeLessThan(before);
	await page.keyboard.press('ArrowLeft');
	await expect.poll(translateX).toBeCloseTo(before, 0);
	// 0 goes back to fit; "Actual size" shows actual pixels. One button is pressed at a time,
	// and the readout is the only "N%" on the bar (QA3-11; round 4, ui 12).
	await page.keyboard.press('0');
	const fitButton = page.getByRole('button', { name: 'Fit' });
	const actual = page.getByRole('button', { name: 'Actual size', exact: true });
	await expect(fitButton).toHaveAttribute('aria-pressed', 'true');
	await expect(actual).toHaveAttribute('aria-pressed', 'false');
	await actual.click();
	await expect(page.getByTestId('zoom-display')).toHaveText('100%');
	await expect(actual).toHaveAttribute('aria-pressed', 'true');
	await expect(fitButton).toHaveAttribute('aria-pressed', 'false');
	await expect(page.getByTestId('image-viewer').getByText(/^\d+%$/)).toHaveCount(1);
});

test('small_image_fits_the_stage_and_actual_size_shows_its_pixels', async ({ page }) => {
	// QA3-11: a 48 × 40 still is scaled up to the stage at Fit, not left tiny in the middle.
	const [image] = await setup(page, ['image_alpha']);
	await openHarness(page, [image]);
	const viewer = page.getByTestId('image-viewer');
	const img = viewer.locator('img');
	const box = viewer.getByRole('application', { name: /zoom/ });
	await expect(img).toBeVisible();
	const shown = async () => (await img.boundingBox())!;
	const area = (await box.boundingBox())!;
	await expect
		.poll(async () => {
			const r = await shown();
			return Math.max(r.width / area.width, r.height / area.height);
		})
		.toBeCloseTo(1, 2);
	expect(Number((await page.getByTestId('zoom-display').textContent())!.replace(/\D/g, ''))).toBeGreaterThan(100);
	await expect(page.getByRole('button', { name: 'Fit' })).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByRole('button', { name: 'Zoom out' })).not.toHaveAttribute('aria-disabled', 'true');

	await page.getByRole('button', { name: 'Actual size', exact: true }).click();
	await expect(page.getByTestId('zoom-display')).toHaveText('100%');
	await expect.poll(async () => Math.round((await shown()).width)).toBe(48);
	expect(Math.round((await shown()).height)).toBe(40);
	// Actual size is as far out as a small image goes.
	await expect(page.getByRole('button', { name: 'Zoom out' })).toHaveAttribute('aria-disabled', 'true');
	await box.focus();
	await page.keyboard.press('0');
	await expect(page.getByRole('button', { name: 'Fit' })).toHaveAttribute('aria-pressed', 'true');
});

test('image with alpha shows a checkerboard', async ({ page }) => {
	const [image] = await setup(page, ['image_alpha']);
	await openHarness(page, [image]);
	const img = page.getByTestId('image-viewer').locator('img');
	expect(await img.evaluate((el) => getComputedStyle(el).backgroundImage)).toContain('conic-gradient');
});

test('model_viewer_loads_ktx2_meshopt_and_resets_view', async ({ page }) => {
	const [model] = await setup(page, ['model']);
	const transcoder = page.waitForRequest((r) => r.url().includes('/vendor/basis/basis_transcoder.wasm'));
	const glb = page.waitForRequest((r) => /\/glb_(web|mobile)\.glb/.test(new URL(r.url()).pathname));
	const errors: string[] = [];
	page.on('console', (m) => {
		if (m.type() === 'error') errors.push(m.text());
	});
	await openHarness(page, [model]);
	const viewer = page.getByTestId('model-viewer');
	await expect(viewer).toHaveAttribute('data-state', 'ready', { timeout: 30_000 });
	await glb;
	await transcoder;
	expect(errors).toEqual([]);

	// The view is compared by the camera the viewer drew with (`data-camera`: eye, target, fov),
	// not by pixels: a pixel-exact compare under software WebGL timed out on a loaded runner
	// (round 3, 9.1).
	const camera = async () => JSON.parse((await viewer.getAttribute('data-camera')) || 'null') as Camera | null;
	// The view to come back to: steady (the page around the canvas may still be laying out).
	let initial = await camera();
	await expect
		.poll(async () => {
			const before = initial;
			await page.waitForTimeout(300);
			initial = await camera();
			return initial !== null && sameView(initial, before);
		})
		.toBe(true);
	const home = initial!;
	await page.getByRole('application', { name: /Arrow keys orbit/ }).focus();
	for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
	await page.keyboard.press('+');
	await expect.poll(async () => sameView(await camera(), home)).toBe(false);
	await page.getByRole('button', { name: 'Reset view' }).click();
	await expect.poll(async () => sameView(await camera(), home)).toBe(true);
	// R resets as well.
	await page.getByRole('application', { name: /Arrow keys orbit/ }).focus();
	await page.keyboard.press('ArrowUp');
	await expect.poll(async () => sameView(await camera(), home)).toBe(false);
	await page.keyboard.press('r');
	await expect.poll(async () => sameView(await camera(), home)).toBe(true);
});

interface Camera {
	eye: number[];
	target: number[];
	fov: number;
}

/** The same view, to well under a pixel (the numbers go through JSON and the orbit maths). */
function sameView(a: Camera | null, b: Camera | null): boolean {
	if (!a || !b) return false;
	const close = (x: number, y: number) => Math.abs(x - y) < 1e-6;
	return a.eye.every((v, i) => close(v, b.eye[i])) && a.target.every((v, i) => close(v, b.target[i])) && close(a.fov, b.fov);
}

test.describe('without WebGL 2', () => {
	// A browser without WebGL 2: `getContext('webgl2')` returns null, as it does when the GPU
	// or the browser has it switched off. (Launch flags would force a new worker per describe,
	// which Playwright refuses.)
	test.beforeEach(async ({ page }) => {
		await page.addInitScript(() => {
			const original = HTMLCanvasElement.prototype.getContext;
			HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, id: string, ...rest: unknown[]) {
				if (id === 'webgl2') return null;
				return (original as (...a: unknown[]) => unknown).call(this, id, ...rest);
			} as typeof original;
		});
	});

	test('model_viewer_falls_back_without_webgl2', async ({ page }) => {
		const [model] = await setup(page, ['model']);
		await openHarness(page, [model]);
		const viewer = page.getByTestId('model-viewer');
		await expect(viewer).toHaveAttribute('data-state', 'fallback');
		await expect(page.getByTestId('model-fallback')).toContainText('WebGL 2');
		await expect(page.getByRole('button', { name: 'Reset view' })).toBeDisabled();
	});
});

test('filmstrip_arrow_keys_switch_items', async ({ page }) => {
	const files = await setup(page, ['video', 'image', 'model']);
	await openHarness(page, files, ['Hero 16:9', 'Still 07', 'Bottle']);
	const strip = page.getByRole('navigation', { name: 'Files in this version' });
	const item = (name: string) => strip.getByRole('button', { name: new RegExp(`^${name}`) });
	await expect(item('Hero 16:9')).toHaveAttribute('aria-current', 'true');
	await expect(item('Hero 16:9')).toContainText('Video');
	// One tab stop: only the current item is in the tab order.
	await expect(item('Still 07')).toHaveAttribute('tabindex', '-1');

	await item('Hero 16:9').focus();
	await page.keyboard.press('ArrowDown');
	await expect(item('Still 07')).toBeFocused();
	await expect(item('Still 07')).toHaveAttribute('aria-current', 'true');
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'image');
	await page.keyboard.press('End');
	await expect(item('Bottle')).toHaveAttribute('aria-current', 'true');
	await expect(item('Bottle')).toContainText('3D model');
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'model');
	await page.keyboard.press('Home');
	await expect(item('Hero 16:9')).toHaveAttribute('aria-current', 'true');
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'video');
	await page.keyboard.press('ArrowLeft');
	await expect(item('Hero 16:9')).toBeFocused();
});

test('players_axe_clean', async ({ page }) => {
	const files = await setup(page, ['video', 'image', 'model']);
	await openHarness(page, files, ['Hero 16:9', 'Still 07', 'Bottle']);
	const strip = page.getByRole('navigation', { name: 'Files in this version' });
	for (const [name, kind] of [
		['Hero 16:9', 'video'],
		['Still 07', 'image'],
		['Bottle', 'model']
	]) {
		await strip.getByRole('button', { name: new RegExp(`^${name}`) }).click();
		await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', kind);
		if (kind === 'model') {
			await expect(page.getByTestId('model-viewer')).toHaveAttribute('data-state', /ready|fallback/, { timeout: 30_000 });
		}
		// The open shortcuts list is part of the page too.
		if (kind === 'video') await page.getByText('Keyboard shortcuts').click();
		// The watermark is excluded: a decorative, aria-hidden overlay whose faintness is the point
		// (incidental text, WCAG 1.4.3's exception); it never takes focus or clicks.
		const result = await new AxeBuilder({ page })
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.exclude('[data-testid="watermark"]')
			.analyze();
		expect(result.violations.map((v) => `${kind}: ${v.id} ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
	}
});

test('player_controls_usable_at_375px', async ({ page }) => {
	await page.setViewportSize({ width: 375, height: 812 });
	const files = await setup(page, ['video', 'image']);
	await openHarness(page, files, ['Hero 16:9', 'Still 07']);
	const stage = page.getByTestId('media-stage');
	await expect(page.getByTestId('video-player')).toBeVisible();

	const small = async () => {
		const out: string[] = [];
		for (const control of await stage.locator('button, select, [role="slider"], summary').all()) {
			if (!(await control.isVisible())) continue;
			const b = (await control.boundingBox())!;
			if (b.width < 44 || b.height < 44) {
				out.push(`${(await control.getAttribute('aria-label')) ?? (await control.textContent())}: ${b.width}x${b.height}`);
			}
		}
		return out;
	};
	expect(await small()).toEqual([]);
	// The filmstrip is a row on phones, and the page never scrolls sideways.
	const strip = page.getByRole('navigation', { name: 'Files in this version' });
	expect(await strip.locator('ul').evaluate((el) => getComputedStyle(el).flexDirection)).toBe('row');
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);

	await strip.getByRole('button', { name: /^Still 07/ }).click();
	await expect(page.getByTestId('image-viewer')).toBeVisible();
	expect(await small()).toEqual([]);
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
});

/** The <video>'s on-screen box. */
async function videoBox(page: Page) {
	return (await page.locator('video').boundingBox())!;
}

test('phone_video_stage_takes_the_video_shape', async ({ page }) => {
	// QA3-15: at 375 px a 16:9 video gets a 16:9 screen across the full width, not a tall box.
	await page.setViewportSize({ width: 375, height: 812 });
	const [video] = await setup(page, ['video']);
	await openHarness(page, [video]);
	await videoReady(page);
	const stage = (await page.getByTestId('media-stage').boundingBox())!;
	const r = await videoBox(page);
	expect(r.width).toBeGreaterThanOrEqual(stage.width - 4);
	expect(r.width / r.height).toBeCloseTo(320 / 180, 1);
	// Controls are still under the picture, inside the stage.
	await expect(page.getByRole('button', { name: 'Play' })).toBeInViewport();
});

test('phone_vertical_video_fills_the_width_up_to_a_max_height', async ({ page }) => {
	// QA3-15: a 9:16 video played about 145 px wide on a 375 px phone. The manifest's proxy size
	// sets the screen's shape, so a manifest that says 1080 × 1920 gives a vertical screen.
	await page.setViewportSize({ width: 375, height: 812 });
	const [video] = await setup(page, ['video']);
	await page.route(/\/api\/projects\/[^/]+\/files\/[^/]+\/media$/, async (route) => {
		const res = await route.fetch();
		const body = await res.json();
		body.width = 1080;
		body.height = 1920;
		for (const s of body.sources) {
			s.width = 1080;
			s.height = 1920;
		}
		await route.fulfill({ response: res, json: body });
	});
	await openHarness(page, [video]);
	const r = await videoBox(page);
	const viewport = page.viewportSize()!;
	// Far wider than the old ~145 px strip, and never taller than 75 % of the screen.
	expect(r.width).toBeGreaterThan(300);
	expect(r.height).toBeLessThanOrEqual(viewport.height * 0.75 + 1);
	expect(r.height).toBeGreaterThan(r.width);
	await expect(page.getByRole('button', { name: 'Play' })).toBeVisible();
});

test('reduced_motion_no_autoplay_no_watermark_animation', async ({ page }) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.clock.install();
	const [video] = await setup(page, ['video']);
	await openHarness(page, [video]);
	await videoReady(page);
	const v = page.locator('video');
	expect(await v.evaluate((el: HTMLVideoElement) => el.autoplay || !el.paused)).toBe(false);

	const mark = page.getByTestId('watermark');
	const tiles = mark.locator('.tiles');
	// No animated move: the watermark's own transition is off, and the site-wide reduced-motion
	// rule (tokens.css) caps every transition at 0.01 ms, so the duration is "0s" or "1e-05s".
	const transitionMs = () =>
		tiles.evaluate((el) =>
			Math.max(...getComputedStyle(el).transitionDuration.split(',').map((d) => parseFloat(d) * (d.trim().endsWith('ms') ? 1 : 1000)))
		);
	expect(await transitionMs()).toBeLessThan(0.1);
	const before = await mark.getAttribute('data-offset');
	await page.clock.fastForward(30_000);
	await expect(mark).not.toHaveAttribute('data-offset', before!);
	expect(await transitionMs()).toBeLessThan(0.1);
	// Still not playing after the wait.
	expect(await v.evaluate((el: HTMLVideoElement) => el.paused)).toBe(true);
});

test('harness is served when PUBLIC_TEST_HARNESS=1', async ({ page }) => {
	// The page exists only because the dev server runs with the flag (playwright.config.ts); its
	// 404 without the flag is unit-tested (src/lib/media/harness.test.ts). A missing flag would
	// otherwise show up as every test above failing on a 404.
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	const res = await page.goto('/dev/media-harness');
	expect(res?.status()).toBe(200);
});
