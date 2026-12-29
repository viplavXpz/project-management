/**
 * The reusable table (src/lib/ui/table) on the dev kit page's sample, with 400 fake people held in
 * memory: keyboard, sorting, columns, filters, resizing, the bulk bar and the phone's rows.
 * Not run yet (13 Dec): written with the component, to be run with the sales tables build.
 */
import { expect, test, type Locator, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.use({ channel: 'chrome' });

async function open(page: Page, request: import('@playwright/test').APIRequestContext, phone = false) {
	const seed = (await (await request.post(`${API}/api/test/seed`)).json()) as { admin_email: string };
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	await page.goto('/dev/ui-kit');
	await page.locator('html[data-hydrated]').waitFor();
	const sample = page.getByTestId('kit-table');
	await sample.scrollIntoViewIfNeeded();
	if (!phone) await expect(sample.getByTestId('table-row').first()).toBeVisible();
	return sample;
}

const cell = (sample: Locator, r: number, col: string) => sample.locator(`[role="gridcell"][data-r="${r}"][data-col="${col}"]`);
const names = (sample: Locator) => sample.locator('[data-col="name"][role="gridcell"] a').allTextContents();
/** Where `el` is inside the sample table (its box less the table's top left corner). */
async function boxInTable(sample: Locator, el: Locator) {
	const [t, b] = [(await sample.boundingBox())!, (await el.boundingBox())!];
	return { x: b.x - t.x, y: b.y - t.y, width: b.width, height: b.height };
}
/**
 * Picks a Name cell as a person does to work in it: a click beside the name. The name itself is the
 * row's link (it opens the lead), and a plain click lands on the cell's middle, which a long name
 * ("Chetan Das 1") reaches: then the link has the focus and Enter follows it instead of editing.
 */
async function pickName(sample: Locator, r: number) {
	const c = cell(sample, r, 'name');
	const box = (await c.boundingBox())!;
	await c.click({ position: { x: box.width - 12, y: box.height / 2 } });
	await expect(c).toBeFocused();
}

test.describe('desktop', () => {
	test.use({ viewport: { width: 1280, height: 900 } });

	test('the_grid_says_how_many_rows_and_which_is_which', async ({ page, request }) => {
		const sample = await open(page, request);
		const grid = sample.getByRole('grid', { name: 'Sample people' });
		await expect(grid).toHaveAttribute('aria-rowcount', '401'); // 400 rows and the heading
		await expect(sample.getByTestId('table-row').first()).toHaveAttribute('aria-rowindex', '2');
		await expect(sample.locator('[role="columnheader"][data-col="name"]')).toHaveAttribute('aria-sort', 'none');
		// With no filter the count is on the page's own line (the kit sample has none), and is said to screen readers.
		await expect(sample.getByTestId('table-announce')).toHaveText('400 people.');
		// Only the rows on screen exist.
		expect(await sample.getByTestId('table-row').count()).toBeLessThan(60);
	});

	test('a_heading_click_sorts_up_then_down_then_off', async ({ page, request }) => {
		const sample = await open(page, request);
		const head = sample.locator('[role="columnheader"][data-col="company"]');
		await sample.getByTestId('sort-company').click();
		await expect(head).toHaveAttribute('aria-sort', 'ascending');
		await expect(cell(sample, 0, 'company')).toContainText('Brightleaf');
		await sample.getByTestId('sort-company').click();
		await expect(head).toHaveAttribute('aria-sort', 'descending');
		await expect(cell(sample, 0, 'company')).toContainText('Tidepool');
		await sample.getByTestId('sort-company').click();
		await expect(head).toHaveAttribute('aria-sort', 'none');
	});

	test('arrows_move_enter_edits_enter_saves_and_moves_down_escape_cancels', async ({ page, request }) => {
		const sample = await open(page, request);
		await pickName(sample, 0);
		await page.keyboard.press('ArrowRight');
		await expect(cell(sample, 0, 'company')).toBeFocused();
		await page.keyboard.press('ArrowDown');
		await expect(cell(sample, 1, 'company')).toBeFocused();
		await page.keyboard.press('ArrowLeft');
		await expect(cell(sample, 1, 'name')).toBeFocused();

		// Escape leaves it as it was.
		const before = (await cell(sample, 1, 'name').innerText()).trim();
		await page.keyboard.press('Enter');
		const box = sample.getByRole('textbox', { name: 'Name, edit' });
		await expect(box).toBeFocused();
		await page.keyboard.type('Changed by Escape');
		await page.keyboard.press('Escape');
		await expect(box).toBeHidden();
		await expect(cell(sample, 1, 'name')).toContainText(before);
		await expect(cell(sample, 1, 'name')).toBeFocused();

		// F2 edits, Enter saves and the cell below is selected; a toast offers Undo.
		await page.keyboard.press('F2');
		await page.keyboard.press('Control+A');
		await page.keyboard.type('Priya Menon');
		await page.keyboard.press('Enter');
		await expect(cell(sample, 1, 'name')).toContainText('Priya Menon');
		await expect(cell(sample, 2, 'name')).toBeFocused();
		await expect(page.getByTestId('toast').filter({ hasText: 'Name: Priya Menon' })).toBeVisible();

		// Starting to type edits, and Tab saves and moves right.
		await page.keyboard.type('Zed Co');
		await page.keyboard.press('Tab');
		await expect(cell(sample, 2, 'name')).toContainText('Zed Co');
		await expect(cell(sample, 2, 'company')).toBeFocused();
	});

	test('a_refused_save_is_put_back_with_the_servers_sentence', async ({ page, request }) => {
		const sample = await open(page, request);
		await pickName(sample, 0);
		const before = (await cell(sample, 0, 'name').innerText()).trim();
		await page.keyboard.press('Enter');
		await page.keyboard.press('Control+A');
		await page.keyboard.type('Refuse');
		await page.keyboard.press('Enter');
		await expect(page.getByTestId('toast').filter({ hasText: 'That name is not allowed.' })).toBeVisible();
		await expect(cell(sample, 0, 'name')).toContainText(before);
	});

	test('a_column_can_be_hidden_from_its_menu_and_brought_back_from_the_list', async ({ page, request }) => {
		const sample = await open(page, request);
		await expect(sample.locator('[role="columnheader"][data-col="note"]')).toBeVisible();
		await sample.getByTestId('col-menu-note').click();
		await page.getByRole('menuitem', { name: 'Hide column' }).click();
		await expect(sample.locator('[role="columnheader"][data-col="note"]')).toHaveCount(0);
		await expect(sample.getByTestId('view-switcher')).toContainText('(changed)');

		await sample.getByTestId('columns-button').click();
		await page.getByTestId('col-toggle-tries').check();
		await expect(sample.locator('[role="columnheader"][data-col="tries"]')).toBeVisible();
		// Name cannot be hidden.
		await expect(page.getByTestId('col-toggle-name')).toBeDisabled();
	});

	test('the_columns_list_and_a_filters_column_list_are_searched_by_typing', async ({ page, request }) => {
		const sample = await open(page, request);
		await sample.getByTestId('columns-button').click();
		const search = page.getByRole('searchbox', { name: 'Search columns' });
		await expect(search).toBeFocused();
		const toggles = page.locator('[data-testid^="col-toggle-"]');
		const all = await toggles.count();
		await search.fill('RIE');
		await expect(toggles).toHaveCount(1);
		await page.getByTestId('col-toggle-tries').check();
		await expect(sample.locator('[role="columnheader"][data-col="tries"]')).toBeVisible();
		await search.fill('zzz');
		await expect(page.getByText('No columns match')).toBeVisible();
		// Escape empties the box first, then closes the panel.
		await search.press('Escape');
		await expect(search).toHaveValue('');
		await expect(toggles).toHaveCount(all);
		await search.press('Escape');
		await expect(search).toBeHidden();

		await sample.getByTestId('filters-button').click();
		const column = page.getByRole('combobox', { name: 'Column' });
		await column.click();
		await expect(search).toBeFocused();
		await search.fill('count');
		await expect(page.getByRole('option')).toHaveCount(1);
		await search.press('Enter');
		await expect(column).toContainText('Country');
	});

	test('a_filter_adds_a_chip_says_how_many_match_and_removes_cleanly', async ({ page, request }) => {
		const sample = await open(page, request);
		await sample.getByTestId('filters-button').click();
		await page.getByTestId('filter-text').fill('Anita');
		await page.getByTestId('filter-apply').click();
		const chip = sample.getByRole('list', { name: 'Filters that are on' }).getByRole('listitem');
		await expect(chip).toHaveCount(1);
		await expect(chip).toContainText('Name contains "Anita"');
		await expect(sample.getByTestId('table-count')).toHaveText(/^\d+ of 400 people$/);
		await expect(sample.getByTestId('table-announce')).toContainText('1 filter on');
		await sample.getByTestId('filter-remove').click();
		await expect(chip).toHaveCount(0);
		// With no filter the count is on the page's own line (the kit sample has none), and is said to screen readers.
		await expect(sample.getByTestId('table-announce')).toHaveText('400 people.');
	});

	test('a_filter_that_matches_nothing_offers_clear_filters', async ({ page, request }) => {
		const sample = await open(page, request);
		await sample.getByTestId('filters-button').click();
		await page.getByTestId('filter-text').fill('zzzzzz');
		await page.getByTestId('filter-apply').click();
		await expect(sample.getByTestId('table-empty')).toContainText('Nothing matches these filters.');
		await sample.getByTestId('table-empty').getByRole('button', { name: 'Clear filters' }).click();
		await expect(sample.getByTestId('table-row').first()).toBeVisible();
	});

	test('a_column_is_resized_from_the_keyboard', async ({ page, request }) => {
		const sample = await open(page, request);
		const grip = sample.getByTestId('grip-company');
		const start = Number(await grip.getAttribute('aria-valuenow'));
		await grip.focus();
		await page.keyboard.press('ArrowRight');
		await expect(grip).toHaveAttribute('aria-valuenow', String(start + 16));
		await page.keyboard.press('Shift+ArrowLeft');
		// A column is never narrower than its heading's longest word (aria-valuemin), so the step stops there.
		const min = Number(await grip.getAttribute('aria-valuemin'));
		await expect(grip).toHaveAttribute('aria-valuenow', String(Math.max(min, start - 48)));
	});

	test('the_bulk_bar_stays_where_it_is_when_the_count_changes', async ({ page, request }) => {
		const sample = await open(page, request);
		await expect(sample.getByTestId('bulk-bar')).toHaveCount(0);
		await sample.getByTestId('pick-row').nth(0).check();
		const bar = sample.getByTestId('bulk-bar');
		await expect(bar).toContainText('1 selected');
		// Measured against the table, not the window: the bar floats over the grid's foot, so the next
		// rows' boxes are under it, and ticking one makes the browser scroll the page to reach it.
		const one = await boxInTable(sample, bar);
		const edit = await boxInTable(sample, sample.getByTestId('bulk-status'));
		await sample.getByTestId('pick-row').nth(1).check();
		await expect(bar).toContainText('2 selected');
		await sample.getByTestId('pick-row').nth(2).check();
		await expect(bar).toContainText('3 selected');
		expect(await boxInTable(sample, bar)).toEqual(one);
		expect(await boxInTable(sample, sample.getByTestId('bulk-status'))).toEqual(edit);
		await expect(sample.getByTestId('bulk-all')).toContainText('Select all 400 matching');
		await sample.getByTestId('bulk-clear').click();
		await expect(bar).toHaveCount(0);
	});

	test('a_choice_cell_picks_from_a_list_that_sits_under_the_cell', async ({ page, request }) => {
		const sample = await open(page, request);
		await cell(sample, 0, 'status').click();
		await page.keyboard.press('Enter');
		const box = sample.getByRole('combobox', { name: 'Status, edit' });
		await expect(box).toBeFocused();
		const list = page.getByRole('listbox', { name: 'Status, edit' });
		await expect(list).toBeVisible();
		const c = (await cell(sample, 0, 'status').boundingBox())!;
		const l = (await list.boundingBox())!;
		expect(Math.abs(l.x - c.x)).toBeLessThan(4);
		expect(l.y).toBeGreaterThanOrEqual(c.y + c.height - 4);
		await page.keyboard.type('call');
		await page.keyboard.press('Enter');
		await expect(cell(sample, 1, 'status')).toBeFocused();
		await expect(cell(sample, 0, 'status')).toContainText('Call back');
		await expect(page.getByTestId('toast').filter({ hasText: 'Status: Call back' })).toBeVisible();
	});

	test('typing_into_a_choice_cell_starts_the_search_and_a_yes_no_cell_ignores_typing', async ({ page, request }) => {
		const sample = await open(page, request);
		await cell(sample, 0, 'status').click();
		await page.keyboard.type('not');
		await expect(sample.getByRole('combobox', { name: 'Status, edit' })).toHaveValue('not');
		await page.keyboard.press('Escape');
		// A yes/no cell flips only on Enter, never from a typed letter. The column is not in the default view.
		await sample.getByTestId('columns-button').click();
		await page.getByTestId('col-toggle-do_not_contact').check();
		await page.keyboard.press('Escape');
		const flag = cell(sample, 0, 'do_not_contact');
		await flag.click();
		const was = (await flag.innerText()).trim();
		await page.keyboard.type('y');
		await expect(page.getByTestId('toast')).toHaveCount(0);
		expect((await flag.innerText()).trim()).toBe(was);
	});

	test('a_date_cell_opens_its_calendar_and_escape_leaves_it_as_it_was', async ({ page, request }) => {
		const sample = await open(page, request);
		const before = (await cell(sample, 1, 'follow_up').innerText()).trim();
		await cell(sample, 1, 'follow_up').click();
		await page.keyboard.press('Enter');
		await expect(page.getByRole('dialog')).toBeVisible();
		await page.keyboard.press('Escape');
		await page.keyboard.press('Escape');
		await expect(cell(sample, 1, 'follow_up')).toContainText(before);
		await expect(sample.getByRole('textbox', { name: 'Next action, edit' })).toHaveCount(0);
	});

	test('focus_survives_a_sort_and_returns_to_filters_after_a_chip_is_removed', async ({ page, request }) => {
		const sample = await open(page, request);
		await sample.getByTestId('sort-company').click();
		await expect(sample.getByTestId('sort-company')).toBeFocused();
		await expect(sample.getByRole('grid')).toBeVisible();
		await sample.getByTestId('filters-button').click();
		await page.getByTestId('filter-text').fill('Anita');
		await page.getByTestId('filter-apply').click();
		await sample.getByTestId('filter-remove').click();
		await expect(sample.getByTestId('filters-button')).toBeFocused();
	});

	test('the_selected_cell_keeps_focus_when_it_is_scrolled_far_away_and_back', async ({ page, request }) => {
		const sample = await open(page, request);
		await pickName(sample, 0);
		for (let i = 0; i < 8; i++) await page.keyboard.press('PageDown');
		await expect(cell(sample, 80, 'name')).toBeFocused();
		await sample.getByRole('grid').evaluate((el) => (el.scrollTop = 0));
		// The selected row stays drawn, so it is still the one tab stop.
		await expect(cell(sample, 80, 'name')).toHaveAttribute('tabindex', '0');
	});

	test('the_bulk_bar_adds_no_height_to_the_page', async ({ page, request }) => {
		const sample = await open(page, request);
		const h = await page.evaluate(() => document.documentElement.scrollHeight);
		await sample.getByTestId('pick-row').nth(0).check();
		await expect(sample.getByTestId('bulk-bar')).toBeVisible();
		expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(h);
	});

	test('a_refresh_while_editing_keeps_the_edit_on_the_same_lead', async ({ page, request }) => {
		const sample = await open(page, request);
		await pickName(sample, 3);
		const original = (await cell(sample, 3, 'name').innerText()).trim();
		await page.keyboard.press('Enter');
		await page.keyboard.press('Control+A');
		await page.keyboard.type('Edited Lead');
		// A new lead arrives at the top and the page reads again, without the box losing focus.
		await sample.getByTestId('sample-live-update').evaluate((el) => (el as HTMLElement).click());
		await expect(cell(sample, 0, 'name')).toContainText('Added by a colleague');
		const box = sample.getByRole('textbox', { name: 'Name, edit' });
		await expect(box).toHaveValue('Edited Lead');
		await expect(cell(sample, 4, 'name').getByRole('textbox')).toHaveCount(1);
		await page.keyboard.press('Enter');
		await expect(cell(sample, 4, 'name')).toContainText('Edited Lead');
		await expect(cell(sample, 3, 'name')).not.toContainText('Edited Lead');
		await expect(cell(sample, 0, 'name')).toContainText('Added by a colleague');
		expect(original).not.toBe('Edited Lead');
	});

	test('names_stay_in_view_when_the_table_scrolls_sideways', async ({ page, request }) => {
		const sample = await open(page, request);
		await sample.getByTestId('columns-button').click();
		for (const id of ['country', 'do_not_contact', 'tries']) await page.getByTestId(`col-toggle-${id}`).check();
		await page.keyboard.press('Escape');
		const grid = sample.getByRole('grid');
		await grid.evaluate((el) => (el.scrollLeft = 400));
		const nameBox = await cell(sample, 0, 'name').boundingBox();
		const gridBox = await grid.boundingBox();
		expect(nameBox!.x).toBeGreaterThanOrEqual(gridBox!.x - 1);
		expect(nameBox!.x).toBeLessThan(gridBox!.x + 120);
	});
});

test.describe('phone', () => {
	test.use({ viewport: { width: 390, height: 844 } });

	test('rows_are_the_pages_own_rows_and_there_is_no_grid_or_column_choice', async ({ page, request }) => {
		const sample = await open(page, request, true);
		await expect(sample.getByTestId('phone-rows')).toBeVisible();
		await expect(sample.getByRole('grid')).toHaveCount(0);
		await expect(sample.getByTestId('columns-button')).toHaveCount(0);
		await expect(sample.getByTestId('filters-button')).toBeVisible();
	});
});
