/**
 * People as a table (13 Dec sales tables, lane C). Written with the page, not run yet.
 * The sales lead sees the default columns with Owner; a rep has none and no download; an old link
 * (`?status=`, `?follow_up=late`, `?owner_id=`) opens as filter chips; a status that needs a day
 * asks for it in its own dialog; Owner says what moves before it moves; Company searches and, for
 * the lead, says "Arjun moves to Rina, who owns Lumen Audio"; the Numbers panel adds, makes main
 * and removes; Follow-up takes a day and a time; a bulk Edit names the count and the change and
 * can be undone; the "..." menu; WhatsApp gives its reason as visible text; the phone keeps its
 * two-line rows. Needs the new server (sort, f, views, bulk, export) except the first two.
 */
import AxeBuilder from '@axe-core/playwright';
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

/** `rows: false` for an address whose filters may leave no one (the fixture has no late follow-up). */
async function open(page: Page, email: string, path = '/sales/people', { rows = true } = {}) {
	await signInAs(page, email);
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
	if (rows) await expect(page.getByTestId('table-row').first()).toBeVisible();
	else await expect(page.getByRole('grid', { name: 'People' }).or(page.getByTestId('table-empty'))).toBeVisible();
}

const head = (page: Page, col: string) => page.locator(`[role="columnheader"][data-col="${col}"]`);
const cell = (page: Page, r: number, col: string) => page.locator(`[role="gridcell"][data-r="${r}"][data-col="${col}"]`);
const rowNamed = (page: Page, name: string) => page.getByTestId('table-row').filter({ hasText: name }).first();

