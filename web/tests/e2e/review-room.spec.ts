/**
 * Redesign W1: the review room. The critique's Must findings as tests: the bar says only what is true (M1,
 * M4, M5), zoom (M6), a hundred items never reach the buttons (M7), no signal and a lost answer (M8),
 * "Not yet" (M10), late comments and their round, the phone one change at a time, the phone on its side.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { WEB } from './stack';
import { markOn, needsRealStorage, openReview, reviewFixture, roomMenu, seed, sendDialog, signInAs, type ReviewFixture } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

const actions = (page: Page) => page.getByTestId('review-actions');
const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

async function comment(page: Page, f: ReviewFixture, body: string, at = { x: 0.5, y: 0.5 }) {
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`, {
		data: { item_id: f.items[0].item_id, body, anchor: { kind: 'point', ...at } }
	});
	expect(res.status()).toBe(201);
	return ((await res.json()) as { id: string }).id;
}

async function axe(page: Page, ...without: string[]) {
	const builder = new AxeBuilder({ page }).exclude('[data-testid="watermark"]');
	for (const w of without) builder.exclude(w);
	const r = await builder.withTags(TAGS).analyze();
	expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
}

/** Nothing scrolls but the comments: the page itself never does. */
async function fits(page: Page) {
	expect(await page.evaluate(() => [document.documentElement.scrollWidth - document.documentElement.clientWidth, document.documentElement.scrollHeight - document.documentElement.clientHeight])).toEqual([0, 0]);
}

test('three_comments_and_send_on_a_laptop', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	await markOn(page);
	await expect(page.getByTestId('tap-hint')).toBeVisible();
	const img = (await page.locator('[data-testid="image-viewer"] img').boundingBox())!;
	let clicks = 0;
	for (const [x, body] of [
		[0.2, 'Darker cap'],
		[0.5, 'Larger logo'],
		[0.8, 'Warmer light']
	] as const) {
		await page.mouse.click(img.x + img.width * x, img.y + img.height * 0.5);
		await page.keyboard.type(body);
		await page.getByTestId('composer-save').click();
		await expect(page.getByTestId('composer')).toHaveCount(0);
		clicks += 2;
	}
	await expect(page.getByTestId('tap-hint')).toHaveCount(0);
	await expect(page.getByTestId('mark')).toHaveCount(3);
	// D7: the button says what sending costs; its name still says what goes.
	await expect(page.getByTestId('send-feedback')).toHaveText('Send for changes (uses a round)');
	await expect(page.getByTestId('send-feedback')).toHaveAccessibleName(/^Send 3 comments: /);
	await page.getByTestId('send-feedback').click();
	await expect(sendDialog(page).getByTestId('send-cost')).toContainText('Uses round 1 of 3');
	await page.getByTestId('send-confirm').click();
	clicks += 2;
	await expect(actions(page)).toContainText('Sent to the studio, 3 comments.');
	expect(clicks).toBe(8);
	// The bar says it: no toast repeats it (S14).
	await expect(page.getByTestId('toast')).toHaveCount(0);
	await axe(page);
});

