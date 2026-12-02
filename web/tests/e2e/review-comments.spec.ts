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
	await expect(page.getByTestId('drafts-section')).toContainText('Your drafts (3)');
	const lead = await browser.newPage({ baseURL: WEB });
	await signInAs(lead, f.client_lead!.email);
	await openReview(lead, f);
	await expect(lead.getByTestId('drafts-section')).toContainText('Your drafts (3)');
	await expect(lead.getByTestId('held-back')).toHaveCount(1);
	// The reviewer's new draft reaches the lead on the next poll (or focus).
	await page.getByTestId('comment-whole').click();
	await page.getByTestId('composer').getByRole('textbox').fill('One more');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Your drafts (4)');
	await lead.evaluate(() => window.dispatchEvent(new Event('focus')));
	await expect(lead.getByTestId('drafts-section')).toContainText('Your drafts (4)');
});

test('studio_sees_no_drafts_in_browser', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await expect(page.getByTestId('comment-card')).toHaveCount(0);
	const text = await page.locator('body').innerText();
	expect(text).not.toContain('Make the cap darker');
	expect(text).not.toContain('Your drafts');
});

test('lead_logs_call_feedback', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image', no_client_login: true });
	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await page.getByTestId('log-toggle').getByRole('checkbox').check();
	for (const [x, body] of [
		[0.3, 'From the call: brighter label'],
		[0.6, 'From the call: tighter crop']
	] as const) {
		await markOn(page);
		const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
		await page.mouse.click(img.x + x * img.width, img.y + 0.5 * img.height);
		await page.getByTestId('composer').getByRole('textbox').fill(body);
		await expect(page.getByTestId('composer-save')).toHaveText('Log for the client');
		await page.getByTestId('composer-save').click();
		await expect(page.getByTestId('composer')).toHaveCount(0);
	}
	const logged = page.getByTestId('logged-section');
	await expect(logged.getByTestId('comment-card')).toHaveCount(2);
	await expect(logged).toContainText('Logged · not recorded yet');
	// Delete one.
	await logged.getByTestId('comment-card').first().getByRole('button', { name: /Delete/ }).click();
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
	await expect(page.getByTestId('composer-closed')).toContainText('This is an earlier version.');
	await expect(page.getByTestId('composer-closed').getByRole('link')).toHaveText('Comment on Version 2');
	await expect(page.getByTestId('comment-bar')).toHaveCount(0);
	await expect(page.getByTestId('comment-card')).toHaveCount(0);
});

test('phone_draft_at_375px', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const context = await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 }, hasTouch: true, isMobile: true });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await page.getByTestId('mark-mode').click();
	const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
	await page.touchscreen.tap(img.x + img.width / 2, img.y + img.height / 2);
	await page.getByTestId('composer').getByRole('textbox').fill('From my phone');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Your drafts (1)');
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
	await context.close();
});
