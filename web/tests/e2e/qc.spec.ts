import { expect, test, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// The team runs itself, Task 7: QC by a colleague, following mock-qc-sharing.html (screens 1 and 2).
// Meera, the fixture's artist, makes a draft on "Hero review" and asks a colleague to check it. Each test
// makes its own draft. Needs the fixture's media (a ready file), not the player.
test.use({ baseURL: WEB });

interface Fixture {
	artist_email: string;
	project: string;
	emails: Record<string, string>;
	fix: { comment: string; version: string; file: string };
}
interface Colleague {
	user_id: string;
	name: string;
	on_project: boolean;
}
let fx: Fixture;
let draft: string;

test.beforeEach(async ({ page, request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	expect((await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } })).ok()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true } });
	expect(mine.ok(), await mine.text()).toBeTruthy();
	fx = await mine.json();
	// A draft of Meera's own, with one ready file.
	await signInAs(page, fx.artist_email);
	const shared = (await (await page.request.get(`/api/projects/${fx.project}/versions/${fx.fix.version}`)).json()) as { milestone_id: string };
	const made = await page.request.post(`/api/projects/${fx.project}/versions`, { data: { milestone_id: shared.milestone_id, kind: 'review' } });
	expect(made.status(), await made.text()).toBe(201);
	draft = ((await made.json()) as { id: string }).id;
	const file = await page.request.post('/api/test/media-fixture', {
		data: { project_id: fx.project, version_id: draft, fixture: 'image', slot_name: 'Still 07' }
	});
	expect(file.ok(), await file.text()).toBeTruthy();
});

async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}
async function openRoom(page: Page) {
	await page.goto(`/projects/${fx.project}/versions/${draft}`);
	await page.locator('html[data-hydrated]').waitFor();
}
async function windowOf(browser: Browser, email: string) {
	const ctx = await browser.newContext({ baseURL: WEB });
	const page = await ctx.newPage();
	await signInAs(page, email);
	return { ctx, page };
}
const first = (name: string) => name.split(' ')[0];
/** "Thu 10 Dec", the studio's day (IST). */
const today = () =>
	new Date().toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'Asia/Kolkata' }).replace(',', '');

