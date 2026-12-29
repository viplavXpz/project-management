/**
 * The sales manager's multi-step paths that no other spec walks to the end (the sales crawl,
 * `sales-crawl.spec.ts`, presses every control but stops at the first dialog of each):
 *
 * - Leads: tick two leads, Change rep to the other SDR, confirm; Undo is offered;
 * - Team: Move their leads to another SDR; Cover for leave started and ended;
 * - Imports: a sheet whose three rows wait, decided Merge, Add as a new lead and Leave out;
 * - Statuses: the order (Move down, Move up) and the quick buttons (remove one, add it back);
 * - Meeting reminders: add one, change it, a wrong amount stops Save, remove it;
 * - Sales team: Change their day, the country picker (choose India, then remove it).
 *
 * Already walked elsewhere, so not here: add a status, change its code, delete it moving its
 * people (sales-settings), bring back a parked lead (sales-today), the Apollo fetch (no fake
 * exists: sales-apollo-fetch checks "not set up"), Later today and the closer (sales-today).
 *
 * From web/:  npx playwright test sales-flows-manager
 */
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { call, hydrated, istDay, noTopUp, person, reviewSheet } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 150_000 });

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

// ---------------------------------------------------------------------------------------------

test('Leads: tick two leads and change their SDR; Undo is offered', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, `/sales/people?owner_id=${f.rep_a.id}`);
	const names = page.locator('[data-col="name"][role="gridcell"] a');
	await expect(names.first()).toBeVisible();
	const ids = await names.evaluateAll((as) => as.slice(0, 2).map((a) => (a as HTMLAnchorElement).href.split('/').pop()!.split('?')[0]));
	expect(ids).toHaveLength(2);
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await expect(page.getByTestId('bulk-count')).toHaveText('2 selected');
	await page.getByTestId('bulk-owner').click();
	await pickOption(page.getByLabel('New rep'), 'Rina Rep');
	await page.getByTestId('bulk-apply').click();
	// The question names the count and the rep ("Moves 2 people to Rina Rep. Move them?").
	const ask = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Change', exact: true }) });
	await expect(ask).toContainText('2 people');
	await expect(ask).toContainText('Rina Rep');
	await ask.getByRole('button', { name: 'Change', exact: true }).click();
	await expect(ask).toHaveCount(0);
	for (const id of ids) await expect.poll(async () => (await person(page, id)).owner_id).toBe(f.rep_b.id);
	await expect(page.getByRole('button', { name: 'Undo' }).first()).toBeVisible();
});

test("Team: Move their leads to another SDR moves all of them", async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/sales/team');
	await page.getByRole('button', { name: 'More for Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Move their leads to…' }).click();
	const dialog = page.getByRole('dialog', { name: "Move Ravi Rep's leads" });
	await expect(dialog).toBeVisible();
	await expect(dialog.getByTestId('hand-over-confirm')).toHaveAttribute('aria-disabled', 'true');
	await dialog.getByRole('checkbox', { name: 'Rina Rep' }).check();
	await expect(dialog.getByTestId('hand-over-split')).toBeVisible();
	await dialog.getByTestId('hand-over-confirm').click();
	await expect(dialog).toHaveCount(0);
	await expect(page.getByText(/Ravi Rep's \d+ leads? moved/)).toBeVisible();
	for (const p of mine()) await expect.poll(async () => (await person(page, p.id)).owner_id, { message: p.name }).toBe(f.rep_b.id);
});

test('Team: Cover for leave is started, listed, and ended', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/sales/team');
	await expect(page.getByTestId('day-covers')).toContainText('nobody is covering for anyone');
	await page.getByRole('button', { name: 'More for Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Cover for leave' }).click();
	const dialog = page.getByRole('dialog', { name: 'Cover for Ravi Rep' });
	// Sent empty: it says what is missing.
	await dialog.getByTestId('cover-save').click();
	await expect(dialog).toContainText('Choose who covers, and the first and last day.');
	await pickOption(dialog.getByTestId('cover-by'), 'Rina Rep');
	await pickDate(dialog.getByTestId('cover-from'), istDay(0));
	await pickDate(dialog.getByTestId('cover-to'), istDay(2));
	await dialog.getByTestId('cover-save').click();
	await expect(dialog).toHaveCount(0);
	await expect(page.getByText('Rina Rep covers Ravi Rep').first()).toBeVisible();
	const row = page.getByTestId('cover-row');
	await expect(row).toHaveCount(1);
	await row.getByRole('button', { name: 'End cover' }).click();
	// It asks first (UX round 2, no. 13).
	await page.getByRole('dialog').getByRole('button', { name: 'End cover' }).click();
	await expect(page.getByText('Cover for Ravi Rep ended').first()).toBeVisible();
	await expect(page.getByTestId('cover-row')).toHaveCount(0);
});

