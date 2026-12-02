/**
 * Plan 4 fix round B: the review page's web polish. A phone with several items (the fixed item bar
 * and the review actions), the composer as a bottom sheet, unsaved text kept, mark mode, toasts above
 * the bars, the Approve dialog's words, the due line, and the studio board at 375 px.
 */
import { expect, test, type Page } from '@playwright/test';
import { WEB } from './stack';
import { markOn, openReview, reviewFixture, seed, signInAs } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

/** The viewport rectangles of every visible bottom bar. */
async function bars(page: Page) {
	return page.evaluate(() =>
		[...document.querySelectorAll<HTMLElement>('[data-bottom-bar]')]
			.map((el) => el.getBoundingClientRect().toJSON() as { x: number; y: number; width: number; height: number })
			.filter((r) => r.height > 0)
	);
}

test.describe('on a 375 px phone', () => {
	test.use({ viewport: { width: 375, height: 812 } });

	test('three_items_review_actions_sit_above_the_item_bar', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'drafts', kind: 'image', items: 3 });
		await signInAs(page, f.client_lead!.email);
		await openReview(page, f);
		const send = page.getByTestId('send-feedback');
		await expect(send).toBeVisible();
		const item = page.getByTestId('bottom-bar');
		await expect(item).toBeVisible();
		const [s, b] = await Promise.all([send.boundingBox(), item.boundingBox()]);
		// The action bar is not under the item bar...
		expect(s!.y + s!.height, 'Send feedback ends above the item bar').toBeLessThanOrEqual(b!.y);
		// ...and what is at the centre of the button is the button (it can be pressed).
		const hit = await send.evaluate((el) => {
			const r = el.getBoundingClientRect();
			const at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
			return !!at && (el === at || el.contains(at));
		});
		expect(hit, 'the send button is the topmost element at its centre').toBe(true);
		await send.click();
		await expect(page.getByRole('dialog', { name: 'Send feedback to the studio' })).toBeVisible();
	});

	test('composer_is_a_bottom_sheet_that_keeps_the_mark_visible', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'shared', kind: 'image', items: 2 });
		await signInAs(page, f.client_lead!.email);
		await openReview(page, f);
		await markOn(page);
		const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
		// Low on the picture: where a bottom sheet would cover it.
		await page.mouse.click(img.x + img.width * 0.5, img.y + img.height * 0.9);
		const sheet = page.getByTestId('composer-sheet');
		await expect(sheet).toBeVisible();
		await expect(page.getByTestId('composer').getByRole('textbox')).toBeFocused();
		await expect
			.poll(
				async () => {
					const box = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
					const top = (await sheet.boundingBox())!.y;
					return box.y + box.height * 0.9 <= top;
				},
				{ message: 'the marked point is above the sheet' }
			)
			.toBe(true);
	});

	test('toasts_stay_above_the_bottom_bars', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'shared', kind: 'image', items: 3 });
		await signInAs(page, f.client_lead!.email);
		await openReview(page, f);
		await page.getByTestId('comment-whole').click();
		await page.getByTestId('composer').getByRole('textbox').fill('A toast test');
		await page.getByTestId('composer-save').click();
		const toast = page.getByTestId('toast').first();
		await expect(toast).toBeVisible();
		await expect
			.poll(
				async () => {
					const t = (await toast.boundingBox())!;
					const list = await bars(page);
					return list.every((r) => t.y + t.height <= r.y + 1);
				},
				{ message: 'the toast does not cover a bottom bar' }
			)
			.toBe(true);
	});

	test('studio_board_fits_375px_without_page_overflow', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
		await signInAs(page, f.lead.email);
		await page.goto(`/projects/${f.project_id}/feedback`);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('board-row').first()).toBeVisible();
		expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
		await expect(page.getByTestId('board-updated')).toContainText('Last updated');
	});
});

