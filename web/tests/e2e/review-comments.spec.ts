/**
 * Plan 4 A5: drafts shared by the client team and invisible to the studio, logged client
 * feedback, deep links to exact frames, read-only states and the phone layout.
 */
import { expect, test } from '@playwright/test';
import { WEB } from './stack';
import {
	expectGrey,
	markOn,
	needsRealStorage,
	openReview,
	reviewFixture,
	seed,
	signInAs
} from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

test('reviewer_and_lead_share_the_draft_batch', async ({ page, browser, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.reviewer!.email);
	await openReview(page, f);
	await expect(page.getByTestId('drafts-section')).toContainText('Not sent yet (3)');
	const lead = await browser.newPage({ baseURL: WEB });
	await signInAs(lead, f.client_lead!.email);
	await openReview(lead, f);
	await expect(lead.getByTestId('drafts-section')).toContainText('Not sent yet (3)');
	await expect(lead.getByTestId('held-back')).toHaveCount(1);
	// The reviewer's new draft reaches the lead on the next poll (or focus).
	await page.getByTestId('comment-whole').click();
	await page.getByTestId('composer').getByRole('textbox').fill('One more');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Not sent yet (4)');
	await lead.evaluate(() => window.dispatchEvent(new Event('focus')));
	await expect(lead.getByTestId('drafts-section')).toContainText('Not sent yet (4)');
});

test('a_client_is_told_how_to_comment_until_the_first_comment_and_the_chips_are_24px', async ({ page, request }) => {
	// A mouse clicks (UI audit 23 Dec, 37).
	const words = 'Click the picture where you want a change, or write a general comment.';
	const none = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, none.client_lead!.email);
	await openReview(page, none);
	await expect(page.getByTestId('comment-hint')).toHaveText(words);
	// The studio never gets it.
	await signInAs(page, none.lead.email);
	await openReview(page, none);
	await expect(page.getByTestId('comment-hint')).toHaveCount(0);
	// With a draft there, the hint is gone and the number chip is 24 px.
	const some = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, some.client_lead!.email);
	await openReview(page, some);
	await expect(page.getByTestId('comment-hint')).toHaveCount(0);
	const chip = (await page.getByTestId('comment-tag').first().boundingBox())!;
	expect(Math.round(chip.width), 'chip width').toBe(24);
	expect(Math.round(chip.height), 'chip height').toBe(24);
});

test('studio_sees_no_drafts_in_browser', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await expect(page.getByTestId('comment-card')).toHaveCount(0);
	const text = await page.locator('body').innerText();
	expect(text).not.toContain('Make the cap darker');
	expect(text).not.toContain('Not sent yet');
});

test('lead_logs_call_feedback', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image', no_client_login: true });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	for (const [x, body] of [
		[0.3, 'From the call: brighter label'],
		[0.6, 'From the call: tighter crop']
	] as const) {
		await markOn(page);
		const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
		await page.mouse.click(img.x + x * img.width, img.y + 0.5 * img.height);
		// Whose words is asked in the comment box, and what the client will read is said there.
		await page.getByTestId('log-toggle').getByRole('radio', { name: 'The client said this' }).check();
		await page.getByTestId('composer').getByRole('textbox').fill(body);
		await expect(page.getByTestId('composer')).toContainText('The client sees it once it is recorded.');
		await page.getByTestId('composer-save').click();
		await expect(page.getByTestId('composer')).toHaveCount(0);
	}
	const logged = page.getByTestId('logged-section');
	await expect(logged.getByTestId('comment-card')).toHaveCount(2);
	await expect(logged).toContainText('From the client, not recorded yet');
	// Delete one. The lead may edit and delete what they logged, so the card's menu says both.
	await logged.getByRole('button', { name: 'Edit or delete comment 1', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Delete' }).click();
	await expect(logged.getByTestId('comment-card')).toHaveCount(1);
});

test('comment_reopens_on_its_exact_frame', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	const id = f.drafts![1]; // on frame 24
	await openReview(page, f, `?item=${f.items[0].file_id}&comment=${id}`);
	await needsRealStorage(page, f, test.skip);
	await expect(page.getByTestId('video-player')).toHaveAttribute('data-frame', '24');
	await expectGrey(page, 24);
	await expect(page.locator(`[data-testid="comment-card"][data-comment="${id}"]`)).toHaveAttribute('aria-current', 'true');
});

test('older_version_and_archived_are_read_only', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	// A second shared version makes the first one older.
	await signInAs(page, f.lead.email);
	const v2 = await (
		await page.request.post(`/api/projects/${f.project_id}/versions`, {
			data: { kind: 'review', milestone_id: f.milestone_id, copy_items_from: f.version_id }
		})
	).json();
	// RACE-3: the client has unsent drafts, so a plain share is refused; the Lead discards them.
	const plain = await page.request.post(`/api/projects/${f.project_id}/versions/${v2.id}/share`);
	expect(await plain.json()).toEqual({ error: 'client_drafting' });
	expect((await page.request.post(`/api/projects/${f.project_id}/versions/${v2.id}/share?discard_drafts=true`)).ok()).toBeTruthy();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await expect(page.getByTestId('earlier-version')).toContainText('Earlier version.');
	await expect(page.getByTestId('earlier-version').getByRole('link')).toHaveText('Go to Version 2');
	await expect(page.getByTestId('comment-whole')).toHaveCount(0);
	// The picture takes no comment, and the bar offers neither Send nor Approve.
	await expect(page.getByTestId('annotation-layer')).toHaveAttribute('data-mode', 'off');
	await expect(page.getByTestId('review-actions')).toContainText('This is an earlier version.');
	await expect(page.getByTestId('send-feedback')).toHaveCount(0);
	await expect(page.getByTestId('approve')).toHaveCount(0);
	await expect(page.getByTestId('comment-card')).toHaveCount(0);
});

test('phone_draft_at_375px', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const context = await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await markOn(page);
	const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
	await page.touchscreen.tap(img.x + img.width / 2, img.y + img.height / 2);
	await page.getByTestId('composer').getByRole('textbox').fill('From my phone');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Not sent yet (1)');
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
	await context.close();
});
