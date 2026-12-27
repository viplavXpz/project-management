/**
 * The review room's polish (Plan 4 fix round B, redesign W1). A phone with several items, the composer as
 * a bottom sheet, unsaved text kept, taps and marks, toasts above the bar, the Approve dialog's words,
 * the due day, and the project's whole list at 375 px.
 */
import { expect, test, type Page } from '@playwright/test';
import { WEB } from './stack';
import { markOn, openReview, reviewFixture, roomMenu, seed, sendDialog, signInAs } from './review-helpers';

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

	test('three_items_one_bar_and_the_send_button_is_on_top', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'drafts', kind: 'image', items: 3 });
		await signInAs(page, f.client_lead!.email);
		await openReview(page, f);
		const send = page.getByTestId('send-feedback');
		await expect(send).toBeVisible();
		// One bar, inside the window: the note on its line and the buttons under it (UI audit 23 Dec,
		// 36: the 72 px cap pushed a second button off the screen), and the thumbnails are not under it.
		const list = await bars(page);
		expect(list).toHaveLength(1);
		expect(list[0].height).toBeLessThanOrEqual(180);
		expect(list[0].y + list[0].height).toBeLessThanOrEqual(812 + 1);
		const strip = (await page.getByTestId('item-strip').boundingBox())!;
		expect(strip.y + strip.height).toBeLessThanOrEqual(list[0].y);
		// The taller bar leaves the picture its room (round-2 tc #16): the stage is whole on the
		// screen, above the bar, and keeps the phone layout's floor of 180 px.
		const stage = (await page.getByTestId('media-stage').boundingBox())!;
		expect(stage.y).toBeGreaterThanOrEqual(0);
		expect(stage.y + stage.height).toBeLessThanOrEqual(list[0].y);
		expect(stage.height).toBeGreaterThanOrEqual(180);
		// What is at the centre of the button is the button (it can be pressed).
		const hit = await send.evaluate((el) => {
			const r = el.getBoundingClientRect();
			const at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
			return !!at && (el === at || el.contains(at));
		});
		expect(hit, 'the send button is the topmost element at its centre').toBe(true);
		await send.click();
		await expect(sendDialog(page)).toBeVisible();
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
		// Adding says nothing (the comment is there); deleting offers Undo.
		await page.getByRole('button', { name: /^(More for|Edit or delete) comment 1$/ }).click();
		await page.getByRole('menuitem', { name: 'Delete' }).click();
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
		await expect(page).toHaveURL(/\/versions\/[0-9a-f-]+\?all=1$/);
		await page.locator('html[data-hydrated]').waitFor();
		// The words come first on a phone (the old table had them off the screen).
		const card = page.getByTestId('comment-card').first();
		await expect(card).toContainText('Make the cap darker');
		const box = (await card.boundingBox())!;
		expect(box.x + box.width).toBeLessThanOrEqual(375);
		expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
	});
});

test.describe('on a touch phone', () => {
	test.use({ viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });

	test('a_tap_opens_the_comment_box_and_a_double_tap_zooms_without_marking', async ({ page, request }) => {
		const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
		await signInAs(page, f.client_lead!.email);
		await openReview(page, f);
		await markOn(page);
		const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
		await page.touchscreen.tap(img.x + img.width * 0.4, img.y + img.height * 0.3);
		await page.getByTestId('composer').getByRole('textbox').fill('Tapped');
		await page.getByTestId('composer-save').click();
		await expect(page.getByTestId('composer')).toHaveCount(0);
		await expect(page.getByTestId('mark')).toHaveCount(1);
		const viewer = page.getByTestId('image-viewer');
		await expect(viewer).toHaveAttribute('data-zoom', '1.00');
		for (let i = 0; i < 2; i++) await page.touchscreen.tap(img.x + img.width * 0.7, img.y + img.height * 0.7);
		await expect(viewer).toHaveAttribute('data-zoom', '2.00');
		await page.waitForTimeout(500);
		await expect(page.getByTestId('composer')).toHaveCount(0);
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
	await page.getByTestId('top-bar').getByText('Review fixture').first().click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('Half written');
	// Discard forgets it.
	await page.getByTestId('composer-discard').click();
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('');
});

test('a_mark_selects_its_comment_and_another_click_moves_the_unsaved_one', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await markOn(page);
	const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
	await page.mouse.click(img.x + img.width * 0.3, img.y + img.height * 0.4);
	await page.getByTestId('composer').getByRole('textbox').fill('A point');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	// The mark just placed is pressable: it selects its comment and opens no new one.
	await page.getByTestId('mark').first().click();
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await expect(page.locator('[data-testid="comment-card"][aria-current="true"]')).toHaveCount(1);
	// Half-written words follow the next click to another spot.
	await page.mouse.click(img.x + img.width * 0.6, img.y + img.height * 0.6);
	await page.getByTestId('composer').getByRole('textbox').fill('Still the same words');
	await page.mouse.click(img.x + img.width * 0.2, img.y + img.height * 0.2);
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('Still the same words');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('mark')).toHaveCount(2);
	const res = await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`);
	const saved = ((await res.json()).comments as { body: string; anchor: { x: number; y: number } }[]).find((c) => c.body.startsWith('Still'))!;
	expect(Math.abs(saved.anchor.x - 0.2)).toBeLessThan(0.02);
	expect(Math.abs(saved.anchor.y - 0.2)).toBeLessThan(0.02);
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
	// The client reads how far the wait is in words (the deadline bar), not a due date.
	await expect(page.getByTestId('review-actions')).toContainText(/Day \d+ of \d+, \d+ working days? left|Last day, until 18:00 IST|\d+ working days? late/);
	await page.getByTestId('approve').click();
	const dialog = page.getByRole('dialog', { name: /Approve Version 1/ });
	await expect(dialog).toContainText('sign-off for delivery');
});

test('studio_reads_the_due_day_and_the_rounds', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await expect(page.getByTestId('review-actions')).toContainText(/ answers by /);
	await roomMenu(page, 'Review rounds');
	await expect(page.getByRole('dialog', { name: 'Review rounds' })).toContainText('No feedback rounds yet.');
});

test('snapshot_is_requested_only_for_comments_that_have_one', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	await signInAs(page, f.lead.email);
	const missing: string[] = [];
	page.on('response', (r) => {
		if (/\/comments\/[^/]+\/snapshot$/.test(r.url()) && r.status() === 404) missing.push(r.url());
	});
	await openReview(page, f);
	// The chosen comment shows its frame.
	await page.getByTestId('comment-card').first().locator('.open').click();
	await expect(page.getByTestId('snapshot-thumb')).toBeVisible();
	await page.waitForTimeout(800);
	expect(missing, 'no 404 snapshot requests').toEqual([]);
});
