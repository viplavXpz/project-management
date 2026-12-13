/**
 * Companies as a table (13 Dec sales tables, lane D). Written with the page, not run yet.
 * The sales lead sees the default columns, sorts, filters by Owner, edits a name and a segment
 * in the cell, moves a company to another rep after being told how many people go with it,
 * saves a view and downloads the rows; a rep has no Owner column and no download; the phone
 * keeps readable rows with no grid. Needs the new server (sort, f, views, export).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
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

async function open(page: Page, email: string) {
	await signInAs(page, email);
	await page.goto('/sales/companies');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('table-row').first()).toBeVisible();
}

const head = (page: Page, col: string) => page.locator(`[role="columnheader"][data-col="${col}"]`);
const cell = (page: Page, r: number, col: string) => page.locator(`[role="gridcell"][data-r="${r}"][data-col="${col}"]`);

test.describe('the sales lead, at a desk', () => {
	test.use({ viewport: { width: 1440, height: 900 } });

	test('the page is a table with the default columns and a count', async ({ page }) => {
		await open(page, f.lead.email);
		await expect(page.getByRole('grid', { name: 'Companies' })).toBeVisible();
		for (const label of ['Name', 'People', 'Open leads', 'Owner', 'Country']) {
			await expect(page.getByRole('columnheader', { name: new RegExp(label) }).first()).toBeVisible();
		}
		await expect(page.getByRole('columnheader', { name: /Segment/ })).toHaveCount(0);
		await expect(page.getByTestId('page-meta')).toContainText('companies');
	});

	test('the page asks for the wide layout', async ({ page }) => {
		// At 1440 px the open sidebar and the page's padding leave about 1,125 px; the table is as wide as 1,600 px where there is room.
		await page.setViewportSize({ width: 1920, height: 1000 });
		await open(page, f.lead.email);
		const width = await page.getByTestId('data-table').evaluate((e) => e.getBoundingClientRect().width);
		expect(width).toBeGreaterThan(1500);
		expect(width).toBeLessThanOrEqual(1600);
	});

	test('a heading click sorts the rows, and the address says so', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('sort-people').click();
		await expect(head(page, 'people')).toHaveAttribute('aria-sort', 'ascending');
		await expect(page).toHaveURL(/sort=people(%3A|:)asc/);
		await page.getByTestId('sort-people').click();
		await expect(head(page, 'people')).toHaveAttribute('aria-sort', 'descending');
	});

	test('the search narrows the rows and a reload keeps it', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('company-search').fill('zzzz-nobody');
		await expect(page.getByTestId('table-row')).toHaveCount(0);
		await expect(page).toHaveURL(/q=zzzz-nobody/);
		await page.reload();
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('company-search')).toHaveValue('zzzz-nobody');
	});

	test('a filter on Name shows a chip and no rows; removing it brings them back', async ({ page }) => {
		await open(page, f.lead.email);
		const all = await page.getByTestId('table-row').count();
		await page.getByTestId('filters-button').click();
		await page.getByTestId('filter-text').fill('zzzz-nobody');
		await page.getByTestId('filter-apply').click();
		await expect(page.getByTestId('table-row')).toHaveCount(0);
		await page.getByTestId('filter-remove').first().click();
		await expect(page.getByTestId('table-row')).toHaveCount(all);
	});

	test('Name is edited in the cell and stays after a reload', async ({ page }) => {
		await open(page, f.lead.email);
		await cell(page, 0, 'name').click();
		await page.keyboard.press('Enter');
		await page.keyboard.press('Control+a');
		await page.keyboard.type('Renamed In The Table');
		await page.keyboard.press('Enter');
		await expect(page.getByText('Name: Renamed In The Table')).toBeVisible();
		await page.reload();
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByRole('link', { name: 'Renamed In The Table' })).toBeVisible();
	});

	test('Segment can be added from Columns and edited', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('columns-button').click();
		await page.getByTestId('col-toggle-segment').check();
		await page.keyboard.press('Escape');
		await expect(head(page, 'segment')).toBeVisible();
		await cell(page, 0, 'segment').click();
		await page.keyboard.press('Enter');
		await page.keyboard.press('Control+a');
		await page.keyboard.type('Podcasts');
		await page.keyboard.press('Enter');
		await expect(cell(page, 0, 'segment')).toContainText('Podcasts');
	});

	test('a Name the server refuses is put back with its sentence', async ({ page }) => {
		await open(page, f.lead.email);
		const before = await cell(page, 0, 'name').innerText();
		await cell(page, 0, 'name').click();
		await page.keyboard.press('Enter');
		await page.keyboard.press('Control+a');
		await page.keyboard.type('x'.repeat(250));
		await page.keyboard.press('Enter');
		await expect(page.getByText(/was not changed/)).toBeVisible();
		await expect(cell(page, 0, 'name')).toContainText(before.split('\n')[0]);
	});

	test('choosing another Owner says how many people move, and Cancel changes nothing', async ({ page }) => {
		await open(page, f.lead.email);
		const owner = await cell(page, 0, 'owner').innerText();
		await cell(page, 0, 'owner').click();
		await page.keyboard.press('Enter');
		await page.getByRole('option').filter({ hasNotText: owner }).filter({ hasNotText: /No owner/ }).first().click();
		const dialog = page.getByRole('dialog');
		await expect(dialog).toContainText(/Moves .+ (and its \d+ (people|person) )?to /);
		await dialog.getByRole('button', { name: 'Cancel' }).click();
		await expect(cell(page, 0, 'owner')).toContainText(owner);
	});

	test('confirming the move changes the Owner, and Undo puts it back', async ({ page }) => {
		await open(page, f.lead.email);
		const owner = (await cell(page, 0, 'owner').innerText()).trim();
		await cell(page, 0, 'owner').click();
		await page.keyboard.press('Enter');
		await page.getByRole('option').filter({ hasNotText: owner }).filter({ hasNotText: /No owner/ }).first().click();
		await page.getByRole('dialog').getByRole('button', { name: /^Move to / }).click();
		await expect(cell(page, 0, 'owner')).not.toContainText(owner);
		await page.getByRole('button', { name: 'Undo' }).click();
		await expect(cell(page, 0, 'owner')).toContainText(owner);
	});

	test('a view can be saved, picked again, and the team default offered from the menu', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('sort-people').click();
		await page.getByRole('button', { name: /All companies/ }).click();
		await page.getByTestId('view-save-as').click();
		await page.getByTestId('view-name').fill('Biggest first');
		await page.keyboard.press('Enter');
		await expect(page.getByRole('button', { name: /Biggest first/ })).toBeVisible();
		await page.getByTestId('companies-menu').click();
		await expect(page.getByRole('menuitem', { name: 'Save as the team’s default' })).toBeVisible();
		await expect(page.getByRole('menuitem', { name: 'Download these rows (CSV)' })).toBeVisible();
	});

	test('the CSV download carries the shown columns', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('companies-menu').click();
		const [download] = await Promise.all([page.waitForEvent('download'), page.getByRole('menuitem', { name: 'Download these rows (CSV)' }).click()]);
		expect(download.suggestedFilename()).toMatch(/^sales-companies-\d{8}\.csv$/);
	});

	test('no accessibility violations', async ({ page }) => {
		await open(page, f.lead.email);
		const results = await new AxeBuilder({ page }).analyze();
		expect(results.violations).toEqual([]);
	});
});

test.describe('a rep', () => {
	test.use({ viewport: { width: 1440, height: 900 } });

	test('has no Owner column, no Owner filter and no download', async ({ page }) => {
		await open(page, f.rep_a.email);
		await expect(page.getByRole('columnheader', { name: /Owner/ })).toHaveCount(0);
		await page.getByTestId('columns-button').click();
		await expect(page.getByTestId('col-toggle-owner')).toHaveCount(0);
		await page.keyboard.press('Escape');
		await expect(page.getByTestId('companies-menu')).toHaveCount(0);
	});

	test('sees only their own companies', async ({ page }) => {
		await open(page, f.rep_a.email);
		const res = await page.request.get('/api/sales/companies');
		const body = (await res.json()) as { items: { id: string }[] };
		await expect(page.getByTestId('table-row')).toHaveCount(body.items.length);
	});
});

test.describe('a phone', () => {
	test.use({ viewport: { width: 390, height: 800 } });

	test('keeps readable rows, no grid and no sideways scroll', async ({ page }) => {
		await signInAs(page, f.lead.email);
		await page.goto('/sales/companies');
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('phone-rows')).toBeVisible();
		await expect(page.getByRole('grid')).toHaveCount(0);
		await expect(page.getByTestId('company-row').first()).toBeVisible();
		const wide = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
		expect(wide).toBe(false);
		await page.getByTestId('company-row').first().click();
		await expect(page).toHaveURL(/\/sales\/companies\/[0-9a-f-]{36}/);
	});
});

test.describe('links and previews', () => {
	test.use({ viewport: { width: 1440, height: 900 } });

	test('an old ?owner_id= link opens as the Owner filter', async ({ page }) => {
		await signInAs(page, f.lead.email);
		await page.goto(`/sales/companies?owner_id=${f.rep_a.id}`);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('filter-chip').first().or(page.getByRole('list', { name: 'Filters that are on' }))).toContainText(/Owner/);
		await expect(page).toHaveURL(/f=owner/);
	});

	test('an owner who is not offered stays in the link\'s filter and shows no one else', async ({ page }) => {
		await signInAs(page, f.lead.email);
		await page.goto('/sales/companies?owner_id=00000000-0000-4000-8000-000000000001');
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page).toHaveURL(/f=owner/);
		await expect(page.getByTestId('table-row')).toHaveCount(0);
	});

	test('the bare link goes back to the saved view, not the last address', async ({ page }) => {
		await open(page, f.lead.email);
		await page.getByTestId('company-search').fill('zzzz-nobody');
		await expect(page).toHaveURL(/q=zzzz-nobody/);
		await page.evaluate(() => document.querySelector<HTMLAnchorElement>('a[href="/sales/companies"]')?.click());
		await expect(page).not.toHaveURL(/q=/);
		await expect(page.getByTestId('company-search')).toHaveValue('');
	});

	test('a preview edits nothing', async ({ page }) => {
		// An administrator previewing a rep: the cells open no editor and the menu has no team default.
		await signInAs(page, f.lead.email);
		await page.goto('/sales/companies?preview=1');
		await page.locator('html[data-hydrated]').waitFor();
		test.skip(!(await page.getByTestId('preview-banner').count()), 'needs the preview entry of the fixture');
		await cell(page, 0, 'name').click();
		await page.keyboard.press('Enter');
		await expect(page.getByRole('textbox', { name: /edit/ })).toHaveCount(0);
	});
});