test.describe('on a touch phone', () => {
	test.use({ viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });

	test('mark_mode_ends_after_a_save_on_touch', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
		await signInAs(page, f.client_lead!.email);
		await openReview(page, f);
		await markOn(page);
		const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
		await page.touchscreen.tap(img.x + img.width * 0.4, img.y + img.height * 0.3);
		await page.getByTestId('composer').getByRole('textbox').fill('Tapped');
		await page.getByTestId('composer-save').click();
		await expect(page.getByTestId('composer')).toHaveCount(0);
		await expect(page.getByTestId('mark-mode')).toHaveAttribute('aria-pressed', 'false');
	});
});

test('typed_text_is_kept_when_the_composer_is_hidden', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await page.getByTestId('comment-whole').click();
	await page.getByTestId('composer').getByRole('textbox').fill('Half written');
	await page.keyboard.press('Escape');
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('Half written');
	await expect(page.getByTestId('composer-restored')).toBeVisible();
	// An outside click keeps it too.
	await page.getByRole('heading', { level: 1 }).click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('Half written');
	// Discard forgets it.
	await page.getByTestId('composer-discard').click();
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('');
});

test('escape_leaves_mark_mode_and_marks_stay_tappable', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await markOn(page);
	const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
	await page.mouse.click(img.x + img.width * 0.3, img.y + img.height * 0.4);
	await page.getByTestId('composer').getByRole('textbox').fill('A point');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	// Marking is still on (a mouse); the mark just placed is pressable, and pressing it selects it.
	await expect(page.getByTestId('mark-mode')).toHaveAttribute('aria-pressed', 'true');
	await page.getByTestId('mark').first().click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await expect(page.locator('[data-testid="comment-card"][aria-current="true"]')).toHaveCount(1);
	// Escape leaves marking.
	await page.keyboard.press('Escape');
	await expect(page.getByTestId('mark-mode')).toHaveAttribute('aria-pressed', 'false');
});

// STUDIO-11: a live update reloads the page's data; the comment someone is on stays selected.
test('a_colleagues_comment_never_drops_the_selected_one', async ({ page, request, browser }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await page.getByTestId('comment-whole').click();
	await page.getByTestId('composer').getByRole('textbox').fill('Mine');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	const selected = page.locator('[data-testid="comment-card"][aria-current="true"]');
	await page.getByTestId('comment-card').filter({ hasText: 'Mine' }).getByRole('button', { name: /Show on the picture/ }).click();
	await expect(selected).toHaveCount(1);
	const colleague = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(colleague, f.reviewer!.email);
	for (const body of ['Theirs one', 'Theirs two']) {
		const res = await colleague.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`, {
			data: { item_id: f.items[0].item_id, body, anchor: { kind: 'whole' } }
		});
		expect(res.status()).toBe(201);
		await expect(page.getByTestId('comment-card').filter({ hasText: body })).toBeVisible({ timeout: 25_000 });
		// The reload the live update asked for has had time to arrive too.
		await page.waitForTimeout(1500);
		await expect(selected).toHaveCount(1);
		await expect(selected).toContainText('Mine');
	}
	await colleague.context().close();
});

test('approve_dialog_explains_what_approving_does_and_the_due_line_shows', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await expect(page.getByTestId('due-line')).toContainText(/Feedback (was )?due/);
	await page.getByTestId('approve').click();
	const dialog = page.getByRole('dialog', { name: /Approve Version 1/ });
	await expect(dialog).toContainText('sign-off for delivery');
});

test('studio_reads_the_next_client_round_and_the_due_line', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await expect(page.getByTestId('round-badge')).toHaveText('Next client round: 1 of 3');
	await expect(page.getByTestId('due-line')).toContainText(/Feedback (was )?due/);
});

test('snapshot_is_requested_only_for_comments_that_have_one', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	await signInAs(page, f.lead.email);
	const missing: string[] = [];
	page.on('response', (r) => {
		if (/\/comments\/[^/]+\/snapshot$/.test(r.url()) && r.status() === 404) missing.push(r.url());
	});
	await openReview(page, f);
	await expect(page.getByTestId('comment-card').first()).toBeVisible();
	await page.waitForTimeout(800);
	expect(missing, 'no 404 snapshot requests').toEqual([]);
});
