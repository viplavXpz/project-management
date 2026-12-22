/**
 * Sales CRM lane F: imports. The sales lead brings in the 30-row sheet (made-up people), checks
 * the columns and the counts, starts it, watches it finish, decides the row that waits, undoes
 * the import and orders the lists with the keyboard. A rep cannot open the page. Written in
 * Wave 1, run in Wave 2 with the whole stack up (the import job runs in the API process).
 *
 * The test that opens a person's page (lane A's screen) is tagged `@integration`.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { pickOption } from './controls';
import { API, WEB } from './stack';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';

test.use({ baseURL: WEB });

const SHEET = fileURLToPath(new URL('../../../crates/api/tests/fixtures/sales/old_sheet_30.csv', import.meta.url));

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function open(page: Page, path = '/sales/imports') {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

/** Upload the sheet and get to the "check" step. */
async function check(page: Page) {
	await open(page);
	await page.getByTestId('import-file').setInputFiles(SHEET);
	await page.getByTestId('import-check').click();
	await expect(page.getByTestId('import-check-step')).toBeVisible();
	// A sheet has no market of its own: Start waits for one.
	await page.getByLabel('India', { exact: true }).check();
}

test('the lead uploads the sheet, checks the columns, starts, and watches it finish', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await check(page);

	// The old sheet's 23 columns are recognised by themselves, so the mapping is folded.
	await expect(page.getByTestId('mapping-summary')).toHaveText('All 23 columns recognised');
	await expect(page.getByTestId('mapping-table')).toBeHidden();
	await page.getByTestId('mapping-toggle').click();
	const selects = page.getByTestId('mapping-select');
	await expect(selects).toHaveCount(23);
	await expect(page.getByLabel('What column KDM Name holds')).toHaveText('Name');
	await expect(page.getByLabel('What column Contact No holds')).toHaveText('Phone');
	// The seed already has an Anita Rao at Brightleaf Appliances, with other details: her row
	// waits for the lead (Apollo de-duplication, 18 Dec), beside the row with a bad number.
	await expect(page.getByTestId('preview-counts')).toContainText(
		'25 new, 1 already here, 2 without a number, 2 to review'
	);
	await expect(page.getByTestId('preview-summary')).toContainText('1 same name at the same company');

	await page.getByTestId('import-list-name').fill('Autumn sheet');
	await page.getByTestId('import-start').click();

	// The progress page: it finishes, with its counts, and lists who was added.
	await expect(page).toHaveURL(/\/sales\/imports\/[0-9a-f-]{36}$/);
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
	await expect(page.getByTestId('import-results')).toContainText('25 added');
	await expect(page.getByTestId('import-results')).toContainText('2 left out for having no number');
	await expect(page.getByTestId('import-results')).toContainText('2 waiting for you');
	await expect(page.getByTestId('import-summary')).toContainText('1 row repeated someone earlier in this file');
	await expect(page.getByTestId('import-person').first()).toBeVisible();
	await expect(page.getByTestId('see-people')).toBeVisible();
});

test('mapping: a clash or a missing name stops Start, and says why', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await check(page);
	const start = page.getByTestId('import-start');
	await expect(start).not.toHaveAttribute('aria-disabled', 'true');
	// Every column was recognised, so the mapping starts folded: open it to change one.
	await page.getByTestId('mapping-toggle').click();

	// Two columns holding the phone: an error under both, Start waits.
	await pickOption(page.getByLabel('What column Call Date holds'), 'Phone');
	await expect(page.getByText('Another column is also set as phone.')).toHaveCount(2);
	await expect(start).toHaveAttribute('aria-disabled', 'true');
	await pickOption(page.getByLabel('What column Call Date holds'), 'Leave out');
	await expect(start).not.toHaveAttribute('aria-disabled', 'true');

	// No name column: Start waits and the screen says which column is missing.
	await pickOption(page.getByLabel('What column KDM Name holds'), 'Leave out');
	await expect(page.getByText('Choose the column that holds the name.')).toBeVisible();
	await expect(start).toHaveAttribute('aria-disabled', 'true');
});

test('a row that waits is decided, and the queue empties', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await check(page);
	await page.getByTestId('import-start').click();
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });

	const queue = page.getByTestId('review-queue');
	await expect(queue).toContainText('2 rows need a decision');
	// The seed's Anita Rao at the same company: the lead says she is the same person.
	await expect(page.getByTestId('review-reason')).toContainText('Someone with this name at the same company');
	await expect(page.getByTestId('review-incoming')).toContainText('Anita Rao');
	await page.getByTestId('review-merge').click();
	await expect(queue).toContainText('1 row needs a decision');
	await expect(page.getByTestId('review-reason')).toContainText('cannot be read as a number');
	await expect(page.getByTestId('review-incoming')).toContainText('Badnumber Person');
	await page.getByTestId('review-skip').click();
	await expect(queue).toHaveCount(0);
	await expect(page.getByTestId('import-results')).not.toContainText('waiting for you');
});

test('undo says what stays, and removes the people nobody has contacted', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await check(page);
	await page.getByTestId('import-start').click();
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });

	await page.getByTestId('undo-import').click();
	const dialog = page.getByRole('dialog', { name: 'Undo this import?' });
	await expect(dialog).toContainText('Removes 25 people nobody has contacted.');
	await dialog.getByRole('button', { name: 'Undo import' }).click();
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'undone');
	await expect(page.getByText('This import was undone.')).toBeVisible();
});

test('the lists are ordered with the keyboard', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page);
	const rows = page.getByTestId('list-row');
	await expect(rows).toHaveCount(2);
	const first = await rows.nth(0).locator('.name').innerText();
	const second = await rows.nth(1).locator('.name').innerText();
	// UX 9.9: each row has its own up and down arrows. Down on the first list: it goes below the
	// second, said aloud and shown.
	await rows.nth(0).getByRole('button', { name: `Move ${first} down` }).press('Enter');
	await expect(rows.nth(0).locator('.name')).toHaveText(second);
	await expect(rows.nth(1).locator('.name')).toHaveText(first);
	await expect(page.getByRole('status').filter({ hasText: 'moved down' })).toBeVisible();
});

test('a rep cannot open the imports page', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	const res = await page.goto('/sales/imports');
	expect(res?.status()).toBe(404);
});

test('the imports pages pass axe', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await check(page);
	let results = await new AxeBuilder({ page }).analyze();
	expect(results.violations, JSON.stringify(results.violations, null, 2)).toEqual([]);
	await page.getByTestId('import-start').click();
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
	results = await new AxeBuilder({ page }).analyze();
	expect(results.violations, JSON.stringify(results.violations, null, 2)).toEqual([]);
});

test('@integration the people of an import open on their own page', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await check(page);
	await page.getByTestId('import-start').click();
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
	await page.getByTestId('import-person').first().getByRole('link').first().click();
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]{36}$/);
});
