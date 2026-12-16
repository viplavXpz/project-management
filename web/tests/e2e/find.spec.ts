/**
 * Find (UI redesign spec Part 3, "Find"; plan Task F1; A11Y-6): Ctrl K, the sidebar's Find and the
 * phone's magnifier open one field over the page; two letters or more list the person's own pages
 * and what `GET /api/find` lets them see, in groups; arrows move, Enter opens, Escape closes and
 * gives the focus back. The world is `POST /api/test/ux-world`.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { bottomBar, findButton, findDialog, goTo, hydrated, moreButton } from './nav';
import { reachable } from './reach';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 180_000 });

const DESKTOP = { width: 1366, height: 768 };
const PHONE = { width: 390, height: 844 };

let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

/** Find's field. */
const field = (page: Page) => findDialog(page).getByRole('combobox');
/** The polite live region inside Find. */
const announced = (page: Page) => findDialog(page).getByRole('status');

async function openFind(page: Page) {
	await findButton(page).click();
	await expect(findDialog(page)).toBeVisible();
	await expect(field(page)).toBeFocused();
}

test('a rep finds Anita under Leads and Enter opens her; "numbers" opens My numbers', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await openFind(page);
	await expect(field(page)).toHaveAttribute('placeholder', 'Find a project, company, person or page');

	await page.keyboard.type('ani');
	const anita = findDialog(page).getByRole('group', { name: 'Leads' }).getByRole('option', { name: /^Anita Rao\b/ });
	await expect(anita).toBeVisible();
	// The page Companies has "ani" inside a word: a menu page matches only at the start of a word,
	// so it is not listed, and Enter opens the person.
	await expect(findDialog(page).getByRole('option', { name: /^Companies\b/ })).toHaveCount(0);
	await expect(anita).toHaveAttribute('aria-selected', 'true');
	await expect(announced(page)).toHaveText('1 result');
	await page.keyboard.press('Enter');
	await page.waitForURL(/\/sales\/people\/[0-9a-f-]{36}$/);
	await expect(findDialog(page)).toHaveCount(0);
	await expect(page.getByRole('heading', { level: 1 })).toContainText('Anita Rao');

	await openFind(page);
	await page.keyboard.type('numbers');
	await expect(findDialog(page).getByRole('option', { name: /^My numbers\b/ })).toBeVisible();
	await expect(announced(page)).toHaveText('1 result');
	await page.keyboard.press('Enter');
	await page.waitForURL((u) => u.pathname === '/sales/numbers');
});

test('Enter pressed before the answer is in opens the row the answer makes best', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await openFind(page);
	// Nothing is listed until /api/find answers (a page matches only at the start of a word): Enter waits.
	await page.keyboard.type('ani');
	await page.keyboard.press('Enter');
	await page.waitForURL(/\/sales\/people\/[0-9a-f-]{36}$/);
	await expect(page.getByRole('heading', { level: 1 })).toContainText('Anita Rao');
});

test("an Artist typing a sales person's name sees nothing matches", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.artist.email);
	await open(page, '/');
	await openFind(page);
	await page.keyboard.type('Anita Rao');
	await expect(findDialog(page).getByText('Nothing matches “Anita Rao”.')).toBeVisible();
	await expect(announced(page)).toHaveText('No results');
	await expect(findDialog(page).getByRole('option')).toHaveCount(0);
});

test('arrows move through the list and Enter opens a project', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	await openFind(page);
	// The Admin's sales Leads page is under Pages, and Settings' Staff page in its own Settings group
	// (UX 2.1: the two "People" pages are now "Leads" and "Staff").
	await page.keyboard.type('leads');
	await expect(findDialog(page).getByRole('group', { name: 'Pages' }).getByRole('option', { name: /^Leads\b/ })).toHaveCount(1);
	await field(page).fill('');
	await page.keyboard.type('staff');
	await expect(findDialog(page).getByRole('group', { name: 'Settings' }).getByRole('option', { name: /^Staff\b/ })).toHaveCount(1);
	await field(page).fill('');
	await page.keyboard.type('lumen');
	const film = findDialog(page).getByRole('group', { name: 'Projects' }).getByRole('option', { name: /^Lumen film\b/ });
	await expect(film).toBeVisible();
	await expect(findDialog(page).getByRole('group', { name: 'Companies' }).getByRole('option', { name: /^Lumen Audio\b/ })).toBeVisible();
	await expect(film).toHaveAttribute('aria-selected', 'true');
	await expect(field(page)).toHaveAttribute('aria-activedescendant', (await film.getAttribute('id')) ?? 'none');
	await page.keyboard.press('ArrowDown');
	await expect(film).toHaveAttribute('aria-selected', 'false');
	await page.keyboard.press('ArrowUp');
	await expect(film).toHaveAttribute('aria-selected', 'true');
	// Up from the first row goes round to the last.
	await page.keyboard.press('ArrowUp');
	await expect(findDialog(page).getByRole('option').last()).toHaveAttribute('aria-selected', 'true');
	await page.keyboard.press('ArrowDown');
	await expect(film).toHaveAttribute('aria-selected', 'true');
	await page.keyboard.press('Enter');
	await page.waitForURL((u) => u.pathname === `/projects/${world.detail.project}`);
	await expect(findDialog(page)).toHaveCount(0);
});

