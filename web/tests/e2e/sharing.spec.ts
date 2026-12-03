import { expect, test, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// The team runs itself, Task 9: sharing, following mock-qc-sharing.html (screens 1, 3, 4 and 5).
// Meera, the fixture's artist, makes a draft on "Hero review". Each test makes its own draft; a share waits
// 300 seconds unless a test runs the waiting shares (`/api/test/run-shares`). Needs the fixture's media (a ready file), not the player.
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
}
let fx: Fixture;
let draft: string;
const LEAD = 'lena@xperie.nz';

test.beforeEach(async ({ page, request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	expect((await request.post(`${API}/api/test/share-hold`, { data: { seconds: 300 } })).ok()).toBeTruthy();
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

/** Meera asks the first colleague; the checker (another window) passes it. */
async function passed(page: Page, browser: Browser): Promise<Colleague> {
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as Colleague[];
	const who = list[0];
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await dialog.locator(`[data-person="${who.user_id}"]`).click();
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${who.name}`)).toBeVisible();
	const check = await windowOf(browser, fx.emails[who.name]);
	await openRoom(check.page);
	await check.page.getByTestId('qc-pass').click();
	await expect(check.page.getByText(/has been told/)).toBeVisible();
	await check.ctx.close();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	return who;
}
async function setSharing(page: Page, share_by: 'artist' | 'lead', qc_required: boolean) {
	await signInAs(page, LEAD);
	const res = await page.request.put(`/api/projects/${fx.project}/sharing`, { data: { share_by, qc_required } });
	expect(res.status()).toBe(204);
	await signInAs(page, fx.artist_email);
}
const visibility = async (page: Page) =>
	((await (await page.request.get(`/api/projects/${fx.project}/versions/${draft}`)).json()) as { visibility: string }).visibility;

test('share_after_qc_says_who_passed_waits_and_undo_leaves_the_client_with_nothing', async ({ page, browser }) => {
	await openRoom(page);
	const who = await passed(page, browser);
	await expect(page.getByText(`QC passed by ${first(who.name)}, ${today()}`)).toBeVisible();
	// One main button: Share with client.
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet)')).toHaveCount(1);
	await page.getByTestId('share').click();
	const dialog = page.getByRole('dialog', { name: /^Share .* with .*\?$/ });
	await expect(dialog.getByTestId('share-what')).toContainText(`QC passed by ${first(who.name)}.`);
	await expect(dialog.getByTestId('share-wait')).toContainText('The message goes out in 5 minutes. Until then you can undo this');
	await expect(dialog.getByTestId('share-reason')).toHaveCount(0);
	await dialog.getByTestId('share-confirm').click();
	await expect(page.getByText(/Shared\. The message goes out in/)).toBeVisible();
	await expect(page.getByTestId('review-actions')).toContainText(/goes out in [45] minutes/);
	expect(await visibility(page)).toBe('internal');

	// The countdown comes from the server's time: it is still there after a reload.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('review-actions')).toContainText(/goes out in [45] minutes/);
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet)')).toHaveCount(0);

	await page.getByTestId('undo-share').click();
	await expect(page.getByText('Not shared. The client saw nothing.')).toBeVisible();
	await expect(page.getByTestId('share')).toBeVisible();
	expect(await visibility(page)).toBe('internal');
});

test('after_the_time_it_is_shared_and_undo_is_refused_in_words', async ({ page, browser }) => {
	await openRoom(page);
	await passed(page, browser);
	await page.getByTestId('share').click();
	await page.getByTestId('share-confirm').click();
	await expect(page.getByTestId('review-actions')).toContainText(/goes out in/);
	// Another window undoes nothing: the time is over.
	expect((await page.request.post(`${API}/api/test/run-shares`)).ok()).toBeTruthy();
	await expect(page.getByTestId('review-actions')).toContainText('It went to the client.', { timeout: 30_000 });
	expect(await visibility(page)).toBe('shared');
	const late = await page.request.delete(`/api/projects/${fx.project}/versions/${draft}/share`);
	expect(late.status()).toBe(422);
});

test('where_qc_is_required_an_artist_cannot_share_and_the_lead_shares_without_it_with_a_reason', async ({ page }) => {
	await setSharing(page, 'artist', true);
	await openRoom(page);
	await expect(page.getByTestId('share')).toHaveCount(0);
	await expect(page.getByText('This project needs QC before sharing.')).toBeVisible();

	await signInAs(page, LEAD);
	await openRoom(page);
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet)')).toHaveCount(1);
	await page.getByTestId('share-without-qc').click();
	const dialog = page.getByRole('dialog', { name: /^Share .* with .*\?$/ });
	await expect(dialog.getByTestId('share-what')).toContainText('Nobody has passed QC on it.');
	await dialog.getByTestId('share-confirm').click();
	await expect(dialog.getByText('Write a short reason.')).toBeVisible();
	await dialog.getByTestId('share-reason').fill('The client call is at noon');
	await dialog.getByTestId('share-confirm').click();
	await expect(page.getByText(/Shared\. The message goes out in/)).toBeVisible();
	await page.getByTestId('undo-share').click();
	await expect(page.getByText('Not shared. The client saw nothing.')).toBeVisible();
});

test('needs_work_offers_share_anyway_where_qc_is_optional', async ({ page, browser }) => {
	await openRoom(page);
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as Colleague[];
	const who = list[0];
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await dialog.locator(`[data-person="${who.user_id}"]`).click();
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${who.name}`)).toBeVisible();
	const check = await windowOf(browser, fx.emails[who.name]);
	await openRoom(check.page);
	await check.page.getByTestId('qc-text').fill('Too dark in the last second');
	await check.page.getByTestId('qc-needs').click();
	await expect(check.page.getByText(/has been told/)).toBeVisible();
	await check.ctx.close();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('share').click();
	await expect(page.getByTestId('share-confirm')).toHaveText('Share anyway');
});

test('both_settings_are_chosen_in_the_project_menu_and_kept', async ({ page }) => {
	await signInAs(page, LEAD);
	await page.goto(`/projects/${fx.project}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: /^More/ }).first().click();
	await page.getByRole('menuitem', { name: 'Sharing and QC' }).click();
	await page.getByTestId('share-by-lead').check();
	await expect(page.getByText('Saved')).toBeVisible();
	await page.getByTestId('qc-needed').check();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	const p = (await (await page.request.get(`/api/projects/${fx.project}`)).json()) as { share_by: string; qc_required: boolean };
	expect(p).toMatchObject({ share_by: 'lead', qc_required: true });
	// An artist can no longer share on this project.
	await signInAs(page, fx.artist_email);
	await openRoom(page);
	await expect(page.getByTestId('share')).toHaveCount(0);
});
