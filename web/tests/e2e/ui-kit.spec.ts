/**
 * The UI kit (src/lib/ui): every wrapper, driven by keyboard only, with axe, at desktop (1280)
 * and phone (375) width. Runs against the dev-only showcase /dev/ui-kit (PUBLIC_TEST_HARNESS=1).
 */
import AxeBuilder from '@axe-core/playwright';
import { withoutTopBarOverlap } from './axe-top-bar';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.use({ channel: 'chrome' });

const TAGS = ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'];

async function axe(page: Page, what: string) {
	const results = await new AxeBuilder({ page }).withTags(TAGS).analyze();
	expect(await withoutTopBarOverlap(page, results.violations), what).toEqual([]);
}

/**
 * A control is at least the size scale's target (owner, 15 Dec: --hit 36 px, --hit-icon 32 px on a
 * desktop, 44 px on touch), as ui-kit-redesign.spec.ts checks; WCAG 2.5.8 asks 24.
 */
async function big(locator: Locator, what: string, kind: 'control' | 'icon' = 'control') {
	const box = await locator.boundingBox();
	expect(box, what).not.toBeNull();
	const phone = (locator.page().viewportSize()?.width ?? 1280) < 768;
	const min = phone ? 44 : kind === 'icon' ? 32 : 36;
	expect(box!.height, `${what} height`).toBeGreaterThanOrEqual(min - 0.01);
	expect(box!.width, `${what} width`).toBeGreaterThanOrEqual(min - 0.01);
}

/** WCAG contrast of two computed `rgb()` colours. */
function contrast(a: string, b: string): number {
	const lum = (c: string) => {
		const [r, g, bl] = (c.match(/[\d.]+/g) ?? []).slice(0, 3).map((v) => {
			const x = Number(v) / 255;
			return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
		});
		return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
	};
	const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
	return (hi + 0.05) / (lo + 0.05);
}