/** Meera asks the first colleague the picker lists; returns who. */
async function ask(page: Page, look = 'The logo size, and the last second'): Promise<Colleague> {
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as (Colleague & { on_project: boolean })[];
	// Somebody on the project: a checker from outside loses the room with the request (the guest spec covers that).
	const who = list.find((c) => c.on_project) ?? list[0];
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await dialog.locator(`[data-person="${who.user_id}"]`).click();
	await expect(dialog.getByTestId('qc-submit')).toHaveText(`Send to ${first(who.name)}`);
	await dialog.getByLabel('What to look at, if you like').fill(look);
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${who.name}`)).toBeVisible();
	return who;
}

test('ask_then_the_checker_comments_needs_work_and_new_files_start_the_check_over', async ({ page, browser }) => {
	await openRoom(page);
	await expect(page.getByTestId('review-actions').getByText('Not checked yet')).toBeVisible();
	// One main button: Send for QC, with Share beside it, quiet.
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet):not(.icon)')).toHaveCount(1);
	const who = await ask(page);
	await expect(page.getByTestId('review-actions').getByText(new RegExp(`With ${first(who.name)} for QC since [0-9:]{5}`))).toBeVisible();
	// The room read the version again by itself: Withdraw is there, the old main button is gone.
	await expect(page.getByTestId('withdraw-qc')).toBeVisible();
	await expect(page.getByTestId('ask-qc')).toHaveCount(0);
	await expect(page.getByTestId('review-actions')).toContainText('You get a message when it is checked.');

	const check = await windowOf(browser, fx.emails[who.name]);
	await openRoom(check.page);
	await expect(check.page.getByText('studio only: the client never sees it')).toBeVisible();
	await expect(check.page.getByTestId('qc-look')).toHaveText('Look at: The logo size, and the last second');
	await check.page.screenshot({ path: 'test-results/shots/qc-room-1440.png' });
	await check.page.setViewportSize({ width: 390, height: 844 });
	await check.page.screenshot({ path: 'test-results/shots/qc-room-390.png' });
	await check.page.setViewportSize({ width: 1280, height: 720 });
	// "Needs work" with nothing written says in words what is missing, and answers nothing.
	await check.page.getByTestId('qc-needs').click();
	await expect(check.page.getByText('Write what needs work first, then press Needs work.')).toBeVisible();
	await check.page.getByTestId('qc-text').fill('The logo is too small in the last second');
	await check.page.getByTestId('qc-needs').click();
	await expect(check.page.getByText(/has been told/)).toBeVisible();
	await check.ctx.close();

	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('review-actions').getByText(`Needs work, says ${first(who.name)}`)).toBeVisible();
	await expect(page.getByTestId('ask-qc')).toHaveCount(0);
	// My work lists it, and leads back to the room.
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('work-draft')).toContainText(`Needs work, says ${first(who.name)}`);
	await page.getByTestId('draft-open').click();
	await expect(page).toHaveURL(new RegExp(`/versions/${draft}`));
	// New files end a "needs work" too: the draft is not checked yet, and Meera asks again.
	const more = await page.request.post('/api/test/media-fixture', {
		data: { project_id: fx.project, version_id: draft, fixture: 'image', slot_name: 'Still 08' }
	});
	expect(more.ok()).toBeTruthy();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('review-actions').getByText('Not checked yet')).toBeVisible();
	await page.getByTestId('ask-qc').click();
	await expect(page.getByRole('dialog', { name: 'Send for QC' })).toBeVisible();
});

test('passed_reads_qc_passed_by_the_checker_with_the_day', async ({ page, browser }) => {
	await openRoom(page);
	const who = await ask(page);
	const check = await windowOf(browser, fx.emails[who.name]);
	await openRoom(check.page);
	await check.page.getByTestId('qc-pass').click();
	await expect(check.page.getByText(/has been told/)).toBeVisible();
	await check.ctx.close();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('review-actions').getByText(`QC passed by ${first(who.name)}, ${today()}`)).toBeVisible();
});

test('a_comment_typed_by_the_checker_is_kept_when_the_request_is_taken_back_and_the_box_says_why', async ({ page, browser }) => {
	await openRoom(page);
	// Somebody on the project keeps the room open when the request is taken back (a guest from outside
	// loses it: the next test).
	const who = await ask(page);
	const check = await windowOf(browser, fx.emails[who.name]);
	await openRoom(check.page);
	await check.page.getByTestId('qc-text').fill('Half a sentence about the logo');
	// The asker takes it back while the checker types.
	await page.getByTestId('withdraw-qc').click();
	await expect(page.getByTestId('review-actions').getByText('Not checked yet')).toBeVisible();
	await expect(check.page.getByTestId('qc-ended')).toContainText('withdrawn', { timeout: 30_000 });
	await expect(check.page.getByTestId('qc-text')).toHaveValue('Half a sentence about the logo');
	// The words survive a reload, and the room's own bar is back beside them; without words the box goes.
	await check.page.reload();
	await check.page.locator('html[data-hydrated]').waitFor();
	await expect(check.page.getByTestId('qc-text')).toHaveValue('Half a sentence about the logo');
	await expect(check.page.getByTestId('review-actions')).toBeVisible();
	await check.page.getByTestId('qc-text').fill('');
	await expect(check.page.getByTestId('qc-bar')).toHaveCount(0);
	await check.ctx.close();
});

test('a_full_time_artist_from_outside_the_project_opens_the_room_from_my_work_comments_and_answers', async ({ page, browser }) => {
	await openRoom(page);
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as (Colleague & {
		on_project: boolean;
		freelancer: boolean;
	})[];
	const guest = list.find((c) => !c.on_project && !c.freelancer);
	expect(guest, 'a full-time artist outside the project is in the list').toBeTruthy();
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await dialog.locator(`[data-person="${guest!.user_id}"]`).click();
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${guest!.name}`)).toBeVisible();

	const check = await windowOf(browser, fx.emails[guest!.name]);
	await check.page.goto('/my-work');
	await check.page.locator('html[data-hydrated]').waitFor();
	await check.page.getByTestId('check-open').click();
	await expect(check.page).toHaveURL(new RegExp(`/projects/${fx.project}/versions/${draft}`));
	await expect(check.page.getByText('studio only: the client never sees it')).toBeVisible();
	// Comment, then answer: the access ends with the answer, so the page goes back to My work.
	await check.page.getByTestId('qc-text').fill('The edge of the logo is soft');
	await check.page.getByTestId('qc-add').click();
	await expect(check.page.getByTestId('qc-text')).toHaveValue('');
	await check.page.getByTestId('qc-needs').click();
	await expect(check.page).toHaveURL(/\/my-work/);
	await expect(check.page.getByTestId('work-check')).toHaveCount(0);
	expect((await check.page.request.get(`/api/projects/${fx.project}`)).status()).toBe(404);
	await check.ctx.close();
});

