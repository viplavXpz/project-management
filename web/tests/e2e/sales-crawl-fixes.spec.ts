/**
 * What the first sales crawl (22 Dec 2026, run 51108646478) found in the product, each fixed once
 * where it lives:
 *
 * - a table heading's menu (tabindex -1, reached by the arrow keys) closed with the focus on
 *   <body>: Bits UI returns it only to a button in the Tab order (`Menu.svelte`);
 * - a dialog or popover opened by a menu item gave the focus back to that item, gone with its
 *   menu: now to the menu's button (`menu-opener.ts`, `Dialog`, `Popover`), which also covers the
 *   phone's lead bar "…" (hidden while a dialog is open);
 * - closing the outcome form (Close, "Didn't call") left the focus on <body>: now on Log outcome;
 * - "Find number and email" was offered with Apollo not set up and refused afterwards: now greyed
 *   (owner, 22 Dec);
 * - "Add a quick button" offered statuses while all six were chosen, and the server refused each
 *   one (422): now greyed, with the reason beside it.
 *
 * From web/:  npx playwright test sales-crawl-fixes
 */
import { expect, test } from '@playwright/test';
import { hydrated, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

test("a table heading's menu gives the focus back to its button, also after Filter by this column", async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/people');
	await hydrated(page);
	const button = page.getByRole('button', { name: 'Menu for Company' });
	await button.click();
	await expect(page.getByRole('menu')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.getByRole('menu')).toHaveCount(0);
	await expect(button).toBeFocused();

	await button.click();
	await page.getByRole('menuitem', { name: 'Filter by this column' }).click();
	const filter = page.getByRole('dialog', { name: /filter/i });
	await expect(filter).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(filter).toHaveCount(0);
	await expect(button).toBeFocused();
});

test('closing the outcome form puts the focus on Log outcome, after Close and after "Didn\'t call"', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const form = page.getByTestId('outcome-form');

	await page.getByTestId('log-outcome').click();
	await expect(form).toBeVisible();
	await form.getByTestId('outcome-close').first().click();
	await expect(form).toHaveCount(0);
	await expect(page.getByTestId('log-outcome')).toBeFocused();

	await page.getByTestId('call-main').click();
	await expect(form).toBeVisible();
	await form.getByTestId('didnt-call').click();
	await expect(form).toHaveCount(0);
	await expect(page.getByTestId('log-outcome')).toBeFocused();
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 } });

	test('a dialog opened from the lead bar\'s "…" gives the focus back to "…"', async ({ page }) => {
		const p = mine()[1];
		await signInAs(page, f.rep_a.email);
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		const more = page.getByTestId('lead-bar').getByTestId('person-more');
		await more.click();
		await page.getByRole('menuitem', { name: 'Edit details' }).click();
		const dialog = page.getByRole('dialog', { name: `Edit ${p.name}` });
		await expect(dialog).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(dialog).toHaveCount(0);
		await expect(more).toBeFocused();
	});
});

test('Add a quick button is greyed, with the reason, while all six are chosen', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/statuses');
	await hydrated(page);
	const quick = page.getByTestId('quick-buttons');
	await expect(quick).toContainText('6 of 6');
	const add = quick.getByTestId('quick-add');
	await expect(add).toBeDisabled();
	await expect(add).toHaveAttribute('aria-describedby', 'quick-why');
	await expect(quick.locator('#quick-why')).toContainText('All six are chosen');

	await quick.getByRole('button', { name: 'Remove Call back from the quick buttons' }).click();
	await expect(quick).toContainText('5 of 6');
	await expect(add).toBeEnabled();
});

test('"Find number and email" is greyed while Apollo is not set up (the test stack has no key)', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.lead.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByRole('button', { name: /^More for / }).first().click();
	const item = page.getByRole('menuitem', { name: 'Find number and email (Apollo not set up)' });
	await expect(item).toBeVisible();
	await expect(item).toHaveAttribute('aria-disabled', 'true');
	await expect(page.getByRole('menuitem', { name: 'Find number and email', exact: true })).toHaveCount(0);
});
