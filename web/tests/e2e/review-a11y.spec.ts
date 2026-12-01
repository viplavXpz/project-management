/**
 * Plan 4 A5 accessibility: the review page by keyboard only, axe in both audiences and both
 * colour schemes, and named, announced marks.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { WEB } from './stack';
import { needsRealStorage, openReview, reviewFixture, seed, signInAs } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });

const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

test.beforeEach(async ({ request }) => {
	await seed(request);
});

test('review_keyboard_only_journey', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	// Tab to the player and step three frames.
	for (let i = 0; i < 40; i++) {
		await page.keyboard.press('Tab');
		if (await page.getByTestId('video-player').evaluate((el) => el === document.activeElement)) break;
	}
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('ArrowRight');
	// Tab to "Mark on the picture", Space, then into the layer.
	for (let i = 0; i < 40; i++) {
		await page.keyboard.press('Tab');
		if (await page.getByTestId('mark-mode').evaluate((el) => el === document.activeElement)) break;
	}
	await page.keyboard.press('Space');
	await page.keyboard.press('Shift+Tab');
	for (let i = 0; i < 40 && !(await page.getByTestId('annotation-layer').evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Shift+Tab');
	}
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowUp');
	await page.keyboard.press('Enter');
	await expect(page.getByTestId('annotation-status')).toContainText('Point placed at 50 % across, 49 % down, frame 4');
	// The composer has focus; I and O are typed text there, so set the range with its buttons.
	await page.keyboard.type('Keyboard only');
	await page.keyboard.press('Tab'); // Set in
	await page.keyboard.press('Enter');
	await page.getByTestId('composer-save').focus();
	await page.keyboard.press('Enter');
	await expect(page.getByTestId('drafts-section')).toContainText('Your drafts (1)');
	// J / K reach it in the list.
	await page.getByTestId('comment-panel').getByRole('heading', { name: 'Comments' }).click();
	await page.keyboard.press('j');
	await expect(page.getByTestId('comment-card').first()).toHaveAttribute('aria-current', 'true');
});

for (const scheme of ['light', 'dark'] as const) {
	test(`review_axe_clean (${scheme})`, async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
		await page.emulateMedia({ colorScheme: scheme });
		for (const who of [f.client_lead!.email, f.lead.email]) {
			await signInAs(page, who);
			await openReview(page, f);
			expect((await new AxeBuilder({ page }).include('main').exclude('[data-testid="watermark"]').withTags(TAGS).analyze()).violations).toEqual([]);
		}
	});
}

test('marks_have_names_and_live_region_announces', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await expect(page.getByRole('button', { name: /^Draft · .*: "Make the cap darker"$/ })).toBeVisible();
	await page.getByTestId('mark-mode').click();
	await page.getByTestId('annotation-layer').focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('Enter');
	await expect(page.getByTestId('annotation-status')).toHaveText('Point placed at 50 % across, 50 % down');
});
