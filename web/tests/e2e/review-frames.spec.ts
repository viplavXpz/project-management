/**
 * Plan 4 A3: exact paused frames (D29) on the review page, with the luma-coded fixture video
 * (Plan 3: 23.976 fps, 47 frames, frame N a flat grey of luma 16 + (N × 37) mod 220).
 * `chrome` channel (H.264); needs the Garage store for real signed URLs.
 */
import { expect, test } from '@playwright/test';
import { WEB } from './stack';
import { expectGrey, needsRealStorage, openReview, reviewFixture, seed, signInAs } from './review-helpers';
import { pickOption } from './controls';

test.use({ baseURL: WEB, channel: 'chrome' });

const LAST = 46;

test.beforeEach(async ({ request }) => {
	await seed(request);
});

async function goTo(page: import('@playwright/test').Page, n: number) {
	const player = page.getByTestId('video-player');
	await player.focus();
	await page.keyboard.press('Home');
	for (let i = 0; i < n; i++) await page.keyboard.press('ArrowRight');
	await expect(player).toHaveAttribute('data-frame', String(n));
}

for (const exactOn of [true, false]) {
	test(`paused_frame_is_exact (exact decoding ${exactOn ? 'on' : 'forced off'})`, async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
		await signInAs(page, f.client_lead!.email);
		if (!exactOn) await page.addInitScript(() => Object.defineProperty(globalThis, 'VideoDecoder', { value: undefined }));
		await openReview(page, f);
		await needsRealStorage(page, f, test.skip);
		for (const n of [0, 1, 23, LAST]) {
			await goTo(page, n);
			await expectGrey(page, n);
		}
		if (exactOn) await expect(page.getByTestId('video-player')).toHaveAttribute('data-exact', 'true');
		else await expect(page.getByTestId('video-player')).toHaveAttribute('data-exact', 'false');
	});
}

test('exact_survives_url_refresh', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await goTo(page, 12);
	await expectGrey(page, 12);
	// A quality switch loads another URL: the same frame stays exact.
	const quality = page.getByLabel('Quality');
	if (await quality.count()) {
		await quality.click();
		const options = await page.getByRole('option').allTextContents();
		await page.keyboard.press('Escape');
		await pickOption(quality, options[options.length - 1].trim());
	}
	await expect(page.getByTestId('video-player')).toHaveAttribute('data-frame', '12');
	await expectGrey(page, 12);
});

test('play_hides_overlay', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await goTo(page, 5);
	await page.getByRole('button', { name: 'Play' }).click();
	await expect(page.getByTestId('exact-frame')).toHaveCSS('visibility', 'hidden');
	await expect(page.getByTestId('video-player')).toHaveAttribute('data-exact', 'false');
});

test('no_csp_violations_with_exact_frames', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	const violations: string[] = [];
	page.on('console', (m) => {
		if (/Content Security Policy/i.test(m.text())) violations.push(m.text());
	});
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await goTo(page, 3);
	await expectGrey(page, 3);
	expect(violations).toEqual([]);
});
