import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// The team runs itself, Task 5: Pass on. The fixture gives Meera one fix (comment #4). Lena is the
// Lead. Who the colleagues are is read from the API, so no name is assumed.
test.use({ baseURL: WEB });

interface Fixture {
	artist_email: string;
	project: string;
	fix: { comment: string; version: string; file: string };
}
interface Colleague {
	user_id: string;
	name: string;
}
let fx: Fixture;

test.beforeEach(async ({ request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	expect((await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } })).ok()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true } });
	expect(mine.ok(), await mine.text()).toBeTruthy();
	fx = await mine.json();
});

async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}
async function openMyWork(page: Page) {
	await signInAs(page, fx.artist_email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
}
const colleagues = async (page: Page) =>
	(await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=hand_over`)).json()) as Colleague[];
const fixCard = (page: Page) => page.locator(`[data-work-fix="${fx.fix.comment}"]`);

test('pass_one_with_a_reason_then_undo_and_the_new_holder_sees_it', async ({ page, browser }) => {
	await openMyWork(page);
	const who = (await colleagues(page))[0];
	await fixCard(page).getByTestId('fix-pass-on').click();
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await expect(dialog.getByText('Suggested')).toBeVisible();
	await dialog.locator(`[data-person="${who.user_id}"]`).click();
	await expect(dialog.getByTestId('pass-on-submit')).toHaveText(`Pass on to ${who.name.split(' ')[0]}`);
	await dialog.getByLabel('Reason, if you like').fill('Booked on Halden until Friday');
	await dialog.getByTestId('pass-on-submit').click();
	await expect(page.getByText(`1 comment passed on to ${who.name.split(' ')[0]}`)).toBeVisible();
	await expect(fixCard(page)).toHaveCount(0);

	// The new holder has it, with who gave it and why.
	const other = await browser.newContext({ baseURL: WEB });
	const op = await other.newPage();
	// The seed's people sign in as first name @xperie.nz.
	const emailOf = `${who.name.split(' ')[0].toLowerCase()}@xperie.nz`;
	await signInAs(op, emailOf);
	await op.goto('/my-work');
	await op.locator('html[data-hydrated]').waitFor();
	await expect(op.locator(`[data-work-fix="${fx.fix.comment}"]`).getByTestId('fix-handed-over')).toHaveText(
		/^From Meera: .Booked on Halden until Friday.$/
	);
	await other.close();

	// Undo is the same call back to the first person.
	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(fixCard(page)).toBeVisible();
});

test('pass_all_on_from_a_group', async ({ page }) => {
	await openMyWork(page);
	const all = page.getByTestId('pass-all');
	test.skip((await all.count()) === 0, 'the fixture has one fix; Pass all on needs two');
	await all.click();
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await dialog.locator('[data-person]').first().click();
	await dialog.getByTestId('pass-on-submit').click();
	await expect(page.getByText(/comments passed on to/)).toBeVisible();
	await expect(page.locator('[data-work-fix]')).toHaveCount(0);
});

test('keyboard_only_and_axe_at_phone_and_desktop_widths', async ({ page }) => {
	await openMyWork(page);
	for (const size of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
		await page.setViewportSize(size);
		await fixCard(page).getByTestId('fix-pass-on').focus();
		await page.keyboard.press('Enter');
		const dialog = page.getByRole('dialog', { name: 'Pass on' });
		await expect(dialog).toBeVisible();
		await dialog.locator('[data-person]').first().focus();
		await page.keyboard.press('Space');
		await expect(dialog.locator('[data-person][aria-pressed="true"]')).toHaveCount(1);
		const axe = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
		expect(axe.violations).toEqual([]);
		await page.keyboard.press('Escape');
		await expect(dialog).toHaveCount(0);
	}
});

test('a_refusal_keeps_what_was_typed', async ({ page }) => {
	await openMyWork(page);
	await fixCard(page).getByTestId('fix-pass-on').click();
	const dialog = page.getByRole('dialog', { name: 'Pass on' });
	await dialog.locator('[data-person]').first().click();
	await dialog.getByLabel('Reason, if you like').fill('Kept');
	// Someone else takes it first: the answer is "Someone else has this now" and the text stays.
	const lead = await page.context().browser()!.newContext({ baseURL: WEB });
	const lp = await lead.newPage();
	await signInAs(lp, 'lena@xperie.nz');
	const others = await colleagues(lp);
	const res = await lp.request.put(`/api/projects/${fx.project}/comments/${fx.fix.comment}/assignee`, {
		data: { user_id: others[0].user_id }
	});
	expect(res.ok()).toBeTruthy();
	await dialog.getByTestId('pass-on-submit').click();
	await expect(dialog.getByText('Someone else has this now. Nothing was changed.')).toBeVisible();
	await expect(dialog.getByLabel('Reason, if you like')).toHaveValue('Kept');
	await lead.close();
});

test('the_review_room_card_offers_pass_on_and_says_who_has_it_now_keeping_typed_text', async ({ page, browser }) => {
	await signInAs(page, fx.artist_email);
	await page.goto(`/projects/${fx.project}/versions/${fx.fix.version}?item=${fx.fix.file}&comment=${fx.fix.comment}`);
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.locator('[data-testid="studio-card-actions"]').filter({ has: page.getByTestId('pass-on') }).first();
	await expect(card.getByTestId('pass-on')).toBeVisible();
	// Typed text in the card's reason box.
	await card.getByRole('button', { name: /Work on/ }).click();
	await page.getByRole('menuitem', { name: /Not changing/ }).click();
	await card.getByLabel(/Why isn't this changing/).fill('Brand rule says so');

	// The Lead gives it to someone else in another window.
	const lead = await browser.newContext({ baseURL: WEB });
	const lp = await lead.newPage();
	await signInAs(lp, 'lena@xperie.nz');
	const to = (await colleagues(lp))[0];
	const res = await lp.request.put(`/api/projects/${fx.project}/comments/${fx.fix.comment}/assignee`, {
		data: { user_id: to.user_id }
	});
	expect(res.ok()).toBeTruthy();
	await expect(card.getByTestId('moved-away')).toHaveText(`${to.name.split(' ')[0]} has this now`);
	await expect(card.getByLabel(/Why isn't this changing/)).toHaveValue('Brand rule says so');
	await lead.close();
});

test('the_lead_has_nothing_under_needs_you_for_work_that_went_to_an_artist', async ({ page }) => {
	await signInAs(page, 'lena@xperie.nz');
	await page.goto('/');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByText(/passed .* on .* to/)).toHaveCount(0);
	await expect(page.getByTestId('needs-you')).not.toContainText('Make the cap darker');
});