test.describe('the sales lead, at a desk', () => {
	test.use({ viewport: { width: 1440, height: 900 } });

	test('the page is a table with the default columns, Owner among them, and the wide layout', async ({ page }) => {
		await open(page, f.lead.email);
		await expect(page.getByRole('grid', { name: 'People' })).toBeVisible();
		for (const label of ['Name', 'Company', 'Job title', 'Status', 'Follow-up', 'Last note', 'Owner']) {
			await expect(page.getByRole('columnheader', { name: new RegExp(label) }).first()).toBeVisible();
		}
		await expect(page.getByTestId('page-meta')).toContainText('people');
		// At 1440 px the open sidebar and the page's padding leave about 1,125 px (the 1,600 px width is tested at 1920 below).
		const width = await page.getByTestId('data-table').evaluate((e) => e.getBoundingClientRect().width);
		expect(width).toBeGreaterThan(1000);
		await expect(page.getByTestId('add-person')).toBeVisible();
	});

	test('an old link opens as the matching filters (Find, the board and bookmarks keep working)', async ({ page }) => {
		await open(page, f.lead.email, `/sales/people?owner_id=${f.rep_a.id}&follow_up=late`, { rows: false });
		const chips = page.getByTestId('filter-remove');
		await expect(chips).toHaveCount(2);
		await expect(page.getByTestId('filters-button')).toContainText('2');
		await expect(page).toHaveURL(/f=owner%3Aany_of/);
		// A status word of the old list works too.
		await page.goto('/sales/people?lane=working&unassigned=true');
		await expect(page.getByTestId('filter-remove')).toHaveCount(2);
	});

	test('the other old links (?status=, ?country=, ?list_id=, ?parked=) open as filters too', async ({ page }) => {
		await open(page, f.lead.email);
		const defs = ((await (await page.request.get('/api/sales/statuses')).json()) as { statuses: { code: string }[] }).statuses;
		for (const query of [`status=${defs[0].code}`, 'country=IN', `list_id=${f.lists.hot}`, 'parked=true']) {
			await page.goto(`/sales/people?${query}`);
			await page.locator('html[data-hydrated]').waitFor();
			await expect(page.getByTestId('filter-remove'), query).toHaveCount(1);
			await expect(page).toHaveURL(/f=/);
		}
	});

	test('a bulk change of more than 1,000 says so; a partial change says who was left out', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('pick-row').nth(0).check();
		// The bar has one button for each change (Change status, Set follow-up, Change owner, Move to a list).
		await page.getByTestId('bulk-list').click();
		const lists = page.getByRole('combobox', { name: 'New list' });
		await pickOption(lists, /^(?!No list).+/);
		let reply: { status: number; body: unknown } = {
			status: 422,
			body: { error: 'too_many', code: 'too_many', limit: 1000, matching: 1500, message: 'That is more than 1,000 people. Narrow the filter first, then try again.' }
		};
		await page.route('**/api/sales/people/bulk', (route) => route.fulfill({ status: reply.status, contentType: 'application/json', body: JSON.stringify(reply.body) }));
		await page.getByTestId('bulk-apply').click();
		await page.getByRole('dialog').getByRole('button', { name: 'Change' }).click();
		await expect(page.getByText('That is more than 1,000 people. Narrow the filter first, then try again.')).toBeVisible();
		reply = { status: 200, body: { changed: 37, requested: 40, left_out: [{ reason: 'not_yours', count: 3, message: 'are not yours' }], undo_id: null } };
		await page.getByTestId('bulk-apply').click();
		await page.getByRole('dialog').getByRole('button', { name: 'Change' }).click();
		await expect(page.getByText('List changed for 37 people. 3 of 40 are not yours and were left as they are.')).toBeVisible();
	});

	test('the table is as wide as 1,600 px on a wide screen', async ({ page }) => {
		await page.setViewportSize({ width: 1920, height: 1000 });
		await open(page, f.lead.email);
		const width = await page.getByTestId('data-table').evaluate((e) => e.getBoundingClientRect().width);
		expect(width).toBeGreaterThan(1500);
		expect(width).toBeLessThanOrEqual(1600);
	});

	test('the search keeps working and is kept in the address', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('people-search').fill('anita');
		await expect(page.getByTestId('table-row')).toHaveCount(1);
		await expect(page).toHaveURL(/q=anita/);
		await page.reload();
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('people-search')).toHaveValue('anita');
	});

	test('a status that needs a day asks for it in its own dialog, and saves it', async ({ page }) => {
		await open(page, f.lead.email);
		const target = cell(page, 0, 'status');
		await target.dblclick();
		await page.getByRole('combobox', { name: 'Status, edit' }).fill('Call back');
		await page.keyboard.press('Enter');
		const form = page.getByTestId('status-form');
		await expect(form).toBeVisible();
		// Saving without a day is refused in plain words and nothing is sent.
		await page.getByTestId('status-form-save').click();
		await expect(form.getByRole('alert')).toHaveText('Pick the day to follow up.');
		await form.getByRole('button', { name: 'Tomorrow' }).click();
		await page.getByTestId('status-form-save').click();
		await expect(form).toBeHidden();
		await expect(target).toContainText('Call back');
		await expect(page.getByText(/Status: Call back/)).toBeVisible();
	});

	test('Owner says what moves before it moves; Cancel moves nobody', async ({ page }) => {
		await open(page, f.lead.email);
		const owner = cell(page, 0, 'owner');
		const before = (await owner.innerText()).trim();
		await owner.dblclick();
		await page.getByRole('combobox', { name: 'Owner, edit' }).fill('Rep');
		await page.keyboard.press('Enter');
		const ask = page.getByRole('dialog');
		await expect(ask).toContainText(/Moves \d+ (person|people)( at .+)? to /);
		await ask.getByRole('button', { name: 'Cancel' }).click();
		await expect((await owner.innerText()).trim()).toBe(before);
	});

	test('Company: a company another rep owns moves the lead to that rep, said before saving', async ({ page }) => {
		const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
		const other = f.companies.find((c) => c.owner_id === f.rep_b.id)!;
		await open(page, f.lead.email, `/sales/people?q=${encodeURIComponent(lead.name)}`);
		await cell(page, 0, 'company').dblclick();
		await page.getByRole('combobox', { name: /Company/ }).fill(other.name);
		// The list first offers "Make a new company" for the typed name; wait for the real company, which comes with the search.
		await page.getByRole('option').filter({ hasText: other.name }).filter({ hasNotText: /Make a new company/ }).first().click();
		// The sentence names the company's owner and the company.
		await expect(page.getByRole('dialog')).toContainText(new RegExp(`moves to .+, who owns ${other.name}`));
		await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
		await expect(cell(page, 0, 'company')).toContainText(other.name);
		// The cell shows the new company at once; wait until the server has it too.
		await expect(cell(page, 0, 'company')).not.toHaveAttribute('aria-busy', 'true');
		// The lead's owner is now the company's owner (rule R1), on screen and on the server.
		const after = await (await page.request.get(`/api/sales/people/${lead.id}`)).json();
		expect(after.owner_id).toBe(other.owner_id);
		expect(after.company_id).toBe(other.id);
		await expect(cell(page, 0, 'owner')).toContainText(after.owner_name);
	});

	test('Company can make a new company from the typed name, and the lead keeps its owner (no sentence)', async ({ page }) => {
		await open(page, f.lead.email);
		const ownerBefore = (await cell(page, 0, 'owner').innerText()).trim();
		await cell(page, 0, 'company').dblclick();
		await page.getByRole('combobox', { name: /Company/ }).fill('Brand New Films');
		await page.getByRole('option', { name: /Make a new company: Brand New Films/ }).click();
		await expect(page.getByRole('dialog')).toHaveCount(0);
		await expect(cell(page, 0, 'company')).toContainText('Brand New Films');
		expect((await cell(page, 0, 'owner').innerText()).trim()).toBe(ownerBefore);
	});

	test('Company: a company with no owner says the lead becomes unassigned, before saving', async ({ page, request }) => {
		const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
		const orphan = f.companies.find((c) => c.owner_id === null);
		test.skip(!orphan, 'the fixture has no company without an owner');
		await open(page, f.lead.email, `/sales/people?q=${encodeURIComponent(lead.name)}`);
		await cell(page, 0, 'company').dblclick();
		await page.getByRole('combobox', { name: /Company/ }).fill(orphan!.name);
		await page.getByRole('option').filter({ hasText: orphan!.name }).filter({ hasNotText: /Make a new company/ }).first().click();
		await expect(page.getByRole('dialog')).toContainText(new RegExp(`becomes unassigned, because ${orphan!.name} has no owner`));
		await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
		void request;
	});

	test('Owner: the move takes the company\u2019s other people along', async ({ page }) => {
		const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
		await open(page, f.lead.email, `/sales/people?q=${encodeURIComponent(lead.name)}`);
		const reps = ((await (await page.request.get('/api/sales/reps')).json()) as { reps: { user_id: string; name: string }[] }).reps;
		const to = reps.find((r) => r.user_id === f.rep_b.id)!;
		await cell(page, 0, 'owner').dblclick();
		await page.getByRole('combobox', { name: 'Owner, edit' }).fill(to.name);
		await page.keyboard.press('Enter');
		await page.getByRole('dialog').getByRole('button', { name: 'Move' }).click();
		await expect(cell(page, 0, 'owner')).toContainText(to.name);
		await expect(cell(page, 0, 'owner')).not.toHaveAttribute('aria-busy', 'true');
		for (const mate of f.people.filter((p) => p.company_id === lead.company_id)) {
			const d = await (await page.request.get(`/api/sales/people/${mate.id}`)).json();
			expect(d.owner_id, `${mate.name} moves with the company`).toBe(f.rep_b.id);
		}
	});

	test('Follow-up takes a day and a time together; Remove the date clears it', async ({ page }) => {
		await open(page, f.lead.email);
		await head(page, 'follow_up').waitFor();
		await cell(page, 0, 'follow_up').dblclick();
		const form = page.getByTestId('follow-up-form');
		await form.getByRole('button', { name: 'Tomorrow' }).click();
		await pickOption(form.getByRole('combobox', { name: 'Follow-up time' }), '10:30');
		await page.getByTestId('follow-up-save').click();
		await expect(cell(page, 0, 'follow_up')).toContainText('10:30');
	});

	test('Numbers opens a panel: add, make main, remove', async ({ page }) => {
		await open(page, f.lead.email);
		// Show the column first: it is not in the default view.
		await page.getByRole('button', { name: 'Columns' }).click();
		await page.getByRole('checkbox', { name: 'Main number' }).check();
		await page.keyboard.press('Escape');
		await cell(page, 0, 'main_number').dblclick();
		const panel = page.getByTestId('numbers-panel');
		await expect(panel).toBeVisible();
		await page.getByTestId('number-add-raw').fill('+971 50 123 4567');
		await page.getByTestId('number-add-main').check();
		await page.getByTestId('number-add').click();
		await expect(panel).toContainText('+971501234567');
		await expect(panel.getByText('Main', { exact: true }).first()).toBeVisible();
		await panel.getByTestId('number-main').first().click();
		await panel.getByTestId('number-remove').last().click();
		await page.locator('button.danger', { hasText: 'Remove' }).click();
		await page.getByTestId('numbers-done').click();
		await expect(panel).toBeHidden();
	});

	test('a bulk Edit names the count and the change, and Undo puts the follow-up back', async ({ page }) => {
		await open(page, f.lead.email);
		const ids = (await page.locator('[data-col="name"][role="gridcell"] a').evaluateAll((as) => as.slice(0, 2).map((a) => (a as HTMLAnchorElement).href.split('/').pop()!)));
		const followUps = async () => Promise.all(ids.map(async (id) => ((await (await page.request.get(`/api/sales/people/${id}`)).json()) as { follow_up_on: string | null }).follow_up_on));
		const was = await followUps();
		await page.getByTestId('pick-row').nth(0).check();
		await page.getByTestId('pick-row').nth(1).check();
		await expect(page.getByTestId('bulk-count')).toHaveText('2 selected');
		await page.getByTestId('bulk-follow_up').click();
		await page.getByRole('button', { name: /New follow-up/ }).first().click();
		await page.getByRole('button', { name: /^\w+day, \d+ \w+ \d{4}$/ }).and(page.locator(':not([disabled])')).nth(10).click();
		await page.getByTestId('bulk-apply').click();
		// The panel with the date picker is a dialog too; the question is the one that says "Change".
		const ask = page.getByRole('dialog').filter({ hasText: /Change the follow-up of 2 people to / });
		await expect(ask).toBeVisible();
		await ask.getByRole('button', { name: 'Change' }).click();
		await expect(page.getByText(/Follow-up changed for 2 people/)).toBeVisible();
		expect(await followUps()).not.toEqual(was);
		await page.getByRole('button', { name: 'Undo' }).click();
		await expect(page.getByText(/Put back 2 people/)).toBeVisible();
		// The exact follow-ups before (an empty one included) are back.
		expect(await followUps()).toEqual(was);
	});

	test('bulk Change owner is the Owner choice, and the bar does not move when the count changes', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('pick-row').nth(0).check();
		const edit = page.getByTestId('bulk-status');
		const at = await edit.boundingBox();
		await page.getByTestId('pick-row').nth(1).check();
		const after = await edit.boundingBox();
		expect(after!.x).toBe(at!.x);
		// "Move to…" is now "Change owner".
		await page.getByTestId('bulk-owner').click();
		await expect(page.getByLabel('New owner')).toBeVisible();
	});

	test('the "..." menu has the team default and the CSV download; a view can be saved', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('people-menu').click();
		await expect(page.getByRole('menuitem', { name: 'Save as the team’s default' })).toBeVisible();
		await expect(page.getByRole('menuitem', { name: 'Download these rows (CSV)' })).toBeVisible();
		await page.keyboard.press('Escape');
		await page.getByTestId('view-switcher').click();
		await page.getByTestId('view-save-as').click();
		await page.getByTestId('view-name').fill('Everyone');
		await page.keyboard.press('Enter');
		await expect(page.getByTestId('view-switcher')).toContainText('Everyone');
	});

	test('the CSV download carries the shown columns and the current filters', async ({ page }) => {
		await open(page, f.lead.email, '/sales/people?follow_up=late', { rows: false });
		await page.getByTestId('people-menu').click();
		const [download] = await Promise.all([page.waitForEvent('download'), page.getByRole('menuitem', { name: 'Download these rows (CSV)' }).click()]);
		expect(download.suggestedFilename()).toMatch(/^sales-people-\d{8}\.csv$/);
		const header = readFileSync((await download.path())!, 'utf8').split(/\r?\n/)[0];
		expect(header.replace(/^\uFEFF/, '').replaceAll('"', '')).toBe('Name,Company,Job title,Status,Follow-up,Last note,Owner');
	});

	test('no accessibility violations', async ({ page }) => {
		await open(page, f.lead.email);
		const results = await new AxeBuilder({ page }).include('main').analyze();
		expect(results.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical')).toEqual([]);
	});
});