test('a_guest_checker_whose_request_ends_while_typing_keeps_the_words_on_a_page_that_says_so', async ({ page, browser }) => {
	await openRoom(page);
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as (Colleague & {
		on_project: boolean;
		freelancer: boolean;
	})[];
	const guest = list.find((c) => !c.on_project && !c.freelancer)!;
	expect(guest).toBeTruthy();
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await dialog.locator(`[data-person="${guest.user_id}"]`).click();
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${guest.name}`)).toBeVisible();

	const check = await windowOf(browser, fx.emails[guest.name]);
	await openRoom(check.page);
	await check.page.getByTestId('qc-text').fill('The edge of the logo is soft');
	// The asker takes it back: the guest's access ends, the room's next read answers 404.
	await page.getByTestId('withdraw-qc').click();
	await expect(check.page.getByTestId('qc-gone')).toHaveText('This check ended. Your text is still here, copy it if you need it.', { timeout: 30_000 });
	await expect(check.page.getByTestId('qc-kept')).toHaveValue('The edge of the logo is soft');
	await expect(check.page.getByTestId('qc-copy')).toBeVisible();
	await expect(check.page.getByTestId('qc-send-off')).toHaveCount(0);
	await check.page.getByTestId('qc-to-work').click();
	await expect(check.page).toHaveURL(/\/my-work/);
	await check.ctx.close();
});

test('the_words_of_a_checker_stay_when_somebody_else_is_asked_also_after_a_reload', async ({ page, browser }) => {
	await openRoom(page);
	const who = await ask(page);
	const check = await windowOf(browser, fx.emails[who.name]);
	await openRoom(check.page);
	await check.page.getByTestId('qc-text').fill('Half a sentence about the logo');
	// Meera withdraws and asks a colleague instead.
	await page.getByTestId('withdraw-qc').click();
	await expect(page.getByTestId('ask-qc')).toBeVisible();
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as Colleague[];
	const other = list.find((c) => c.user_id !== who.user_id)!;
	const asked = await page.request.post(`/api/projects/${fx.project}/versions/${draft}/qc`, { data: { checker: other.user_id } });
	expect(asked.ok(), await asked.text()).toBeTruthy();
	for (const again of [false, true]) {
		if (again) await check.page.reload();
		await check.page.locator('html[data-hydrated]').waitFor();
		await expect(check.page.getByTestId('qc-ended')).toHaveText('This check ended. What you wrote is kept below.', { timeout: 30_000 });
		await expect(check.page.getByTestId('review-actions')).toContainText(`With ${first(other.name)} for QC`, { timeout: 30_000 });
		await expect(check.page.getByTestId('qc-text')).toHaveValue('Half a sentence about the logo');
		await expect(check.page.getByTestId('qc-pass')).toHaveCount(0);
	}
	await check.ctx.close();
});

test('on_a_phone_the_asks_keep_their_height_when_the_check_box_opens', async ({ page, browser }) => {
	await openRoom(page);
	const who = await ask(page);
	const check = await windowOf(browser, fx.emails[who.name]);
	await check.page.setViewportSize({ width: 390, height: 844 });
	await openRoom(check.page);
	const asks = check.page.getByTestId('addresses-picker').locator('li');
	await expect(asks.first()).toBeVisible();
	const count = await asks.count();
	expect(count).toBeGreaterThan(0);
	const heights = () => asks.evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().height)));
	const atRest = await heights();
	// Round 5, 7.1: the box opens, then Needs work with nothing written adds its line.
	const bar = check.page.getByTestId('qc-actions');
	const under = async (l: import('@playwright/test').Locator) => {
		const [a, b] = [(await l.boundingBox())!, (await bar.boundingBox())!];
		return a.y + a.height - b.y;
	};
	await check.page.getByTestId('qc-write').click();
	await expect(check.page.getByTestId('qc-text')).toBeFocused();
	// The box and its button come up above the fixed bar.
	await expect.poll(() => under(check.page.getByTestId('qc-add'))).toBeLessThanOrEqual(0);
	await check.page.getByTestId('qc-needs').click();
	// By its place, not its words (round 6, tc 14).
	const why = check.page.getByTestId('qc-bar').getByTestId('form-message');
	await expect(why).toContainText('Needs work');
	// So does the line saying what is missing.
	await expect.poll(() => under(why)).toBeLessThanOrEqual(0);
	// Every ask keeps its height, and the list is not clipped inside a smaller box of its own: the
	// column scrolls as a whole.
	// Within a pixel: rounding differs between device scales (round 6, tc 14).
	const now = await heights();
	expect(now).toHaveLength(atRest.length);
	now.forEach((h, i) => expect(Math.abs(h - atRest[i])).toBeLessThanOrEqual(1));
	const clipped = await check.page.locator('[data-comments-scroll]').evaluate((el) => el.scrollHeight - el.clientHeight);
	expect(clipped).toBeLessThanOrEqual(1);
	for (let i = 0; i < count; i++) {
		await asks.nth(i).scrollIntoViewIfNeeded();
		await expect(asks.nth(i)).toBeInViewport({ ratio: 1 });
	}
	// The fixed bar holds only Pass and Needs work.
	await expect(bar.getByRole('button')).toHaveCount(2);
	await expect(bar.getByRole('button', { name: 'Pass' })).toBeVisible();
	await expect(bar.getByRole('button', { name: 'Needs work' })).toBeVisible();
	await check.ctx.close();
});

test('a_checker_sees_their_open_check_in_now', async ({ page, browser }) => {
	await openRoom(page);
	const who = await ask(page);
	const check = await windowOf(browser, fx.emails[who.name]);
	await check.page.goto(`/projects/${fx.project}`);
	await check.page.locator('html[data-hydrated]').waitFor();
	// Round 5, 7.5: the row names the milestone and the draft, and leads to the room.
	const row = check.page.getByTestId('now-check');
	await expect(row).toHaveCount(1);
	await expect(row.getByRole('link', { name: /^Check .+, Draft \d+$/ }).first()).toHaveAttribute('href', new RegExp(`/versions/${draft}`));
	await expect(check.page.getByTestId('now')).not.toContainText('Nothing for you');
	await row.getByTestId('now-check-open').click();
	await expect(check.page).toHaveURL(new RegExp(`/versions/${draft}`));
	await check.page.locator('html[data-hydrated]').waitFor();
	await check.page.getByTestId('qc-pass').click();
	await expect(check.page.getByText(/has been told/)).toBeVisible();
	await check.page.goto(`/projects/${fx.project}`);
	await check.page.locator('html[data-hydrated]').waitFor();
	await expect(check.page.getByTestId('now-check')).toHaveCount(0);
	await check.ctx.close();
});