test('a_late_comment_joins_the_round_until_the_studio_starts', async ({ page, request, browser }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	const first = await comment(page, f, 'First');
	expect((await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/send-feedback`, { data: { drafts: [first] } })).ok()).toBeTruthy();
	await openReview(page, f);
	await page.getByTestId('add-something').click();
	await expect(page.getByTestId('composer')).toContainText('Joins round 1');
	await page.getByTestId('composer').getByRole('textbox').fill('Forgot one');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('review-lead')).toContainText('These join round 1');
	await page.getByTestId('send-feedback').click();
	await expect(sendDialog(page).getByTestId('send-cost')).toContainText('Joins round 1');
	// The studio gives the first one out while the dialog is open: nothing is sent, and it says what it would use.
	const lead = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(lead, f.lead.email);
	const put = await lead.request.put(`/api/projects/${f.project_id}/comments/${first}/assignee`, { data: { user_id: f.lead.user_id } });
	expect(put.ok(), await put.text()).toBeTruthy();
	await page.getByTestId('send-confirm').click();
	await expect(sendDialog(page)).toContainText('The studio has started on round 1. This would use round 2 of 3.');
	await expect(page.getByTestId('drafts-section')).toContainText('Forgot one');
	await page.getByTestId('send-confirm').click();
	await expect(actions(page)).toContainText('Sent to the studio, 2 comments.');
	const rounds = (await (await page.request.get(`/api/projects/${f.project_id}/rounds`)).json()) as { number: number }[];
	expect(rounds.map((r) => r.number).sort()).toEqual([1, 2]);
	await lead.context().close();
});

test('a_send_whose_answer_was_lost_is_never_sent_twice_and_never_says_sent', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await comment(page, f, 'On a train');
	await openReview(page, f);
	await page.getByTestId('send-feedback').click();
	// No signal at all.
	await page.route('**/send-feedback', (r) => r.abort());
	await page.getByTestId('send-confirm').click();
	await expect(sendDialog(page)).toContainText('Not sent. Your comments are kept. Try again.');
	await expect(actions(page)).not.toContainText('Sent to the studio');
	// The request arrives, its answer does not.
	await page.unroute('**/send-feedback');
	await page.route('**/send-feedback', async (r) => {
		await r.fetch();
		await r.abort();
	});
	await page.getByTestId('send-confirm').click();
	await expect(sendDialog(page)).toContainText('Try again.');
	await page.unroute('**/send-feedback');
	await page.getByTestId('send-confirm').click();
	await expect
		.poll(async () => ((await (await page.request.get(`/api/projects/${f.project_id}/rounds`)).json()) as unknown[]).length)
		.toBe(1);
	await page.keyboard.press('Escape');
	await expect(actions(page)).toContainText('Sent to the studio, 1 comment.');
});

test('a_comment_without_signal_keeps_its_words_across_a_reload', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await page.getByTestId('comment-whole').click();
	await page.getByTestId('composer').getByRole('textbox').fill('Typed on a train');
	await page.route('**/versions/*/comments', (r) => (r.request().method() === 'POST' ? r.abort() : r.continue()));
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('composer')).toContainText('Not saved. Your text is kept on this device. Try again.');
	await page.unroute('**/versions/*/comments');
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('comment-whole').click();
	await expect(page.getByTestId('composer').getByRole('textbox')).toHaveValue('Typed on a train');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Typed on a train');
});

test('a_recorded_approval_is_told_as_it_was_and_unsent_comments_are_shown_not_sent', async ({ page, request, browser }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const client = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(client, f.reviewer!.email);
	await comment(client, f, 'Half a thought');
	await signInAs(client, f.client_lead!.email);
	await openReview(client, f);

	await signInAs(page, f.lead.email);
	await openReview(page, f);
	await page.getByTestId('client-said').click();
	const record = page.getByRole('dialog', { name: "Record the client's answer" });
	await record.getByRole('radio', { name: /^Approved / }).check();
	// Names and counts, never the words.
	await expect(record).toContainText(/1 unsent comment by .* will not be sent\./);
	await expect(record).not.toContainText('Half a thought');
	await record.getByRole('radio', { name: 'Call' }).check();
	await record.getByLabel('Note for the record').fill('Told me on the phone');
	await record.getByRole('button', { name: 'Record approval' }).click();
	await expect(actions(page)).toContainText(/Approved on a call, .*Added by /);

	// The client was looking: the bar changes by itself.
	await expect(actions(client)).toContainText(/Approved on a call, .*Added by /, { timeout: 25_000 });
	await expect(actions(client)).toContainText('“Told me on the phone”');
	await expect(actions(client)).not.toContainText('by you');
	await expect(client.getByTestId('drafts-section')).toContainText('Not sent (1)');
	const card = client.getByTestId('drafts-section').getByTestId('comment-card');
	await expect(card.getByTestId('comment-status')).toHaveText('Not sent');
	await expect(card.getByRole('button', { name: 'Disagree' })).toHaveCount(0);
	await expect(client.getByTestId('send-feedback')).toHaveCount(0);
	await expect(client.getByTestId('approve')).toHaveCount(0);
	await client.context().close();
});

test('a_reviewer_says_done_and_the_lead_sees_it_ticked', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.reviewer!.email);
	await comment(page, f, 'The logo is too small');
	await openReview(page, f);
	await page.getByTestId('ready').click();
	await expect(page.getByTestId('ready')).toHaveCount(0);
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await expect(actions(page)).toContainText(/is done/);
	// M3: one the lead disagrees with starts unticked, and the flag stays after the send.
	await page.getByRole('button', { name: 'Disagree' }).click();
	await expect(page.getByTestId('disputed')).toHaveText('You disagree');
	await page.getByTestId('send-feedback').click();
	await expect(sendDialog(page).getByRole('checkbox')).not.toBeChecked();
	await expect(sendDialog(page)).toContainText('You disagree with this one');
	await sendDialog(page).getByRole('checkbox').check();
	await page.getByTestId('send-confirm').click();
	await expect(page.getByTestId('sent-section').getByTestId('disputed')).toHaveText('You disagree');
});

test('a_second_review_one_change_at_a_time_on_a_phone', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'addressed', kind: 'image', items: 3 });
	const context = await browser.newContext({ baseURL: WEB, ...PHONE });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, { ...f, version_id: f.next_version_id! });
	const step = page.getByTestId('change-stepper');
	await expect(step).toContainText('Change 1 of 9');
	await expect(page.getByTestId('approve')).toHaveText('Approve');
	await expect(page.getByTestId('approve')).toHaveClass(/quiet/);
	let taps = 0;
	for (let i = 1; i <= 9; i++) {
		await expect(step).toContainText(`Change ${i} of 9`);
		// Nothing to scroll to: the answer is on the screen, above the bar.
		const good = step.getByRole('button', { name: /^(Looks good|Fine without it)$/ });
		const b = (await good.boundingBox())!;
		const bar = (await actions(page).boundingBox())!;
		expect(b.y + b.height).toBeLessThanOrEqual(bar.y);
		// The note on its own line, the button under it (UI audit 23 Dec, 36).
		expect(bar.height).toBeLessThanOrEqual(120);
		// And the picture keeps its room (round-2 tc #16): whole on the screen, above the bar, at
		// least the phone layout's floor of 180 px.
		const stage = (await page.getByTestId('media-stage').boundingBox())!;
		expect(stage.y).toBeGreaterThanOrEqual(0);
		expect(stage.y + stage.height).toBeLessThanOrEqual(bar.y);
		expect(stage.height).toBeGreaterThanOrEqual(180);
		if (i === 9) await expect(step).toContainText('Not made yet');
		await good.tap();
		taps += 1;
	}
	// M5: one was not made, and the button says so.
	await expect(page.getByTestId('approve')).toHaveText('Approve without 1 change');
	await expect(page.getByTestId('approve')).not.toHaveClass(/quiet/);
	await page.getByTestId('approve').tap();
	await expect(page.getByTestId('approve-missing')).toContainText('This will not be made:');
	await page.getByTestId('approve-confirm').tap();
	taps += 2;
	await expect(actions(page)).toContainText('Approved by you');
	expect(taps).toBe(11);
	await fits(page);
	await context.close();
});

test('not_yet_on_a_phone_asks_what_is_missing_then_goes_on', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'addressed', kind: 'image', items: 3 });
	const context = await browser.newContext({ baseURL: WEB, ...PHONE });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, { ...f, version_id: f.next_version_id! });
	const step = page.getByTestId('change-stepper');
	await step.getByRole('button', { name: 'Not yet' }).tap();
	await expect(step).toContainText('Change 1 of 9');
	await expect(page.getByTestId('composer-sheet')).toContainText('What is still missing?');
	await page.getByTestId('composer').getByRole('textbox').fill('A bit more');
	await page.getByTestId('composer-save').tap();
	await expect(step).toContainText('Change 2 of 9');
	// Without words it can be skipped, and the button says so.
	await step.getByRole('button', { name: 'Not yet' }).tap();
	await expect(page.getByTestId('composer-save')).toHaveText('Next without words');
	await page.getByTestId('composer-save').tap();
	await expect(step).toContainText('Change 3 of 9');
	// D7: the button says what sending costs; its name still says what goes.
	await expect(page.getByTestId('send-feedback')).toHaveText('Send for changes (uses a round)');
	await expect(page.getByTestId('send-feedback')).toHaveAccessibleName(/^Send 2 changes back: /);
	await axe(page);
	await context.close();
});

test('zoom_with_wheel_and_space_pans_and_before_keeps_the_spot', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'addressed', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, { ...f, version_id: f.next_version_id! });
	await needsRealStorage(page, f, test.skip);
	const viewer = page.getByTestId('image-viewer');
	const box = (await viewer.locator('.box').boundingBox())!;
	await page.mouse.move(box.x + box.width * 0.3, box.y + box.height * 0.3);
	await page.mouse.wheel(0, -600);
	const zoom = Number(await viewer.getAttribute('data-zoom'));
	expect(zoom).toBeGreaterThan(2);
	const where = () => viewer.locator('img').evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).m41);
	const before = await where();
	await page.keyboard.down('Space');
	await page.mouse.down();
	await page.mouse.move(box.x + box.width * 0.3 - 60, box.y + box.height * 0.3, { steps: 4 });
	await page.mouse.up();
	await page.keyboard.up('Space');
	await expect.poll(async () => Math.round(before - (await where()))).toBe(60);
	await expect(page.getByTestId('composer')).toHaveCount(0);
	const at = await where();
	await page.locator('body').press('c');
	await expect(page.getByTestId('before-badge')).toBeVisible();
	await expect.poll(async () => Math.abs((await where()) - at)).toBeLessThan(2);
	expect(Number(await viewer.getAttribute('data-zoom'))).toBeCloseTo(zoom, 1);
});

test('two_fingers_zoom_and_never_comment', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const context = await browser.newContext({ baseURL: WEB, ...PHONE });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	const box = (await page.getByTestId('image-viewer').locator('.box').boundingBox())!;
	const x = box.x + box.width / 2;
	const y = box.y + box.height / 2;
	const cdp = await context.newCDPSession(page);
	const send = (type: string, d: number) =>
		cdp.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x: x - d, y, id: 1 }, { x: x + d, y, id: 2 }] } as never);
	await send('touchStart', 30);
	for (const d of [40, 60, 75, 90]) await send('touchMove', d);
	await send('touchEnd', 0);
	await expect.poll(async () => Number(await page.getByTestId('image-viewer').getAttribute('data-zoom'))).toBeGreaterThan(2.5);
	await page.waitForTimeout(400);
	await expect(page.getByTestId('composer')).toHaveCount(0);
	// The page itself did not zoom or scroll.
	expect(await page.evaluate(() => window.visualViewport!.scale)).toBe(1);
	await context.close();
});

test('a_click_on_a_playing_film_pauses_and_the_next_one_comments_on_that_frame', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	await needsRealStorage(page, f, test.skip);
	const player = page.getByTestId('video-player');
	const screen = (await player.locator('.screen').boundingBox())!;
	const middle = [screen.x + screen.width / 2, screen.y + screen.height / 2] as const;
	await page.getByRole('button', { name: 'Play' }).click();
	await expect.poll(() => page.evaluate(() => document.querySelector('video')!.paused)).toBe(false);
	await page.mouse.click(...middle);
	await expect.poll(() => page.evaluate(() => document.querySelector('video')!.paused)).toBe(true);
	await expect(page.getByTestId('composer')).toHaveCount(0);
	await page.waitForTimeout(300);
	const frame = Number(await player.getAttribute('data-frame'));
	await page.mouse.click(...middle);
	await page.getByTestId('composer').getByRole('textbox').fill('Here');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Here');
	const c = (await (await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`)).json()).comments[0];
	expect(c.anchor.frame).toBe(frame);
	expect(Math.abs(c.anchor.x - 0.5)).toBeLessThan(0.02);
});