test('Escape closes Find and gives the focus back; Ctrl K inside a text field does nothing', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await goTo(page, 'Leads');
	await openFind(page);
	await page.keyboard.press('Escape');
	await expect(findDialog(page)).toHaveCount(0);
	await expect(findButton(page)).toBeFocused();

	// From the page, Ctrl K opens it; inside Find, it is the field's.
	await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
	await page.keyboard.press('Control+k');
	await expect(findDialog(page)).toBeVisible();
	await page.keyboard.press('Control+k');
	await expect(findDialog(page)).toHaveCount(1);
	await page.keyboard.press('Escape');
	await expect(findDialog(page)).toHaveCount(0);

	const search = page.getByTestId('people-search');
	await search.click();
	await page.keyboard.press('Control+k');
	await page.waitForTimeout(500);
	await expect(findDialog(page)).toHaveCount(0);
	await expect(search).toBeFocused();
});

test('a failed request says Find is not answering', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await page.route('**/api/find?**', (route) => route.abort());
	await openFind(page);
	await page.keyboard.type('lea');
	await expect(findDialog(page).getByTestId('find-failed')).toHaveText('Find is not answering. Try again.');
	await expect(findDialog(page).getByTestId('find-failed')).toBeVisible();
	await expect(announced(page)).toHaveText('Find is not answering. Try again.');
	// The pages are matched in the page and still listed.
	await expect(findDialog(page).getByRole('option', { name: /^Leads\b/ })).toBeVisible();
});

test('at 390 the magnifier opens Find over the bottom bar, and Escape gives the focus back', async ({ page }) => {
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await expect(moreButton(page)).toBeVisible();
	await openFind(page);
	await expect(page.locator('html')).toHaveAttribute('data-dialog-open', /.*/);
	expect(await reachable(moreButton(page)), 'the bottom bar behind Find').toBe(false);
	expect(await bottomBar(page).evaluate((bar) => bar.contains(document.activeElement))).toBe(false);
	// Its Close is there for a phone, which has no Escape key.
	await expect(findDialog(page).getByRole('button', { name: 'Close' })).toBeVisible();
	await page.keyboard.type('ani');
	const anita = findDialog(page).getByRole('option', { name: /^Anita Rao\b/ });
	await expect(anita).toBeVisible();
	expect(await reachable(anita)).toBe(true);
	await page.keyboard.press('Escape');
	await expect(findDialog(page)).toHaveCount(0);
	await expect(findButton(page)).toBeFocused();
	expect(await reachable(moreButton(page)), 'the bottom bar is back').toBe(true);

	await openFind(page);
	await findDialog(page).getByRole('button', { name: 'Close' }).click();
	await expect(findDialog(page)).toHaveCount(0);
	await expect(findButton(page)).toBeFocused();
});

test('axe: Find open with results has no violations, at 1366 and 390', async ({ page }) => {
	await signInAs(page, world.people.admin.email);
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, '/');
		await openFind(page);
		await page.keyboard.type('lumen');
		await expect(findDialog(page).getByRole('option', { name: /^Lumen film\b/ })).toBeVisible();
		const r = await new AxeBuilder({ page })
			.include('[role="dialog"]')
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.options({ rules: { 'label-content-name-mismatch': { enabled: true } } })
			.analyze();
		expect(r.violations, `Find at ${size.width}`).toEqual([]);
		await page.keyboard.press('Escape');
	}
});
