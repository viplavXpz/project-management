import AxeBuilder from '@axe-core/playwright';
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
	await expect(page.getByTestId('review-actions').getByText(`QC passed by ${first(who.name)}, ${today()}`)).toBeVisible();
	// One main button: Share with client.
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet):not(.icon)')).toHaveCount(1);
	await page.getByTestId('share').click();
	const dialog = page.getByRole('dialog', { name: 'Share with client' });
	await expect(dialog.getByTestId('share-what')).toContainText(`QC passed by ${first(who.name)}.`);
	await expect(dialog.getByTestId('share-what')).toContainText(/ becomes Version \d+ for /);
	await expect(dialog.getByTestId('share-deadline')).toContainText(/ has until \w{3} \d{1,2} \w{3}(?: \d{4})?, 18:00 IST to answer\./);
	await expect(dialog.getByTestId('share-wait')).toContainText('The message goes out in 5 minutes. Until then you can undo this');
	await expect(dialog.getByTestId('share-reason')).toHaveCount(0);
	await dialog.getByTestId('share-confirm').click();
	await expect(page.getByText(/Going to .* in [45] minutes\. You can undo until then\./).first()).toBeVisible();
	await expect(page.getByTestId('review-actions')).toContainText(/Going to .* in [45] minutes/);
	expect(await visibility(page)).toBe('internal');

	// The countdown comes from the server's time: it is still there after a reload.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('review-actions')).toContainText(/Going to .* in [45] minutes/);
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet):not(.icon)')).toHaveCount(0);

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
	await expect(page.getByTestId('review-actions')).toContainText(/Going to /);
	// Another window undoes nothing: the time is over.
	expect((await page.request.post(`${API}/api/test/run-shares`)).ok()).toBeTruthy();
	await expect(page.getByText('It went to the client.')).toBeVisible({ timeout: 30_000 });
	await expect(page.getByTestId('review-actions')).toContainText(/From here only the Lead Artist can take it back\./);
	expect(await visibility(page)).toBe('shared');
	const late = await page.request.delete(`/api/projects/${fx.project}/versions/${draft}/share`);
	expect(late.status()).toBe(422);
});

test('where_qc_is_required_an_artist_cannot_share_and_the_lead_shares_without_it_with_a_reason', async ({ page }) => {
	await setSharing(page, 'artist', true);
	await openRoom(page);
	await expect(page.getByTestId('share')).toHaveCount(0);
	await expect(page.getByTestId('review-actions').getByText('This project needs QC before sharing.')).toBeVisible();

	await signInAs(page, LEAD);
	await openRoom(page);
	await expect(page.locator('[data-testid="review-actions"] .btn:not(.quiet):not(.icon)')).toHaveCount(1);
	await page.getByTestId('share-without-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Share with client' });
	await expect(dialog.getByTestId('share-what')).toContainText('Nobody has passed QC on it.');
	await dialog.getByTestId('share-confirm').click();
	await expect(dialog.getByText('Write a short reason.')).toBeVisible();
	await dialog.getByTestId('share-reason').fill('The client call is at noon');
	await dialog.getByTestId('share-confirm').click();
	await expect(page.getByText(/Going to .* in [45] minutes\. You can undo until then\./).first()).toBeVisible();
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
	// New files are the main thing; sharing anyway stands quietly beside them.
	await expect(page.getByTestId('share')).toHaveText('Share anyway');
	await page.getByTestId('share').click();
	await expect(page.getByTestId('share-confirm')).toHaveText('Share anyway');
});

