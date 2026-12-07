import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { pickOption } from './controls';

// Plan 5 S5: client fixes in My work. The fixture gives Meera one fix: comment #4 on the
// "Hero review" milestone, logged by the studio and recorded on a call yesterday.
test.use({ baseURL: WEB });

interface Fixture {
	artist_email: string;
	project: string;
	fix: { comment: string; version: string; file: string };
}
let fx: Fixture;

test.beforeEach(async ({ request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok(), 'the test seed must succeed').toBeTruthy();
	const sched = await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(sched.ok(), await sched.text()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true } });
	expect(mine.ok(), await mine.text()).toBeTruthy();
	fx = await mine.json();
});

async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

test('fix_card_reads_from_the_clients_call_and_names_no_client', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.locator(`[data-work-fix="${fx.fix.comment}"]`);
	await expect(card).toBeVisible();
	await expect(card).toContainText('Fix #4');
	await expect(card).toContainText('Make the cap darker');
	await expect(card.getByTestId('fix-source')).toHaveText(/^From the client's call, \d{1,2} [A-Z][a-z]{2}$/);
	await expect(card).not.toContainText('Riya');
	// It is in the block "From the client", first on the page.
	await expect(card.locator('xpath=ancestor::section[@data-work-fixes]')).toBeVisible();
	await expect(page.getByRole('heading', { level: 2 }).first()).toHaveText('1 comment from the client to fix');
	const axe = await new AxeBuilder({ page }).analyze();
	expect(axe.violations).toEqual([]);
});

test('fix_card_deep_link_opens_the_frame', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.locator(`[data-work-fix="${fx.fix.comment}"]`);
	// "Open frame" waits in the fix row's "⋯" menu.
	await card.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: 'Open frame' }).click();
	const want = `/projects/${fx.project}/versions/${fx.fix.version}?item=${fx.fix.file}&comment=${fx.fix.comment}`;
	await page.waitForURL((u) => u.pathname + u.search === want);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByText('Make the cap darker').first()).toBeVisible();
});