test('a_hundred_items_scroll_in_their_own_strip_and_never_reach_the_buttons', async ({ page, request }) => {
	test.setTimeout(180_000);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image', items: 100 });
	await signInAs(page, f.client_lead!.email);
	await comment(page, f, 'One comment');
	const asked: string[] = [];
	page.on('request', (r) => /\/files\/[^/]+\/media$/.test(r.url()) && asked.push(r.url()));
	await openReview(page, f);
	const strip = page.getByTestId('item-strip');
	await expect(strip.getByTestId('open-grid')).toContainText('1 of 100');
	// Thumbnails are fetched when they come near, not all hundred at once.
	await page.waitForTimeout(1500);
	expect(new Set(asked).size).toBeLessThan(40);
	for (const width of [1440, 1024, 390]) {
		await page.setViewportSize({ width, height: 844 });
		await fits(page);
		const s = (await strip.boundingBox())!;
		const bar = (await actions(page).boundingBox())!;
		expect(s.x + s.width <= bar.x || s.y + s.height <= bar.y).toBe(true);
		const on = await page.getByTestId('send-feedback').evaluate((el) => {
			const r = el.getBoundingClientRect();
			return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
		});
		expect(on).toBe(true);
	}
	await page.setViewportSize({ width: 1440, height: 900 });
	await strip.getByRole('button', { name: 'Next item' }).click();
	await expect(strip.getByTestId('open-grid')).toContainText('2 of 100');
	await strip.getByTestId('open-grid').click();
	const grid = page.getByRole('dialog', { name: 'All items' });
	await grid.getByRole('button', { name: 'With comments' }).click();
	await expect(grid.locator('.grid button')).toHaveCount(1);
	await grid.locator('.grid button').click();
	await expect(strip.getByTestId('open-grid')).toContainText('1 of 100');
	await page.getByTestId('send-feedback').click();
	await expect(sendDialog(page).getByTestId('unopened')).toContainText('You have not opened:');
});