test('Imports: three rows wait, and are decided Merge, Add as a new lead and Leave out', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/sales/imports');
	await page.getByTestId('import-open').click();
	await page.getByTestId('import-file').setInputFiles({ name: 'crawl-review.csv', mimeType: 'text/csv', buffer: reviewSheet() });
	await page.getByTestId('import-check').click();
	await expect(page.getByTestId('import-check-step')).toBeVisible();
	await expect(page.getByTestId('preview-counts')).toContainText('3 to review');
	await page.getByTestId('import-list-name').fill('Three to decide');
	await page.getByLabel('India', { exact: true }).check();
	await page.getByTestId('import-start').click();
	await expect(page).toHaveURL(/\/sales\/imports\/[0-9a-f-]{36}$/);
	const id = page.url().split('/').pop()!;
	await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });

	const queue = page.getByTestId('review-queue');
	await expect(queue).toContainText('3 rows need a decision');
	await expect(page.getByTestId('review-reason')).toContainText('Someone with this name at the same company');
	await page.getByTestId('review-merge').click();
	await expect(queue).toContainText('2 rows need a decision');
	await page.getByTestId('review-create').click();
	await expect(queue).toContainText('1 row needs a decision');
	await page.getByTestId('review-skip').click();
	await expect(queue).toHaveCount(0);
	const job = (await call(page, 'GET', `/api/sales/imports/${id}`)).json as { review_open?: number };
	expect(job.review_open ?? 0).toBe(0);
	await expect(page.getByTestId('import-results')).not.toContainText('waiting for you');
});

test('Statuses: the order (Move down, Move up) and a quick button removed and added back', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/settings/sales/statuses');
	const order = async () =>
		(((await call(page, 'GET', '/api/sales/statuses')).json as { statuses: { code: string; position: number; quick_button: boolean }[] }).statuses ?? [])
			.slice()
			.sort((a, b) => a.position - b.position || a.code.localeCompare(b.code));
	const at = async (code: string) => (await order()).findIndex((s) => s.code === code);
	const was = await at('NC');
	expect(was).toBeGreaterThanOrEqual(0);

	await page.getByTestId('status-row-NC').getByRole('button', { name: /^More for / }).click();
	await page.getByRole('menuitem', { name: 'Move down' }).click();
	await expect(page.getByText('Order saved').first()).toBeVisible();
	await expect.poll(() => at('NC')).toBe(was + 1);
	await page.getByTestId('status-row-NC').getByRole('button', { name: /^More for / }).click();
	await page.getByRole('menuitem', { name: 'Move up' }).click();
	await expect.poll(() => at('NC')).toBe(was);

	// The quick buttons: Call back off, then back on.
	const quick = page.getByTestId('quick-buttons');
	await quick.getByRole('button', { name: 'Remove Call back from the quick buttons' }).click();
	await expect(page.getByText('Call back is no longer a quick button').first()).toBeVisible();
	await expect.poll(async () => (await order()).find((s) => s.code === 'CB')?.quick_button).toBe(false);
	await pickOption(quick.getByTestId('quick-add'), 'Call back');
	await expect.poll(async () => (await order()).find((s) => s.code === 'CB')?.quick_button).toBe(true);
	await expect(quick.getByRole('button', { name: 'Remove Call back from the quick buttons' })).toBeVisible();
});