const MIB = 1024 * 1024;
const card = (page: Page, fx: Fixture) => page.locator(`[data-work-fix="${fx.fix.comment}"]`);
/** The status dropdown of the fix (a pill; its name says the state it shows). */
const strip = (page: Page, fx: Fixture) => card(page, fx).getByRole('combobox', { name: /^Status of Fix #4/ });
const setTo = async (page: Page, fx: Fixture, state: string) => {
	await strip(page, fx).click();
	await page.getByRole('option', { name: state, exact: true }).click();
};

async function openMyWork(page: Page, fx: Fixture) {
	await signInAs(page, fx.artist_email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
}

test('done_waits_for_the_next_version_folds_the_card_and_undo_takes_it_back', async ({ page }) => {
	await openMyWork(page, fx);
	await expect(strip(page, fx)).toHaveAccessibleName(/, Not started$/);
	await setTo(page, fx, 'Done');
	await expect(page.getByText('Marked done, waiting for the next version')).toBeVisible();
	await expect(card(page, fx).getByTestId('fix-done-hint')).toHaveText('Done, waiting for the next version');
	// It is one folded line now: no frame.
	await expect(card(page, fx).getByTestId('board-thumb')).toHaveCount(0);
	// The mark is the server's (S1), and it stays after a reload; the comment itself is not closed.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(strip(page, fx)).toHaveAccessibleName(/, Done$/);
	const fixes = (await (await page.request.get('/api/me/fixes')).json()) as { comment_id: string; done: boolean; status: string }[];
	const mine = fixes.find((f) => f.comment_id === fx.fix.comment);
	expect(mine?.done).toBe(true);
	expect(mine?.status).not.toBe('addressed');
	// Not done after all: one press.
	await setTo(page, fx, 'Not started');
	await expect(strip(page, fx)).toHaveAccessibleName(/, Not started$/);
	await expect(card(page, fx).getByTestId('fix-done-hint')).toHaveCount(0);
});

test('upload_sheet_ticks_only_what_is_done_and_the_button_names_its_result', async ({ page }, info) => {
	await openMyWork(page, fx);
	const group = page.locator('[data-fix-group]').first();
	const file = info.outputPath('cap_by_meera_v2.png');
	mkdirSync(dirname(file), { recursive: true });
	writeFileSync(file, Buffer.alloc(1024, 1));
	// Chooser first, no question before it.
	await group.getByTestId('add-files-input').setInputFiles(file);
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet).toBeVisible();
	await expect(sheet.getByRole('group', { name: 'Which comments does this fix?' })).toBeVisible();
	const tick = sheet.getByRole('checkbox', { name: /Make the cap darker/ });
	// Not marked Done: not ticked, and the button does not claim it.
	await expect(tick).not.toBeChecked();
	await expect(sheet.getByTestId('add-files-start')).toHaveText('Add Draft 2, 0 of 1 fixed');
	await sheet.getByTestId('tick-all').click();
	await expect(tick).toBeChecked();
	await expect(sheet.getByTestId('add-files-start')).toHaveText('Add Draft 2, 1 of 1 fixed');
	// One file and one item: it replaces it, and the item name is never the file's.
	await expect(sheet).toContainText('Make the cap darker');
	await pickOption(sheet.getByTestId('file-target'), 'A new item');
	await expect(sheet.getByTestId('item-name-input')).toHaveValue(/^Item \d+$/);
	await expect(sheet).not.toContainText('cap_by_meera_v2 as the name');
	const axe = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
	expect(axe.violations).toEqual([]);
	await sheet.getByRole('button', { name: 'Cancel' }).click();
	// Marked Done first: now it starts ticked.
	await setTo(page, fx, 'Done');
	await expect(card(page, fx).getByTestId('fix-done-hint')).toBeVisible();
	await group.getByTestId('add-files-input').setInputFiles(file);
	await expect(page.getByTestId('add-files-sheet').getByRole('checkbox', { name: /Make the cap darker/ })).toBeChecked();
	await expect(page.getByTestId('add-files-start')).toHaveText('Add Draft 2, 1 of 1 fixed');
});

// Final review S6: once a draft claims the fix it is with the lead: no longer work to fix.
test('a_fix_in_a_draft_says_so_and_is_not_counted', async ({ page }) => {
	await openMyWork(page, fx);
	await expect(page.locator('[data-work-fixes] h2')).toHaveText('1 comment from the client to fix');
	const before = (await page.getByTestId('add-files').first().boundingBox())!;
	const versions = (await (await page.request.get(`/api/projects/${fx.project}/versions`)).json()) as { id: string; number: number; milestone_id: string }[];
	const v1 = versions.find((v) => v.id === fx.fix.version)!;
	const headers = { origin: WEB };
	const made = await page.request.post(`/api/projects/${fx.project}/versions`, {
		data: { milestone_id: v1.milestone_id, kind: 'review', copy_items_from: v1.id },
		headers
	});
	expect(made.ok(), await made.text()).toBeTruthy();
	const draft = (await made.json()) as { id: string };
	const marked = await page.request.put(`/api/projects/${fx.project}/versions/${draft.id}/addresses/${fx.fix.comment}`, { headers });
	expect(marked.ok(), await marked.text()).toBeTruthy();
	// By itself (a live hint), or at the latest after a reload.
	await expect(card(page, fx).getByTestId('fix-in-draft')).toHaveText(/^In Draft 2, with /);
	await expect(page.locator('[data-work-fixes] h2')).toHaveText('Comments from clients, nothing left to fix');
	await expect(strip(page, fx)).toHaveCount(0);
	await expect(page.getByText('Not started').and(card(page, fx).getByText('Not started'))).toHaveCount(0);
	// The button stays where it was.
	const after = (await page.getByTestId('add-files').first().boundingBox())!;
	expect(Math.abs(after.x - before.x)).toBeLessThan(2);
	const axe = await new AxeBuilder({ page }).analyze();
	expect(axe.violations).toEqual([]);
});

test('upload_runs_in_the_background_makes_the_draft_and_ticks_the_fix', async ({ page }, info) => {
	test.skip(process.env.E2E_STORAGE !== 'garage', 'real uploads need the API on Garage');
	test.setTimeout(180_000);
	await openMyWork(page, fx);
	await setTo(page, fx, 'Done');
	await expect(card(page, fx).getByTestId('fix-done-hint')).toBeVisible();
	const file = info.outputPath('cap.mp4');
	mkdirSync(dirname(file), { recursive: true });
	const data = Buffer.alloc(3 * MIB, 3);
	data.write('\0\0\0\x18ftypisom', 0, 'latin1');
	writeFileSync(file, data);
	const group = page.locator('[data-fix-group]').first();
	await group.getByTestId('add-files-input').setInputFiles(file);
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet.getByTestId('add-files-start')).toHaveText('Add Draft 2, 1 of 1 fixed');
	await pickOption(sheet.getByTestId('file-target'), 'A new item');
	await sheet.getByTestId('add-files-start').click();
	// The sheet is gone at once; the card carries the progress and the file's own row.
	await expect(page.getByTestId('add-files-sheet')).toHaveCount(0);
	await expect(group.getByTestId('upload-row')).toBeVisible();
	await expect(group.getByTestId('upload-row')).toHaveAttribute('data-state', /uploading|completing|processing|ready|hashing|queued/);
	await expect(group.getByTestId('upload-row')).toHaveAttribute('data-state', /processing|ready/, { timeout: 120_000 });
	// The draft exists, holds the file under the neutral name, and addresses the Done comment.
	const versions = (await (await page.request.get(`/api/projects/${fx.project}/versions`)).json()) as { id: string; number: number; items: { slot_name: string }[] }[];
	const draft = versions.find((v) => v.number === 2);
	expect(draft, 'the draft').toBeTruthy();
	expect(draft!.items.map((i) => i.slot_name)).toContain('Item 1');
	const addresses = (await (await page.request.get(`/api/projects/${fx.project}/versions/${draft!.id}/addresses`)).json()) as {
		candidates: { comment_id: string; ticked: boolean }[];
	};
	expect(addresses.candidates.find((c) => c.comment_id === fx.fix.comment)?.ticked).toBe(true);
});