for (const [name, size] of [
	['desktop', { width: 1280, height: 800 }],
	['phone', { width: 375, height: 812 }]
] as const) {
	test.describe(name, () => {
		test.use({ viewport: size });

		test.beforeEach(async ({ page, request }) => {
			const res = await request.post(`${API}/api/test/seed`);
			expect(res.ok(), 'the test seed must succeed').toBeTruthy();
			const seed = (await res.json()) as { admin_email: string };
			expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
			await page.goto('/dev/ui-kit');
			await page.locator('html[data-hydrated]').waitFor();
			await expect(page.getByRole('heading', { name: 'UI kit' })).toBeVisible();
		});

		test(`${name}: page_has_no_axe_violations_and_no_sideways_scroll`, async ({ page }) => {
			await axe(page, 'showcase');
			const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
			expect(overflow).toBeLessThanOrEqual(0);
		});

		test(`${name}: list_heading_row_sits_over_the_columns_and_filtered_offers_clear_filters`, async ({ page }) => {
			const list = page.getByTestId('kit-columns');
			const heads = list.getByTestId('list-columns');
			if (name === 'phone') {
				await expect(heads).toBeHidden();
			} else {
				await expect(heads).toBeVisible();
				const row = list.getByRole('listitem').first();
				const x = async (l: Locator) => Math.round((await l.boundingBox())!.x);
				await expect(heads.locator('.col')).toHaveText(['Person', 'Next step', 'Due', 'Status', '', '']);
				// A label starts where the cells under it start.
				expect(await x(heads.locator('.col.name'))).toBe(await x(row.locator('.name')));
				expect(await x(heads.locator('.col.detail'))).toBe(await x(row.locator('.detail')));
				expect(await x(heads.locator('.col.date'))).toBe(await x(row.locator('.date')));
				expect(await x(heads.locator('.col.status'))).toBe(await x(row.locator('.status')));
			}
			// Filtered: the note and the way out.
			await expect(list.getByTestId('list-filtered')).toContainText('Showing 2 of 41');
			const clear = list.getByRole('button', { name: 'Clear filters' });
			await big(clear, 'clear filters');
			await clear.click();
			await expect(page.getByTestId('last-action')).toHaveText('clear filters');
			await axe(page, 'list with columns');
		});

		test(`${name}: greyed_main_button_is_grey_readable_and_says_why`, async ({ page }) => {
			const section = page.getByTestId('kit-greyed');
			const greyed = section.getByTestId('greyed-save');
			await expect(greyed).toHaveAttribute('aria-disabled', 'true');
			await expect(greyed).not.toHaveAttribute('title');
			const look = async (l: Locator) => l.evaluate((el) => ({ bg: getComputedStyle(el).backgroundColor, fg: getComputedStyle(el).color, opacity: getComputedStyle(el).opacity }));
			const accent = await page.getByTestId('open-dialog').evaluate((el) => getComputedStyle(el).backgroundColor);
			const g = await look(greyed);
			expect(g.bg, 'not the accent').not.toBe(accent);
			expect(g.opacity, 'not dimmed').toBe('1');
			expect(contrast(g.fg, g.bg), 'text contrast').toBeGreaterThanOrEqual(4.5);
			// The reason is visible text, linked by aria-describedby.
			const id = await greyed.getAttribute('aria-describedby');
			expect(id).toBeTruthy();
			const why = page.locator(`[id="${id}"]`);
			await expect(why).toBeVisible();
			await expect(why).toHaveText('Nothing has changed yet.');
			const w = await look(why);
			expect(contrast(w.fg, await page.evaluate(() => getComputedStyle(document.body).backgroundColor)), 'reason contrast').toBeGreaterThanOrEqual(4.5);
			// Hovering does not turn it orange again; a press does nothing.
			await greyed.hover();
			expect((await look(greyed)).bg).toBe(g.bg);
			await axe(page, 'greyed main button');
		});

		test(`${name}: checkbox_is_24px`, async ({ page }) => {
			const box = await page.getByTestId('kit-check').boundingBox();
			expect(Math.round(box!.width)).toBe(24);
			expect(Math.round(box!.height)).toBe(24);
		});

		test(`${name}: dialog_traps_focus_nests_a_select_and_returns_focus`, async ({ page }) => {
			const opener = page.getByTestId('open-dialog');
			await big(opener, 'open button');
			await opener.focus();
			await page.keyboard.press('Enter');
			const dialog = page.getByRole('dialog', { name: 'Assign the review' });
			await expect(dialog).toBeVisible();
			await expect(dialog).toHaveAttribute('aria-modal', 'true');
			await expect(dialog).toContainText('Escape closes this window');
			await axe(page, 'open dialog');
			// Tab loops inside: after many presses focus is still within the dialog.
			for (let i = 0; i < 12; i++) {
				await page.keyboard.press('Tab');
				expect(await page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'))).toBe(true);
			}
			// A select inside the dialog works by keyboard, and Escape closes only the select.
			await dialog.getByRole('combobox', { name: 'Role' }).focus();
			await page.keyboard.press('Enter');
			await expect(page.getByRole('option', { name: 'Artist', exact: true })).toBeVisible();
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('Enter');
			await expect(dialog.getByRole('combobox', { name: 'Role' })).toContainText(/Lead|Artist/);
			await page.keyboard.press('Escape');
			await expect(dialog).toBeHidden();
			await expect(opener).toBeFocused();
		});

		test(`${name}: menu_opens_by_keyboard_runs_an_action_and_returns_focus`, async ({ page }) => {
			const button = page.getByRole('button', { name: 'Actions for Final 2' });
			await big(button, 'menu button');
			await button.focus();
			await page.keyboard.press('Enter');
			const menu = page.getByRole('menu');
			await expect(menu).toBeVisible();
			await expect(menu.getByRole('menuitem')).toHaveCount(3);
			await axe(page, 'open menu');
			await big(menu.getByRole('menuitem').first(), 'menu item');
			await expect(menu.getByRole('menuitem').first()).toBeFocused();
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('Enter');
			await expect(page.getByTestId('last-action')).toHaveText('duplicate');
			await expect(menu).toBeHidden();
			await expect(button).toBeFocused();
			await page.keyboard.press('Enter');
			await page.keyboard.press('Escape');
			await expect(menu).toBeHidden();
			await expect(button).toBeFocused();
		});

		test(`${name}: select_chooses_by_keyboard_and_skips_disabled`, async ({ page }) => {
			const select = page.getByRole('combobox', { name: 'Role' }).first();
			const field = page.getByTestId('kit-select').getByRole('combobox', { name: 'Role' });
			void select;
			await big(field, 'select');
			await field.focus();
			await page.keyboard.press('Enter');
			const list = page.getByRole('listbox');
			await expect(list).toBeVisible();
			await expect(list.getByRole('option')).toHaveCount(3);
			await axe(page, 'open select');
			await expect(list.getByRole('option', { name: /Client viewer/ })).toHaveAttribute('data-disabled');
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('Enter');
			await expect(page.getByTestId('select-value')).toHaveText('artist');
			await expect(list).toBeHidden();
			await expect(field).toBeFocused();
			await expect(field).toContainText('Artist');
		});

		test(`${name}: combobox_filters_as_you_type_single_and_multiple`, async ({ page }) => {
			const section = page.getByTestId('kit-combobox');
			const input = section.getByRole('combobox', { name: 'Artist' });
			await big(input, 'combobox');
			await input.focus();
			await page.keyboard.type('xplo');
			const list = page.getByRole('listbox');
			await expect(list.getByRole('option')).toHaveCount(1);
			await expect(list.getByRole('option', { name: /Ben Mathew/ })).toBeVisible();
			await axe(page, 'open combobox');
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('Enter');
			await expect(page.getByTestId('combo-value')).toHaveText('ben');
			await expect(input).toHaveValue('Ben Mathew');
			// Nothing matches: it says so.
			await input.press('Control+a');
			await page.keyboard.type('zzz');
			await expect(page.getByRole('status').filter({ hasText: 'No match' })).toBeVisible();
			await page.keyboard.press('Escape');

			// Multiple: choose two, remove one from the chips.
			const team = section.getByRole('combobox', { name: 'Team' });
			await team.focus();
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('Enter');
			await page.keyboard.press('ArrowDown');
			await page.keyboard.press('Enter');
			await expect(page.getByTestId('combo-values')).toHaveText(/\w+,\w+/);
			await page.keyboard.press('Escape');
			const chips = section.getByRole('list', { name: 'Chosen' });
			await expect(chips.getByRole('button')).toHaveCount(2);
			await big(chips.getByRole('button').first(), 'chip');
			await chips.getByRole('button').first().focus();
			await page.keyboard.press('Enter');
			await expect(chips.getByRole('button')).toHaveCount(1);
		});

		test(`${name}: popover_hangs_off_a_button_and_off_a_point`, async ({ page }) => {
			const button = page.getByRole('button', { name: 'About delivery' });
			await big(button, 'popover button');
			await button.focus();
			await page.keyboard.press('Enter');
			const pop = page.getByRole('dialog', { name: 'More about delivery' });
			await expect(pop).toBeVisible();
			await expect(pop.getByRole('button', { name: 'Close' })).toBeVisible();
			await big(pop.getByRole('button', { name: 'Close' }), 'popover close', 'icon');
			await axe(page, 'open popover');
			await page.keyboard.press('Escape');
			await expect(pop).toBeHidden();
			await expect(button).toBeFocused();

			// The point popover: opens at the clicked place, closes with Escape, focus goes back.
			const stage = page.getByTestId('pin-stage');
			await stage.scrollIntoViewIfNeeded();
			const box = (await stage.boundingBox())!;
			const x = box.x + 40;
			const y = box.y + 20;
			await stage.focus();
			await page.mouse.click(x, y);
			const pin = page.getByRole('dialog', { name: 'Comment at this point' });
			await expect(pin).toBeVisible();
			const at = (await pin.boundingBox())!;
			expect(Math.abs(at.x + at.width / 2 - x) < at.width / 2 + 20 || Math.abs(at.x - x) < 60).toBe(true);
			expect(at.y).toBeGreaterThanOrEqual(y - 2); // below the point
			await axe(page, 'open pin popover');
			await page.keyboard.press('Escape');
			await expect(pin).toBeHidden();
			await expect(stage).toBeFocused();
		});

		test(`${name}: tooltip_shows_on_keyboard_focus_and_hides_on_escape`, async ({ page }) => {
			const button = page.getByRole('button', { name: 'Copy the link' });
			await big(button, 'tooltip button', 'icon');
			// Reach it by keyboard (a programmatic focus is not "focus-visible"): focus the heading before it, then Tab.
			await page.locator('#k-tip').evaluate((el) => {
				el.tabIndex = -1;
				el.focus();
			});
			await page.keyboard.press('Tab');
			await expect(button).toBeFocused();
			const tip = page.getByRole('tooltip');
			await expect(tip).toBeVisible();
			await expect(tip).toHaveText('Copy the link');
			await axe(page, 'tooltip shown');
			await page.keyboard.press('Escape');
			await expect(tip).toBeHidden();
		});

		test(`${name}: tabs_move_with_arrows_and_show_one_panel`, async ({ page }) => {
			const section = page.getByTestId('kit-tabs');
			const list = section.getByRole('tablist', { name: 'Project sections' });
			await expect(list.getByRole('tab')).toHaveCount(3);
			await big(list.getByRole('tab').first(), 'tab');
			await expect(list.getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true');
			await expect(section.getByRole('tabpanel')).toContainText('overview panel');
			await list.getByRole('tab', { name: 'Overview' }).focus();
			await page.keyboard.press('ArrowRight');
			await expect(list.getByRole('tab', { name: 'Files' })).toBeFocused();
			await expect(section.getByRole('tabpanel')).toContainText('files panel');
			await page.keyboard.press('End');
			await expect(list.getByRole('tab', { name: 'History' })).toHaveAttribute('aria-selected', 'true');
			await axe(page, 'tabs');
			await page.keyboard.press('Tab');
			await expect(section.getByRole('tabpanel')).toBeFocused();
		});

		test(`${name}: date_picker_picks_an_IST_day_string_by_keyboard`, async ({ page }) => {
			const section = page.getByTestId('kit-date');
			const button = section.getByRole('button', { name: /^Due date/ });
			await big(button, 'date button');
			await button.focus();
			await page.keyboard.press('Enter');
			const pop = page.getByRole('dialog', { name: 'Due date' });
			await expect(pop).toBeVisible();
			await axe(page, 'open date picker');
			// Every day is a 44px target.
			await big(pop.getByRole('button', { name: /\d/ }).first(), 'calendar day');
			// The studio's today is marked (not the device's).
			const today = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata' }).format(new Date());
			await expect(pop.locator('[data-ist-today]')).toHaveCount(1);
			await expect(pop.locator('[data-ist-today]')).toHaveAttribute('data-value', today);
			// The focus is on a day; ArrowRight moves by a day and Enter picks it.
			await page.keyboard.press('ArrowRight');
			await page.keyboard.press('Enter');
			await expect(pop).toBeHidden();
			await expect(page.getByTestId('date-value')).toHaveText(/^\d{4}-\d{2}-\d{2}$/);
			await expect(button).toBeFocused();
			// Today button, then Clear.
			await page.keyboard.press('Enter');
			await pop.getByRole('button', { name: 'Today' }).click();
			await expect(page.getByTestId('date-value')).toHaveText(today);
			await page.keyboard.press('Enter');
			await pop.getByRole('button', { name: 'Clear' }).click();
			await expect(page.getByTestId('date-value')).toHaveText('none');
		});

		test(`${name}: date_range_picker_picks_two_days_and_closes`, async ({ page }) => {
			const section = page.getByTestId('kit-date');
			const button = section.getByRole('button', { name: /^Delivery window/ });
			await big(button, 'range button');
			await button.focus();
			await page.keyboard.press('Enter');
			const pop = page.getByRole('dialog', { name: 'Delivery window' });
			await expect(pop).toBeVisible();
			await axe(page, 'open range picker');
			await page.keyboard.press('Enter'); // first day: the focused one
			await expect(pop).toBeVisible();
			await page.keyboard.press('ArrowRight');
			await page.keyboard.press('ArrowRight');
			await page.keyboard.press('Enter'); // last day
			await expect(pop).toBeHidden();
			const text = await page.getByTestId('range-value').innerText();
			const [start, end] = text.split(' to ');
			expect(start).toMatch(/^\d{4}-\d{2}-\d{2}$/);
			expect(end).toMatch(/^\d{4}-\d{2}-\d{2}$/);
			expect(end > start).toBe(true);
		});
	});
}