test('sixty_comments_fold_by_item_and_filter_and_long_text_folds', async ({ page, request }) => {
	test.setTimeout(120_000);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image', items: 2 });
	await signInAs(page, f.client_lead!.email);
	const long = 'Verpackungsproduktionsgenehmigungsverfahren '.repeat(40);
	for (let i = 0; i < 62; i++) {
		const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`, {
			data: {
				item_id: f.items[i % 2].item_id,
				body: i === 0 ? long : `Point ${i + 1}`,
				anchor: { kind: 'point', x: ((i * 37) % 100) / 100, y: ((i * 61) % 100) / 100 }
			}
		});
		expect(res.status(), await res.text()).toBe(201);
	}
	await openReview(page, f);
	const drafts = page.getByTestId('drafts-section');
	await expect(drafts).toContainText('Not sent yet (62)');
	// The shown item's are open, the other item's folded with their count.
	await expect(drafts.locator('details[open] .comment')).toHaveCount(31);
	await expect(drafts.locator('details:not([open]) summary')).toContainText('(31)');
	const card = page.getByTestId('comment-card').first();
	expect((await card.boundingBox())!.height).toBeLessThan(260);
	await card.getByRole('button', { name: 'Show all' }).click();
	expect((await card.boundingBox())!.height).toBeGreaterThan(400);
	await card.getByRole('button', { name: 'Show less' }).click();
	// The last mark brings its comment into view; the page does not move.
	await page.locator('[data-testid="mark"]').last().click({ force: true });
	await expect(page.locator('[data-testid="comment-card"][aria-current="true"]')).toBeInViewport();
	await fits(page);
	// Thirty marks on one still overlap where the client put them (the position is essential, WCAG 2.5.8).
	await axe(page, '[data-testid="marker-layer"]');
	await page.getByTestId('send-feedback').click();
	await expect(sendDialog(page)).toContainText('Yours (62)');
	await expect(page.getByTestId('send-confirm')).toHaveText('Send 62 comments');
});

test('a_phone_on_its_side_has_the_picture_and_a_drawer', async ({ browser, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image', items: 2 });
	const context = await browser.newContext({ baseURL: WEB, viewport: { width: 844, height: 390 }, hasTouch: true, isMobile: true });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, f);
	const stage = (await page.getByTestId('media-stage').boundingBox())!;
	expect(stage.height).toBeGreaterThan(330);
	await expect(page.getByTestId('comment-panel')).toBeHidden();
	await page.getByTestId('open-drawer').tap();
	await expect(page.getByTestId('comment-panel')).toBeVisible();
	await page.getByTestId('send-feedback').tap();
	await expect(sendDialog(page)).toBeVisible();
	await fits(page);
	await context.close();
});

test('a_file_being_prepared_and_one_that_cannot_load_say_so', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	let ready = false;
	await page.route('**/api/projects/*/files/*/media', async (r) => {
		const res = await r.fetch().catch(() => null);
		if (!res) return r.abort().catch(() => {});
		const m = await res.json();
		// A request still in flight when the route is taken off (or the page leaves) is already handled: not a failure.
		await r.fulfill({ status: res.status(), contentType: 'application/json', body: JSON.stringify(ready ? m : { ...m, status: 'processing', sources: [] }) }).catch(() => {});
	});
	await page.clock.install();
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	// The first visit of the room's page can wait on the dev server compiling it.
	await expect(page.getByText('This file is being prepared. It appears here when it is ready.')).toBeVisible({ timeout: 45_000 });
	ready = true;
	await page.clock.fastForward(11_000);
	await expect(page.getByTestId('image-viewer')).toBeVisible();

	await page.unroute('**/api/projects/*/files/*/media');
	await page.route('**/api/projects/*/files/*/media', (r) => r.abort());
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await expect(page.getByText('The picture could not be loaded. Check your connection and try again.')).toBeVisible();
	await page.unroute('**/api/projects/*/files/*/media');
	await page.getByRole('button', { name: 'Try again' }).click();
	await expect(page.getByTestId('image-viewer')).toBeVisible();
});

test('the_lead_shares_a_draft_from_the_room_with_only_done_comments_ticked', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	await signInAs(page, f.lead.email);
	const base = `/api/projects/${f.project_id}`;
	const [one] = f.comment_ids!;
	expect((await page.request.put(`${base}/comments/${one}/done`, { data: { done: true } })).status()).toBe(204);
	const made = await page.request.post(`${base}/versions`, { data: { milestone_id: f.milestone_id, kind: 'review', copy_items_from: f.version_id } });
	const next = ((await made.json()) as { id: string }).id;
	await openReview(page, { ...f, version_id: next });
	await expect(page.getByTestId('version-menu')).toContainText('Draft 2');
	await page.getByTestId('share').click();
	const dialog = page.getByRole('dialog', { name: /^Share / });
	// Nothing changed in it, and only the comment marked Done is said to be fixed (M2).
	await expect(dialog.getByTestId('unchanged')).toContainText('same as in Version 1');
	await expect(dialog).toContainText('1 of 3 comments fixed in this version');
	await dialog.getByTestId('share-confirm').click();
	await expect(page.getByTestId('toast').first()).toContainText('has it now');
	await expect(page.getByTestId('client-said')).toBeVisible();
	await signInAs(page, f.client_lead!.email);
	await openReview(page, { ...f, version_id: next });
	await expect(page.getByTestId('changes-section')).toContainText('What you asked for: 1 of 3 made');
	await roomMenu(page, 'About this file');
	await expect(page.getByTestId('file-details')).not.toContainText('File size');
});

test('eight_changes_on_a_laptop_and_switching_versions_in_the_room', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'addressed', kind: 'image' });
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	page.on('console', (m) => m.type() === 'error' && /ReferenceError|TypeError/.test(m.text()) && errors.push(m.text()));
	await signInAs(page, f.client_lead!.email);
	await openReview(page, { ...f, version_id: f.next_version_id! });
	// Another version in the same room, and back: the bar is that version's, nothing of the other stays.
	await page.getByTestId('version-menu').click();
	await page.getByRole('menuitem', { name: /^Version 1/ }).click();
	await expect(page.getByTestId('earlier-version')).toBeVisible();
	await expect(actions(page)).toContainText('This is an earlier version.');
	await expect(page.getByTestId('changes-section')).toHaveCount(0);
	await page.getByTestId('earlier-version').getByRole('link').click();
	await expect(page.getByTestId('changes-section')).toContainText('8 of 9 made');
	// S8: the still was shown, so the eight that are made can be answered together (and taken back).
	await page.getByTestId('all-good').click();
	await expect(page.getByTestId('toast').first()).toContainText('8 changes look good');
	await expect(actions(page)).toContainText('8 of 9 looked at');
	await expect(page.getByTestId('approve')).toHaveText('Approve');
	// "Still want it" asks for the one that was not made again, in a comment of its own.
	await page.getByTestId('not-made').getByRole('button', { name: 'Still want it' }).click();
	await expect(page.getByTestId('composer')).toContainText('What do you still want?');
	await page.getByTestId('composer').getByRole('textbox').fill('Please do this one');
	await page.getByTestId('composer-save').click();
	// D7: the button says what sending costs; its name still says what goes.
	await expect(page.getByTestId('send-feedback')).toHaveText('Send for changes (uses a round)');
	await expect(page.getByTestId('send-feedback')).toHaveAccessibleName(/^Send 1 comment: /);
	await expect(page.getByTestId('not-made').getByRole('button', { name: 'Still want it' })).toHaveAttribute('aria-pressed', 'true');
	// Deleted again, with Undo: "fine without it", and the button says what it does.
	await page.getByRole('button', { name: /^(More for|Edit or delete) comment 1\d$/ }).click();
	await page.getByRole('menuitem', { name: 'Delete' }).click();
	await page.getByTestId('not-made').getByRole('button', { name: 'Fine without it' }).click();
	await expect(page.getByTestId('approve')).toHaveText('Approve without 1 change');
	expect(errors).toEqual([]);
});