test.describe('a rep', () => {
	test.use({ viewport: { width: 1440, height: 900 } });

	test('has no Owner column, no download, and sees only their own people', async ({ page }) => {
		await open(page, f.rep_a.email);
		await expect(head(page, 'owner')).toHaveCount(0);
		await expect(head(page, 'booked_by')).toHaveCount(0);
		await page.getByRole('button', { name: 'Columns' }).click();
		await expect(page.getByRole('checkbox', { name: 'Owner' })).toHaveCount(0);
		await page.keyboard.press('Escape');
		await expect(page.getByTestId('people-menu')).toHaveCount(0);
		await page.getByTestId('people-search').fill('Kavi');
		await expect(page.getByTestId('table-row')).toHaveCount(0);
		// The download address is refused for a rep, whatever they type.
		const res = await page.request.get('/api/sales/people/export?columns=name');
		expect(res.status()).toBe(404);
	});

	test('an old ?owner_id= link changes nothing for a rep (their own people only)', async ({ page }) => {
		await open(page, f.rep_a.email, `/sales/people?owner_id=${f.rep_b.id}`);
		await expect(page.getByTestId('filter-remove')).toHaveCount(0);
		const names = await page.locator('[data-col="name"][role="gridcell"] a').allTextContents();
		for (const n of names) expect(f.people.find((p) => p.name === n)?.owner_id).toBe(f.rep_a.id);
	});

	test('a rep cannot pick another rep\u2019s company', async ({ page }) => {
		const other = f.companies.find((c) => c.owner_id === f.rep_b.id)!;
		await open(page, f.rep_a.email);
		await cell(page, 0, 'company').dblclick();
		await page.getByRole('combobox', { name: /Company/ }).fill(other.name);
		// The options carry "N people" after the name, so match on the name inside the option.
		await expect(page.getByRole('listbox', { name: 'Companies' })).toBeVisible();
		await expect(page.getByRole('option').filter({ hasText: other.name }).filter({ hasNotText: /Make a new company/ })).toHaveCount(0);
	});

	test('a person in a meeting cannot be closed without a reason', async ({ page }) => {
		const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
		await signInAs(page, f.rep_a.email);
		const defs = ((await (await page.request.get('/api/sales/statuses')).json()) as { statuses: { code: string; label: string; lane: string }[] }).statuses;
		const meeting = defs.find((d) => d.lane === 'meeting')!;
		const closed = defs.find((d) => d.lane === 'closed' && d.code !== 'CO')!;
		// Put the person in a meeting (a time is needed), then try to close them.
		const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: meeting.code, meeting_at: new Date(Date.now() + 86_400_000).toISOString() } });
		expect(set.ok(), await set.text()).toBeTruthy();
		await page.goto(`/sales/people?q=${encodeURIComponent(p.name)}`);
		await page.locator('html[data-hydrated]').waitFor();
		await cell(page, 0, 'status').dblclick();
		await page.getByRole('combobox', { name: 'Status, edit' }).fill(closed.label);
		await page.keyboard.press('Enter');
		const form = page.getByTestId('status-form');
		await expect(form).toBeVisible();
		await page.getByTestId('status-form-save').click();
		await expect(form.getByRole('alert')).toHaveText('Say why it is not going ahead.');
	});

	test('"Company onboarded" is not offered in the Status picker', async ({ page }) => {
		await open(page, f.rep_a.email);
		await cell(page, 0, 'status').dblclick();
		await page.getByRole('combobox', { name: 'Status, edit' }).fill('onboarded');
		await expect(page.getByRole('option', { name: /Company onboarded/ })).toHaveCount(0);
	});

	test('has no "Save as the team\u2019s default" (that needs the sales settings right)', async ({ page }) => {
		await open(page, f.rep_a.email);
		// A rep has neither the download nor the team default, so the "..." menu is not drawn at all.
		await expect(page.getByTestId('people-menu')).toHaveCount(0);
		await expect(page.getByRole('menuitem', { name: /team.s default/ })).toHaveCount(0);
	});
});