test('both_settings_are_chosen_in_the_projects_settings_and_kept', async ({ page }) => {
	await signInAs(page, LEAD);
	await page.goto(`/projects/${fx.project}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('project-settings').getByRole('button', { name: 'Change the settings' }).click();
	await expect(page.getByTestId('sharing-settings')).toBeVisible();
	await page.getByTestId('share-by-lead').check();
	await expect(page.getByTestId('toast').getByText('Saved', { exact: true })).toBeVisible();
	await page.getByTestId('qc-needed').check();
	// The lines above the fields say it at once.
	await expect(page.getByTestId('project-settings').locator('[data-setting="qc_required"]')).toContainText(/QC (needed|required|by a colleague)/i);
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	const p = (await (await page.request.get(`/api/projects/${fx.project}`)).json()) as { share_by: string; qc_required: boolean };
	expect(p).toMatchObject({ share_by: 'lead', qc_required: true });
	// An artist can no longer share on this project.
	await signInAs(page, fx.artist_email);
	await openRoom(page);
	await expect(page.getByTestId('share')).toHaveCount(0);
});

test('a_double_press_shares_once_and_a_refusal_keeps_the_reason', async ({ page }) => {
	await setSharing(page, 'artist', true);
	await signInAs(page, LEAD);
	await openRoom(page);
	await page.getByTestId('share-without-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Share with client' });
	await dialog.getByTestId('share-reason').fill('The client call is at noon');
	// Somebody else shares it first: the press is refused, the words stay.
	const other = await page.request.post(`/api/projects/${fx.project}/versions/${draft}/share`, { data: { reason: 'Same minute' } });
	expect(other.status()).toBe(200);
	await dialog.getByTestId('share-confirm').click();
	// The other share reaches the room behind the dialog (its data reads again): the dialog keeps all of it.
	await expect(page.getByTestId('review-actions')).toContainText(/Going to /);
	await expect(dialog).toBeVisible();
	await expect(dialog.getByTestId('share-reason')).toHaveValue('The client call is at noon');
	await expect(dialog.getByRole('alert').or(dialog.locator('[data-testid="form-message"]'))).toBeVisible();
	await page.keyboard.press('Escape');
	// Two quick presses make one share.
	await page.getByTestId('undo-share').click();
	await expect(page.getByText('Not shared. The client saw nothing.')).toBeVisible();
	await page.getByTestId('share-without-qc').click();
	await dialog.getByTestId('share-reason').fill('Twice');
	await dialog.getByTestId('share-confirm').dblclick();
	await expect(page.getByTestId('undo-share')).toBeVisible();
	const pending = ((await (await page.request.get(`/api/projects/${fx.project}/versions/${draft}`)).json()) as { share_pending?: object }).share_pending;
	expect(pending).toBeTruthy();
});

test('the_dialog_the_waiting_state_and_the_settings_hold_at_390_and_1440_and_pass_axe', async ({ page, browser }) => {
	await openRoom(page);
	await passed(page, browser);
	for (const size of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
		await page.setViewportSize(size);
		await page.reload();
		await page.locator('html[data-hydrated]').waitFor();
		await page.getByTestId('share').click();
		const dialog = page.getByRole('dialog', { name: 'Share with client' });
		await expect(dialog.getByTestId('share-deadline')).toBeVisible();
		expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
		expect((await new AxeBuilder({ page }).include('[role="dialog"]').analyze()).violations).toEqual([]);
		await page.screenshot({ path: `test-results/shots/dialog-${size.width}.png` });
		await dialog.getByTestId('share-confirm').click();
		await expect(page.getByTestId('undo-share')).toBeVisible();
		await page.screenshot({ path: `test-results/shots/waiting-${size.width}.png` });
		expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
		expect((await new AxeBuilder({ page }).include('[data-testid="review-actions"]').analyze()).violations).toEqual([]);
		await page.getByTestId('undo-share').click();
		await expect(page.getByText('Not shared. The client saw nothing.')).toBeVisible();
	}
	await signInAs(page, LEAD);
	await page.goto(`/projects/${fx.project}?open=sharing`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('sharing-settings')).toBeVisible();
	expect((await new AxeBuilder({ page }).include('[data-testid="sharing-settings"]').analyze()).violations).toEqual([]);
	await page.screenshot({ path: 'test-results/shots/settings-1440.png' });
	await page.setViewportSize({ width: 390, height: 844 });
	await page.screenshot({ path: 'test-results/shots/settings-390.png' });
});

/** Another draft of the same milestone, made over the API, with one ready file. */
async function secondDraft(page: Page): Promise<string> {
	const v = (await (await page.request.get(`/api/projects/${fx.project}/versions/${draft}`)).json()) as { milestone_id: string };
	const made = await page.request.post(`/api/projects/${fx.project}/versions`, { data: { milestone_id: v.milestone_id, kind: 'review' } });
	expect(made.status(), await made.text()).toBe(201);
	const id = ((await made.json()) as { id: string }).id;
	const file = await page.request.post('/api/test/media-fixture', {
		data: { project_id: fx.project, version_id: id, fixture: 'image', slot_name: 'Still 09' }
	});
	expect(file.ok(), await file.text()).toBeTruthy();
	return id;
}
const panelOf = (page: Page, name: string) => page.getByTestId('version-row').filter({ hasText: name });
async function openPanel(page: Page, name: string) {
	await panelOf(page, name).getByRole('button', { name: /^More/ }).click();
	await page.getByRole('menuitem', { name: 'Files and sharing' }).click();
	await expect(page.getByTestId('version-detail')).toBeVisible();
}

test('the_panel_of_another_version_says_nothing_about_a_share_that_still_waits', async ({ page }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await secondDraft(page);
	const shared = await page.request.post(`/api/projects/${fx.project}/versions/${draft}/share`);
	expect(shared.ok(), await shared.text()).toBeTruthy();
	await page.goto(`/projects/${fx.project}/versions?open=${draft}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('undo-share')).toBeVisible();
	for (const other of ['Draft 3', 'Version 1']) {
		await openPanel(page, other);
		await expect(page.getByTestId('version-detail')).toHaveAttribute('data-version', other.slice(-1));
		await expect(page.getByTestId('undo-share')).toHaveCount(0);
		await expect(page.getByTestId('share-ended')).toHaveCount(0);
	}
	// Back on the one that waits: only its countdown.
	await openPanel(page, 'Draft 2');
	await expect(page.getByTestId('share-wait')).toBeVisible();
	await expect(page.getByTestId('share-ended')).toHaveCount(0);
});