test('Meeting reminders: add one, change it, a wrong amount stops Save, remove it', async ({ page }) => {
	await signInAs(page, f.lead.email);
	type Saved = { reminders: { id: string; when: { unit: string; days?: number; minutes?: number } }[] };
	const saved = async () => ((await call(page, 'GET', '/api/sales/settings/meeting-reminders')).json as Saved).reminders;
	const start = (await saved()).length;
	await open(page, '/settings/sales/reminders');
	const rows = page.getByTestId('reminder-row');
	await expect(rows).toHaveCount(start);
	const save = page.getByTestId('settings-save-bar-button');

	// Add: two days before, WhatsApp only.
	await page.getByTestId('reminder-add').click();
	await expect(rows).toHaveCount(start + 1);
	const row = rows.last();
	await row.getByTestId('reminder-amount').fill('2');
	await row.getByTestId('reminder-email-on').uncheck();
	await save.click();
	await expect(page.getByText('Meeting reminders saved').first()).toBeVisible();
	await expect.poll(async () => (await saved()).length).toBe(start + 1);
	expect((await saved()).at(-1)?.when).toMatchObject({ unit: 'days', days: 2 });

	// Change it: three hours before.
	await page.reload();
	await hydrated(page);
	await pickOption(rows.last().getByTestId('reminder-unit'), 'hours before');
	await rows.last().getByTestId('reminder-amount').fill('3');
	await save.click();
	await expect.poll(async () => (await saved()).at(-1)?.when).toMatchObject({ unit: 'minutes', minutes: 180 });

	// A wrong amount: Save says so and nothing changes.
	await page.reload();
	await hydrated(page);
	await rows.last().getByTestId('reminder-amount').fill('99');
	await save.click();
	await expect(page.getByText('Check the reminders marked below.')).toBeVisible();
	await expect(rows.last().getByRole('alert')).toContainText('Use 1 to 48 hours.');
	expect((await saved()).at(-1)?.when).toMatchObject({ unit: 'minutes', minutes: 180 });

	// Remove it.
	await page.reload();
	await hydrated(page);
	await rows.last().getByTestId('reminder-remove').click();
	await expect(rows).toHaveCount(start);
	await save.click();
	await expect.poll(async () => (await saved()).length).toBe(start);
});

test('Sales team: Change their day takes a country from the picker, and gives it back', async ({ page }) => {
	await signInAs(page, f.lead.email);
	const countries = async () =>
		(((await call(page, 'GET', '/api/sales/reps')).json as { reps: { user_id: string; takes: { countries: string[] } }[] }).reps ?? []).find((r) => r.user_id === f.rep_a.id)?.takes
			.countries;
	await open(page, '/settings/sales/team');
	const openDay = async () => {
		await page.getByTestId('team-settings').getByRole('button', { name: 'More for Ravi Rep' }).click();
		await page.getByRole('menuitem', { name: 'Change their day…' }).click();
		const d = page.getByRole('dialog', { name: "Ravi Rep's day" });
		await expect(d).toBeVisible();
		return d;
	};

	let dialog = await openDay();
	const box = dialog.getByPlaceholder('Type a country or code…');
	// Typed key by key, as a person does: the list opens on keystrokes, not on a pasted value.
	// Nothing matches: no country is offered, and nothing breaks.
	await box.click();
	await box.pressSequentially('Zzzz');
	await expect(page.getByRole('option')).toHaveCount(0);
	await box.fill('');
	await box.pressSequentially('India');
	await page.getByRole('option', { name: /^India\b/ }).first().click();
	await expect(dialog.getByRole('button', { name: /^India\b.*remove$/ })).toBeVisible();
	// The list may stay open for another choice: Escape closes the list, not the dialog.
	if (await page.getByRole('listbox').isVisible().catch(() => false)) await page.keyboard.press('Escape');
	await expect(dialog).toBeVisible();
	await dialog.getByTestId('rep-save').click();
	await expect(page.getByText("Ravi Rep's day saved").first()).toBeVisible();
	await expect.poll(countries).toEqual(['IN']);

	dialog = await openDay();
	await dialog.getByRole('button', { name: /^India\b.*remove$/ }).click();
	await expect(dialog.getByRole('button', { name: /^India\b.*remove$/ })).toHaveCount(0);
	await dialog.getByTestId('rep-save').click();
	await expect.poll(countries).toEqual([]);
});