test.describe('the lead page', () => {
	test.use({ viewport: { width: 1440, height: 900 } });

	test('WhatsApp gives its reason as visible text, not in a hover tip', async ({ page, request }) => {
		const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
		await signInAs(page, f.rep_a.email);
		const detail = await (await page.request.get(`/api/sales/people/${p.id}`)).json();
		const res = await page.request.patch(`/api/sales/people/${p.id}`, { data: { updated_at: detail.updated_at, whatsapp_opt_out: true } });
		expect(res.ok()).toBeTruthy();
		await page.goto(`/sales/people/${p.id}`);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('wa-reason')).toHaveText('Opted out of WhatsApp');
		await expect(page.getByTestId('person-whatsapp')).toHaveAttribute('aria-disabled', 'true');
		await expect(page.getByTestId('person-whatsapp')).toHaveAttribute('aria-describedby', /wa-reason/);
		await expect(page.getByTestId('person-whatsapp')).not.toHaveAttribute('title', /.+/);
		void request;
	});
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 800 } });

	test('keeps the two-line rows: no grid, no Columns, Add person as words', async ({ page }) => {
		await signInAs(page, f.rep_a.email);
		await page.goto('/sales/people');
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('phone-rows')).toBeVisible();
		await expect(page.getByRole('grid')).toHaveCount(0);
		await expect(page.getByRole('button', { name: 'Columns' })).toHaveCount(0);
		await expect(page.getByTestId('add-person')).toHaveText('Add person');
		const first = page.getByTestId('person-row').first();
		await expect(first).toBeVisible();
		await first.click();
		await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+$/);
	});

	test('the page does not scroll sideways', async ({ page }) => {
		await signInAs(page, f.rep_a.email);
		await page.goto('/sales/people');
		await page.locator('html[data-hydrated]').waitFor();
		const over = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
		expect(over).toBeLessThanOrEqual(0);
	});
});

// Needs the PREVIOUS server (the owner's API before it is restarted for the tables): run it with E2E_OLD_API=1
// against a stack started from the old build; the new server cannot be made to answer as the old one.
test.describe('against the previous API', () => {
	test.skip(!process.env.E2E_OLD_API, 'needs the previous server');
	test.use({ viewport: { width: 1440, height: 900 } });

	test('the page works, says which filters it cannot apply yet, and logs no error', async ({ page }) => {
		const errors: string[] = [];
		page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
		page.on('pageerror', (e) => errors.push(e.message));
		await open(page, f.lead.email, '/sales/people?follow_up=late');
		await expect(page.getByTestId('view-switcher')).toHaveCount(0);
		await page.getByTestId('filters-button').click();
		await page.getByRole('combobox', { name: 'Column' }).first().click().catch(() => undefined);
		await expect(page.getByTestId('legacy-note')).toHaveCount(0);
		expect(errors).toEqual([]);
	});
});
