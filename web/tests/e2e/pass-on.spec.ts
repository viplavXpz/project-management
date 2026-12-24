import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { wakingHours } from './review-helpers';
import { API, WEB } from './stack';

// The team runs itself, Task 5: Pass on. The fixture gives Meera two fixes on "Hero review"
// (comments #4 and #5). Lena is the Lead. Emails come from the fixture.
test.use({ baseURL: WEB });

interface Fixture {
	artist_email: string;
	project: string;
	emails: Record<string, string>;
	fix: { comment: string; version: string; file: string };
	second: string;
}
interface Colleague {
	user_id: string;
	name: string;
	on_project: boolean;
}
let fx: Fixture;
const LEAD = 'lena@xperie.nz';

test.beforeEach(async ({ request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	expect((await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } })).ok()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true, second_fix: true } });
	expect(mine.ok(), await mine.text()).toBeTruthy();
	fx = await mine.json();
});

async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

/** What the page sends from now on to an address matching `path`, other than GETs: a press that
 *  only says what is missing must send nothing (round-2, "tests changed" table). */
function writesTo(page: Page, path: RegExp): string[] {
	const seen: string[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && path.test(new URL(r.url()).pathname)) seen.push(`${r.method()} ${r.url()}`);
	});
	return seen;
}
async function openMyWork(page: Page, email = fx.artist_email) {
	await signInAs(page, email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
}
// The people work can go to, without Meera (who holds it in these tests).
const colleagues = async (page: Page) =>
	((await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=hand_over`)).json()) as Colleague[]).filter(
		(c) => !c.name.startsWith('Meera')
	);
const fixCard = (page: Page, id = fx.fix.comment) => page.locator(`[data-work-fix="${id}"]`);
const first = (name: string) => name.split(' ')[0];
/** "Pass on…" waits in the fix row's "⋯" menu. */
async function openPassOn(page: Page, id = fx.fix.comment) {
	await fixCard(page, id).getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: /^Pass on/ }).click();
}
const roomUrl = () =>
	`/projects/${fx.project}/versions/${fx.fix.version}?item=${fx.fix.file}&comment=${fx.fix.comment}`;

/** A second window, signed in as `email`. */
async function windowOf(browser: Browser, email: string) {
	const ctx = await browser.newContext({ baseURL: WEB });
	const page = await ctx.newPage();
	await signInAs(page, email);
	return { ctx, page };
}
/** Gives a comment to somebody else, as the Lead does in another window. */
async function reassign(browser: Browser, to: string, comment = fx.fix.comment) {
	const { ctx, page } = await windowOf(browser, LEAD);
	const res = await page.request.put(`/api/projects/${fx.project}/comments/${comment}/assignee`, { data: { user_id: to } });
	expect(res.ok(), `${res.status()} ${await res.text()}`).toBeTruthy();
	await ctx.close();
}

test('pass_one_with_a_reason_then_the_new_holder_sees_who_and_why_and_undo_takes_it_back', async ({ page, browser }) => {
	await openMyWork(page);
	const who = (await colleagues(page))[0];
	await openPassOn(page);
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await expect(dialog.getByText('Suggested')).toBeVisible();
	// Pressed before anyone is chosen, it says so (UI audit 23 Dec, no. 76: one rule for main buttons)
	// and passes nothing on: the fix is still Meera's.
	const handOvers = writesTo(page, /\/hand-over$/);
	await dialog.getByTestId('pass-on-submit').click();
	await expect(dialog.getByTestId('form-message')).toContainText('Choose who to pass it on to.');
	expect(handOvers, 'nothing was sent').toEqual([]);
	const work = (await (await page.request.get('/api/me/work')).json()) as { groups: { fixes: { comment_id: string }[] }[] };
	expect(work.groups.flatMap((g) => g.fixes.map((x) => x.comment_id))).toContain(fx.fix.comment);
	await dialog.locator(`[data-person="${who.user_id}"]`).click();
	await expect(dialog.getByTestId('pass-on-submit')).toBeEnabled();
	await expect(dialog.getByTestId('pass-on-submit')).toHaveText(`Pass on to ${first(who.name)}`);
	await dialog.getByLabel('Reason, if you like').fill('Booked on Halden until Friday');
	await dialog.getByTestId('pass-on-submit').click();
	await expect(page.getByText(`1 comment passed on to ${who.name}`)).toBeVisible();
	await expect(fixCard(page)).toHaveCount(0);

	const holder = await windowOf(browser, fx.emails[who.name]);
	await holder.page.goto('/my-work');
	await holder.page.locator('html[data-hydrated]').waitFor();
	await expect(fixCard(holder.page).getByTestId('fix-handed-over')).toHaveText(
		/^From Meera: .Booked on Halden until Friday.$/
	);
	await holder.ctx.close();

	// Undo is the same call back to the first person; the toast stays long enough to press it.
	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(fixCard(page)).toBeVisible();
	await expect(fixCard(page).getByTestId('fix-handed-over')).toHaveCount(0);
});

test('pass_all_on_gives_both_comments_of_the_milestone', async ({ page }) => {
	await openMyWork(page);
	await expect(page.getByTestId('pass-all')).toBeVisible();
	await page.getByTestId('pass-all').click();
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await dialog.locator('[data-person]').first().click();
	await dialog.getByTestId('pass-on-submit').click();
	await expect(page.getByText(/^2 comments passed on to /)).toBeVisible();
	await expect(page.locator('[data-work-fix]')).toHaveCount(0);
});

test('the_straight_to_you_line_is_only_said_when_the_portal_gave_it_to_the_one_who_made_the_film', async ({ page }) => {
	// The fixture's comments were given by the Lead: plain.
	await openMyWork(page);
	await expect(page.getByTestId('fix-straight')).toHaveCount(0);
});

test('keyboard_only_and_axe_at_390_and_1440_for_the_page_the_dialog_and_the_room_card', async ({ page }) => {
	await openMyWork(page);
	for (const size of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
		await page.setViewportSize(size);
		await page.goto('/my-work');
		await page.locator('html[data-hydrated]').waitFor();
		// "Pass on…" is in the row's "⋯" menu: reached and opened by keyboard alone.
		await fixCard(page).getByRole('button', { name: /^More for/ }).focus();
		await page.keyboard.press('Enter');
		await expect(page.getByRole('menuitem', { name: /^Pass on/ })).toBeVisible();
		await page.keyboard.press('Enter');
		const dialog = page.getByRole('dialog', { name: 'Pass on' });
		await expect(dialog).toBeVisible();
		await dialog.locator('[data-person]').first().focus();
		await page.keyboard.press('Space');
		await expect(dialog.locator('[data-person][aria-pressed="true"]')).toHaveCount(1);
		// The whole dialog fits the width and nothing needs a sideways scroll.
		expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
		const axe = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
		expect(axe.violations).toEqual([]);
		await page.keyboard.press('Escape');
		await expect(dialog).toHaveCount(0);

		// The review room card, the same dialog.
		await page.goto(roomUrl());
		await page.locator('html[data-hydrated]').waitFor();
		const card = page.getByTestId('studio-card-actions').filter({ has: page.getByTestId('pass-on') }).first();
		await card.getByTestId('pass-on').focus();
		await page.keyboard.press('Enter');
		await expect(dialog).toBeVisible();
		expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
		const axe2 = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
		expect(axe2.violations).toEqual([]);
		await page.keyboard.press('Escape');
	}
});

test('a_refusal_keeps_the_dialog_the_reason_and_says_so_when_somebody_else_took_it_first', async ({ page, browser }) => {
	await openMyWork(page);
	const people = await colleagues(page);
	await openPassOn(page);
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await dialog.locator(`[data-person="${people[0].user_id}"]`).click();
	await dialog.getByLabel('Reason, if you like').fill('Kept');
	// The Lead gives it to a different colleague in the meantime.
	await reassign(browser, people[1].user_id);
	await dialog.getByTestId('pass-on-submit').click();
	await expect(dialog.getByText('Someone else has this now. Nothing was changed.')).toBeVisible();
	await expect(dialog.getByLabel('Reason, if you like')).toHaveValue('Kept');
});

test('the_room_card_says_who_has_it_now_keeps_the_typed_text_and_the_open_dialog', async ({ page, browser }) => {
	await signInAs(page, fx.artist_email);
	await page.goto(roomUrl());
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.getByTestId('studio-card-actions').filter({ has: page.getByTestId('pass-on') }).first();
	await expect(card.getByTestId('pass-on')).toBeVisible();
	await card.getByRole('button', { name: /Work on/ }).click();
	await page.getByRole('menuitem', { name: /Not changing/ }).click();
	await card.getByLabel(/Why isn't this changing/).fill('Brand rule says so');
	// A pass-on dialog left open at the same time must survive the move too.
	await card.getByTestId('pass-on').click();
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await dialog.getByLabel('Reason, if you like').fill('Typed for the pass');
	const people = await colleagues(page);
	const to = people.find((c) => c.on_project) ?? people[0];
	await reassign(browser, to.user_id);
	await expect(page.getByTestId('moved-away')).toHaveText(`${first(to.name)} has this now`);
	await expect(page.getByLabel(/Why isn't this changing/)).toHaveValue('Brand rule says so');
	await expect(dialog).toBeVisible();
	await expect(dialog.getByLabel('Reason, if you like')).toHaveValue('Typed for the pass');
});

test('the_lead_passes_on_from_the_room_with_undo_to_the_holder', async ({ page }) => {
	await signInAs(page, LEAD);
	await page.goto(roomUrl());
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.getByTestId('studio-card-actions').filter({ has: page.getByTestId('pass-on') }).first();
	await card.getByTestId('pass-on').click();
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	const people = await colleagues(page);
	await dialog.locator(`[data-person="${people[0].user_id}"]`).click();
	await dialog.getByLabel('Reason, if you like').fill('Meera is out');
	await dialog.getByTestId('pass-on-submit').click();
	await expect(page.getByText(/^1 comment passed on to /)).toBeVisible();
	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(card.getByTestId('assignee-line')).toContainText('Meera');
	// "Nobody" stays reachable in the Lead's own picker.
	await card.getByTestId('assign').click();
	await card.getByRole('button', { name: 'Show options' }).click();
	await expect(page.getByRole('option', { name: /Nobody/ })).toBeVisible();
});

test('the_lead_hears_it_quietly_and_has_nothing_under_needs_you', async ({ page, browser }) => {
	// Meera passes it on, with a reason; Lena reads the note and has no row for it.
	await openMyWork(page);
	const who = (await colleagues(page))[0];
	await openPassOn(page);
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await dialog.locator(`[data-person="${who.user_id}"]`).click();
	await dialog.getByLabel('Reason, if you like').fill('Booked on Halden until Friday');
	await dialog.getByTestId('pass-on-submit').click();
	await expect(fixCard(page)).toHaveCount(0);
	// The notice waits 30 seconds; the drain runs the engine at a later time.
	const drained = await page.request.post(`${API}/api/test/notify/drain`, {
		data: { now: wakingHours() }
	});
	expect(drained.ok(), await drained.text()).toBeTruthy();

	const lead = await windowOf(browser, LEAD);
	await lead.page.goto('/');
	await lead.page.locator('html[data-hydrated]').waitFor();
	await expect(lead.page.getByRole('heading', { level: 1 })).toBeVisible();
	await expect(lead.page.getByText('Make the cap darker')).toHaveCount(0);
	await lead.page.goto('/notifications');
	await lead.page.locator('html[data-hydrated]').waitFor();
	await expect(async () => {
		await lead.page.reload();
		await expect(lead.page.getByText(new RegExp(`1 comment on .+ went to ${who.name}`))).toBeVisible();
	}).toPass({ timeout: 30_000 });
	await expect(lead.page.getByText('Booked on Halden until Friday')).toBeVisible();
	await lead.ctx.close();
});

// The note after an automatic assignment ("N changes from the client. They went to ..."): the
// client's send gives the comments to the artist who uploaded the file; the Lead gets one quiet
// line in the app and nothing under "Needs you". Built from the review fixture, whose files are
// uploaded by the first artist here.
test('the_lead_hears_quietly_when_feedback_assigned_itself', async ({ page, browser }) => {
	const res = await page.request.post(`${API}/api/test/review-fixture`, {
		data: { kind: 'image', state: 'sent', uploaded_by_artist: true }
	});
	expect(res.ok(), await res.text()).toBeTruthy();
	const f = (await res.json()) as { lead: { email: string }; artists: { email: string }[] };
	const drained = await page.request.post(`${API}/api/test/notify/drain`, {
		data: { now: wakingHours() }
	});
	expect(drained.ok(), await drained.text()).toBeTruthy();

	const lead = await windowOf(browser, f.lead.email);
	await lead.page.goto('/notifications');
	await lead.page.locator('html[data-hydrated]').waitFor();
	await expect(async () => {
		await lead.page.reload();
		await expect(lead.page.getByText(/They went to Artist 1 /)).toBeVisible();
	}).toPass({ timeout: 30_000 });
	await lead.page.goto('/');
	await lead.page.locator('html[data-hydrated]').waitFor();
	await expect(lead.page.getByTestId('needs-you')).not.toContainText('Make the cap darker');
	await lead.ctx.close();
});