test('a_share_that_waits_leaves_a_running_upload_alone_and_new_files_start_the_next_draft', async ({ page }) => {
	// The upload never finishes by itself: the server does not answer its start.
	await page.route('**/api/projects/*/uploads', (route) => (route.request().method() === 'POST' ? undefined : route.continue()));
	await page.goto(`/projects/${fx.project}/versions`);
	await page.locator('html[data-hydrated]').waitFor();
	const section = page.getByTestId('milestone-versions').filter({ has: page.locator('h2', { hasText: 'Hero review' }) });
	await section.getByTestId('add-files-input').setInputFiles({ name: 'a.png', mimeType: 'image/png', buffer: Buffer.alloc(2048, 1) });
	await page.getByTestId('add-files-start').click();
	await expect(section.getByTestId('add-files-progress')).toContainText('Draft 2 is uploading');
	const shared = await page.request.post(`/api/projects/${fx.project}/versions/${draft}/share`);
	expect(shared.ok(), await shared.text()).toBeTruthy();
	await expect(panelOf(page, 'Draft 2')).toBeVisible();
	await expect(section.getByTestId('add-files-progress')).toContainText('Draft 2 is uploading');
	// Add files stays where it was; files chosen now start Draft 3, and the sheet says why.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(section.getByTestId('add-files')).toBeVisible();
	await section.getByTestId('add-files-input').setInputFiles({ name: 'b.png', mimeType: 'image/png', buffer: Buffer.alloc(2048, 1) });
	await expect(page.getByTestId('add-files-waiting')).toContainText('Draft 2 goes to the client in a few minutes');
	await expect(page.getByTestId('add-files-start')).toContainText('Draft 3');
});

test('replace_file_on_another_draft_still_works_while_a_share_waits', async ({ page }) => {
	// Draft 3 waits; Draft 2 is the one whose file is replaced.
	const third = await secondDraft(page);
	const shared = await page.request.post(`/api/projects/${fx.project}/versions/${third}/share`);
	expect(shared.ok(), await shared.text()).toBeTruthy();
	await page.goto(`/projects/${fx.project}/versions?open=${draft}`);
	await page.locator('html[data-hydrated]').waitFor();
	const chooser = page.waitForEvent('filechooser');
	await page.getByTestId('replace-file').first().click();
	await (await chooser).setFiles({ name: 'b.png', mimeType: 'image/png', buffer: Buffer.alloc(2048, 1) });
	await expect(page.getByTestId('add-files-sheet')).toContainText('Replaces Still 07');
	await expect(page.getByTestId('add-files-start')).toContainText('Draft 2');
});
