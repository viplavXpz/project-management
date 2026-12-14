/**
 * The final review before the showcase (ux-review/final-review.md), client room and "Client said…": the declined
 * change in the second review (B2), the lost first click (S3), opened items (S4), the waiting extra round
 * (S5), "Riya knows you are done" (S9), changing an answer (S10) and the small ones under "Later".
 */
import { expect, test, type Page } from '@playwright/test';
import { WEB } from './stack';
import { openReview, reviewFixture, seed, sendDialog, signInAs, type ReviewFixture } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

const actions = (page: Page) => page.getByTestId('review-actions');
const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };

async function comment(page: Page, f: ReviewFixture, body: string, item = 0) {
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`, {
		data: { item_id: f.items[item].item_id, body, anchor: { kind: 'point', x: 0.5, y: 0.5 } }
	});
	expect(res.status()).toBe(201);
	return ((await res.json()) as { id: string }).id;
}

const REASON = 'A second candle would hide the figs';
/** Nine comments, eight made in Version 2, the ninth declined with a reason. */
async function declined(page: Page, request: Parameters<typeof reviewFixture>[0]) {
	const f = (await reviewFixture(request, { state: 'addressed', kind: 'image' })) as ReviewFixture & { addressed_ids: string[] };
	const left = f.comment_ids!.find((id) => !f.addressed_ids.includes(id));
	await signInAs(page, f.lead.email);
	const res = await page.request.post(`/api/projects/${f.project_id}/comments/${left}/status`, { data: { action: 'not_changing', reason: REASON } });
	expect(res.ok(), await res.text()).toBeTruthy();
	await signInAs(page, f.client_lead!.email);
	return { ...f, version_id: f.next_version_id! };
}

test('a_declined_change_counts_in_the_second_review_with_its_reason', async ({ page, request, browser }) => {
	const f = await declined(page, request);
	await openReview(page, f);
	const section = page.getByTestId('changes-section');
	await expect(section).toContainText('What you asked for: 8 of 9 made, 1 not changing');
	await expect(page.getByTestId('not-made')).toContainText(`Not changing: ${REASON}`);
	await page.getByTestId('all-good').click();
	await expect(actions(page)).toContainText('8 of 9 looked at');
	await expect(page.getByTestId('approve')).toHaveText('Approve');
	await page.getByTestId('not-made').getByRole('button', { name: 'Fine without it' }).click();
	await expect(page.getByTestId('approve')).toHaveText('Approve without 1 change');
	// A phone shows it as one of the nine.
	const context = await browser.newContext({ baseURL: WEB, ...PHONE });
	const phone = await context.newPage();
	await signInAs(phone, f.client_lead!.email);
	await openReview(phone, f);
	const step = phone.getByTestId('change-stepper');
	await expect(step).toContainText('Change 1 of 9');
	for (let i = 0; i < 8; i++) await step.getByRole('button', { name: 'Next change' }).tap();
	await expect(step).toContainText(`Not changing: ${REASON}`);
	await context.close();
	await page.getByTestId('approve').click();
	await expect(page.getByTestId('approve-missing')).toContainText('This will not be made:');
	await expect(page.getByTestId('approve-missing')).toContainText(REASON);
	await page.getByTestId('approve-confirm').click();
	await expect(actions(page)).toContainText('Approved by you');
});

test('fine_without_it_survives_a_reload', async ({ page, request }) => {
	const f = await declined(page, request);
	await openReview(page, f);
	await page.getByTestId('all-good').click();
	await page.getByTestId('not-made').getByRole('button', { name: 'Fine without it' }).click();
	await expect(page.getByTestId('approve')).toHaveText('Approve without 1 change');
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('approve')).toHaveText('Approve without 1 change');
	await expect(page.getByTestId('not-made').getByRole('button', { name: 'Fine without it' })).toHaveAttribute('aria-pressed', 'true');
});

test('an_answer_can_be_changed_and_the_unsent_comment_goes_with_undo', async ({ page, request }) => {
	const f = await declined(page, request);
	await openReview(page, f);
	const first = page.getByTestId('changes-section').getByRole('group', { name: /^Answer change/ }).first();
	const good = first.getByRole('button', { name: 'Looks good' });
	const not = first.getByRole('button', { name: 'Not yet' });
	await not.click();
	await page.getByTestId('composer').getByRole('textbox').fill('Still too light');
	await page.getByTestId('composer-save').click();
	await expect(not).toHaveAttribute('aria-pressed', 'true');
	await good.click();
	await expect(good).toHaveAttribute('aria-pressed', 'true');
	await expect(not).toHaveAttribute('aria-pressed', 'false');
	await expect(page.getByTestId('drafts-section')).toHaveCount(0);
	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(not).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByTestId('drafts-section')).toContainText('Still too light');
	// The pointer rests where the toast was: one under it would stay and lie over the last row.
	await page.mouse.move(5, 5);
	await expect(page.getByTestId('toast')).toHaveCount(0);
	// The same for one that was not made.
	const last = page.getByTestId('not-made');
	await last.getByRole('button', { name: 'Still want it' }).click();
	await page.getByTestId('composer').getByRole('textbox').fill('Please, two candles');
	await page.getByTestId('composer-save').click();
	await last.getByRole('button', { name: 'Fine without it' }).click();
	await expect(last.getByRole('button', { name: 'Fine without it' })).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByTestId('drafts-section')).not.toContainText('two candles');
	// Sent back: the list keeps its nine, and there is nothing more to answer on that one.
	await page.getByTestId('send-feedback').click();
	await page.getByTestId('send-confirm').click();
	await expect(page.locator('[data-status="reopened"]')).toContainText('Sent back');
	await expect(page.getByTestId('changes-section')).toContainText('8 of 9 made, 1 not changing');
	await expect(page.locator('[data-status="reopened"]').getByRole('button', { name: 'Looks good' })).toHaveCount(0);
});

test('a_reviewer_reads_that_the_lead_knows_and_send_stays_quiet', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.reviewer!.email);
	await comment(page, f, 'The logo is too small');
	await openReview(page, f);
	await page.getByTestId('ready').click();
	await expect(actions(page)).toContainText(/ knows? you are done/);
	await expect(page.getByTestId('send-feedback')).toHaveClass(/quiet/);
});

test('an_item_with_ones_own_comment_or_opened_before_is_not_called_unopened', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image', items: 4 });
	await signInAs(page, f.client_lead!.email);
	await comment(page, f, 'On the second', 1);
	await openReview(page, f);
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}?item=${f.items[2].file_id}`);
	await expect(page.locator('[data-testid="media-stage"] img').first()).toBeVisible();
	await page.waitForTimeout(500);
	// Signing in again clears the tab's storage; the device still knows.
	await page.evaluate(() => sessionStorage.clear());
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await page.getByTestId('send-feedback').click();
	await expect(sendDialog(page).getByTestId('unopened')).toBeVisible();
	// Shown now, commented on, opened before the reload: only the fourth is left.
	await expect(sendDialog(page).getByTestId('unopened')).toHaveText(/^You have not opened: [^,]*4\.$/);
});

