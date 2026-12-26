/**
 * Plan 4 A4: points, rectangles and ranges on video and stills, by mouse, touch and keyboard.
 * Each check reads back what the API stored (normalised to the picture), so the letterbox and
 * the still viewer's zoom never leak into the anchor. (The 2.39:1-in-16:9 letterbox maths is in
 * the vitest `letterbox_and_zoom_round_trip`; the media fixture has no scope video.)
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { WEB } from './stack';
import { markOn, needsRealStorage, openReview, reviewFixture, seed, signInAs, type ReviewFixture } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

async function comments(page: Page, f: ReviewFixture) {
	const res = await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`);
	return (await res.json()).comments as { id: string; anchor: Record<string, number | number[] | string> }[];
}

async function save(page: Page, body: string) {
	const composer = page.getByTestId('composer');
	await expect(composer).toBeVisible();
	await composer.getByRole('textbox').fill(body);
	await composer.getByTestId('composer-save').click();
	await expect(composer).toHaveCount(0);
}

/** Where `(nx, ny)` of the picture is on screen (the overlay's content box). */
async function screenPoint(page: Page, nx: number, ny: number) {
	const box = (await page.getByTestId('annotation-layer').boundingBox())!;
	// The content box is the image or video inside the layer; the marker layer shares it. Read
	// it from a probe: the layer's own size and the media's natural size.
	const content = await page.evaluate(() => {
		const v = document.querySelector('video');
		const img = document.querySelector<HTMLImageElement>('[data-testid="image-viewer"] img');
		const el = (v ?? img)!;
		const r = el.getBoundingClientRect();
		if (v) {
			const s = Math.min(r.width / v.videoWidth, r.height / v.videoHeight);
			const w = v.videoWidth * s;
			const h = v.videoHeight * s;
			return { left: r.left + (r.width - w) / 2, top: r.top + (r.height - h) / 2, width: w, height: h };
		}
		return { left: r.left, top: r.top, width: r.width, height: r.height };
	});
	void box;
	return { x: content.left + nx * content.width, y: content.top + ny * content.height };
}

test('place_point_on_video_frame', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await page.getByTestId('video-player').focus();
	for (let i = 0; i < 10; i++) await page.keyboard.press('ArrowRight');
	const p = await screenPoint(page, 0.25, 0.75);
	await page.mouse.click(p.x, p.y);
	await save(page, 'Darker here');
	const [c] = await comments(page, f);
	expect(c.anchor.kind).toBe('point');
	expect(c.anchor.frame).toBe(10);
	expect(Math.abs((c.anchor.x as number) - 0.25)).toBeLessThan(0.02);
	expect(Math.abs((c.anchor.y as number) - 0.75)).toBeLessThan(0.02);
});

test('drag_rect_on_still_zoomed', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	// Marks stay pressable (P-15), so the second drag starts away from the first mark.
	const drag = async (body: string, top = 0.4) => {
		await markOn(page);
		const a = await screenPoint(page, 0.4, top);
		const b = await screenPoint(page, 0.6, top + 0.1);
		await page.mouse.move(a.x, a.y);
		await page.mouse.down();
		await page.mouse.move(b.x, b.y, { steps: 5 });
		await page.mouse.up();
		await save(page, body);
	};
	await drag('At fit');
	await page.getByRole('button', { name: 'Actual size', exact: true }).click();
	await drag('At 100 %', 0.55);
	const rects = (await comments(page, f)).map((c) => c.anchor);
	expect(rects).toHaveLength(2);
	for (const r of rects) {
		expect(r.kind).toBe('rect');
		expect(Math.abs((r.x as number) - 0.4)).toBeLessThan(0.02);
		expect(Math.abs((r.w as number) - 0.2)).toBeLessThan(0.02);
	}
});

test('place_rect_by_keyboard', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await page.getByTestId('annotation-layer').focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('r');
	await page.keyboard.press('Shift+ArrowRight');
	await page.keyboard.press('Shift+ArrowDown');
	await page.keyboard.press('r');
	await page.keyboard.press('ArrowLeft');
	await page.keyboard.press('Enter');
	await expect(page.getByTestId('annotation-status')).toContainText('Rectangle placed');
	await save(page, 'By keyboard');
	const [c] = await comments(page, f);
	expect(c.anchor.kind).toBe('rect');
	expect(c.anchor.w as number).toBeCloseTo(0.2, 5);
	expect(c.anchor.h as number).toBeCloseTo(0.2, 5);
	expect(c.anchor.x as number).toBeCloseTo(0.44, 5);
});

test('range_in_out_by_keys', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	const player = page.getByTestId('video-player');
	await player.focus();
	for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowRight');
	await expect(player).toHaveAttribute('data-frame', '5'); // seeking is asynchronous
	await page.getByTestId('comment-whole').click();
	await page.getByRole('button', { name: 'Make it a stretch of time' }).click();
	await player.focus();
	for (let i = 0; i < 10; i++) await page.keyboard.press('ArrowRight');
	await expect(player).toHaveAttribute('data-frame', '15');
	await page.keyboard.press('o');
	await expect(page.getByTestId('scrubber-range')).toBeVisible();
	await save(page, 'This stretch');
	const [c] = await comments(page, f);
	expect(c.anchor.range).toEqual([5, 15]);
});

test('markers_show_only_on_their_frame', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	const player = page.getByTestId('video-player');
	await player.focus();
	await page.keyboard.press('Home');
	await expect(page.getByTestId('mark')).toHaveCount(0);
	for (let i = 0; i < 12; i++) await page.keyboard.press('ArrowRight');
	await expect(player).toHaveAttribute('data-frame', '12');
	await expect(page.getByTestId('mark')).toHaveCount(1);
	await page.keyboard.press('ArrowRight');
	await expect(page.getByTestId('mark')).toHaveCount(0);
});

test('touch_drag_draws_rect_without_scrolling', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const context = await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	// On a touch screen a tap marks a point; "Make it an area" then lets one finger draw.
	const tap = await screenPoint(page, 0.5, 0.2);
	await page.touchscreen.tap(tap.x, tap.y);
	await page.getByTestId('make-area').click();
	await expect(page.getByTestId('image-viewer').locator('.box')).toHaveCSS('touch-action', 'none');
	const before = await page.evaluate(() => window.scrollY);
	const a = await screenPoint(page, 0.3, 0.3);
	const b = await screenPoint(page, 0.7, 0.6);
	// Real touch input (CDP), so the browser makes the pointer events itself and the layer can capture them.
	const cdp = await context.newCDPSession(page);
	await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: a.x, y: a.y, id: 7 }] });
	for (let i = 1; i <= 5; i++) {
		const x = a.x + ((b.x - a.x) * i) / 5;
		const y = a.y + ((b.y - a.y) * i) / 5;
		await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y, id: 7 }] });
	}
	// The page itself must not have scrolled under the drag (the layer has touch-action: none).
	expect(await page.evaluate(() => window.scrollY)).toBe(before);
	await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
	await save(page, 'Touch rect');
	const [c] = await comments(page, f);
	expect(c.anchor.kind).toBe('rect');
	await context.close();
});

test('annotation_axe_clean', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	const tags = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];
	expect((await new AxeBuilder({ page }).include('main').exclude('[data-testid="watermark"]').withTags(tags).analyze()).violations).toEqual([]);
});