test('an_extra_round_that_waits_is_said_by_name', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'sent', kind: 'image', round_limit: 1 });
	await signInAs(page, f.lead.email);
	const put = await page.request.put(`/api/projects/${f.project_id}/comments/${f.comment_ids![0]}/assignee`, { data: { user_id: f.lead.user_id } });
	expect(put.ok(), await put.text()).toBeTruthy();
	await signInAs(page, f.client_lead!.email);
	const one = await comment(page, f, 'One more');
	const sent = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/send-feedback`, { data: { drafts: [one] } });
	expect(sent.ok(), await sent.text()).toBeTruthy();
	await page.goto(`/projects/${f.project_id}`);
	await expect(page.getByTestId('rounds-used')).toHaveText(/^1 of 1 feedback round used\. Extra round asked, .+ will answer$/);
	await expect(page.getByTestId('turn-card')).toContainText(/Extra round asked, .+ will answer/);
	// "Agreed date" stands over its column.
	await page.setViewportSize({ width: 1440, height: 900 });
	const head = page.getByText('Agreed date', { exact: true });
	if (await head.count()) {
		const a = (await head.boundingBox())!.x;
		const b = (await page.getByTestId('step').first().locator('.date').boundingBox())!.x;
		expect(Math.abs(a - b)).toBeLessThanOrEqual(1);
	}
});

test('typed_words_then_one_click_on_a_channel_counts', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await page.getByTestId('client-said').click();
	const dialog = page.getByRole('dialog', { name: "Record the client's answer" });
	await dialog.getByRole('checkbox', { name: /^Changes to/ }).click();
	// Nothing to click first: the box has the focus.
	await expect(dialog.getByTestId('said-paste')).toBeFocused();
	await page.keyboard.type('Make the cap darker');
	await page.keyboard.press('Enter');
	await page.keyboard.type('Move the logo up');
	const whatsapp = dialog.getByRole('radio', { name: 'WhatsApp' });
	const b = (await whatsapp.boundingBox())!;
	// As a person clicks: the finger stays down for a moment.
	await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
	await page.mouse.down();
	await page.waitForTimeout(90);
	await page.mouse.up();
	await expect(whatsapp).toBeChecked();
	await expect(dialog.getByTestId('said-line')).toHaveCount(2);
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toHaveCount(0);
});

test('text_from_before_and_undo_are_shown_only_when_true', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await comment(page, f, 'Delete me');
	await openReview(page, f);
	await page.getByTestId('comment-whole').click();
	await page.getByTestId('composer').getByRole('textbox').pressSequentially('Brand new words');
	await expect(page.getByTestId('composer-restored')).toHaveCount(0);
	await page.keyboard.press('Escape');
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer-restored')).toBeVisible();
	await page.getByTestId('composer-discard').click();
	await page.getByRole('button', { name: /^(More for|Edit or delete) comment/ }).click();
	await page.getByRole('menuitem', { name: 'Delete' }).click();
	await expect(page.getByTestId('toast')).toContainText('Comment deleted');
	// Held with the pointer, it would stay: the approval takes it away.
	await page.getByTestId('toast').hover();
	await page.getByTestId('approve').focus();
	await page.keyboard.press('Enter');
	await page.getByTestId('approve-confirm').focus();
	await page.keyboard.press('Enter');
	await expect(actions(page)).toContainText('Approved by you');
	await expect(page.getByTestId('toast').filter({ hasText: 'Comment deleted' })).toHaveCount(0, { timeout: 1500 });
});
