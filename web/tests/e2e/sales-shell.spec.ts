/**
 * Sales CRM Wave 0 (contract C6): the sales area's shell. A rep signs in and lands on Today with
 * their five tabs; the studio side is not there for them; a studio artist does not get the sales
 * area; the shell has no accessibility violations at desktop and phone width.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { itemName, mainNav, settingsItem } from './nav';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

interface Seed {
	artist_email: string;
}
let seed: Seed;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** The sidebar's items (UI redesign Part 1: the Sales and Sales team groups replace the tab row). */
async function expectItems(page: Page, labels: string[]) {
	const items = mainNav(page).getByRole('link');
	await expect(items).toHaveCount(labels.length);
	for (const [i, label] of labels.entries()) await expect(items.nth(i)).toHaveAccessibleName(itemName(label));
}

test('a rep signs in and lands on Today with the five tabs', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.rep_a.email);
	await page.goto('/');
	await expect(page).toHaveURL(/\/sales\/today$/);
	await hydrated(page);
	// Numbers is there for a rep too: they see their own (fix round P9), as "My numbers".
	await expectItems(page, ['Today', 'Inbox', 'Leads', 'Companies', 'My numbers']);
	await expect(mainNav(page).getByRole('link', { name: itemName('Today') })).toHaveAttribute('aria-current', 'page');
	await expect(page.getByRole('heading', { name: 'Today', level: 1 })).toBeVisible();
});

test('the sales lead sees every tab', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await expectItems(page, ['Today', 'Inbox', 'Leads', 'Companies', 'Team board', 'Numbers', 'Sent emails', 'Imports', 'Parked']);
	// Settings is the sidebar foot's, no longer a sales tab.
	await expect(settingsItem(page)).toBeVisible();
});

test('a rep gets the not-found page on the studio side', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.rep_a.email);
	await page.goto('/schedule');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('a studio artist gets the not-found page in the sales area', async ({ page, request }) => {
	await salesFixture(request);
	await signInAs(page, seed.artist_email);
	await page.goto('/sales/today');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	await page.goto('/');
	await hydrated(page);
	await expect(page.getByRole('link', { name: 'Sales' })).toHaveCount(0);
});

for (const width of [1280, 390]) {
	test(`the shell has no accessibility violations at ${width}px`, async ({ page, request }) => {
		const f = await salesFixture(request);
		await page.setViewportSize({ width, height: 900 });
		await signInAs(page, f.lead.email);
		await page.goto('/sales/today');
		await hydrated(page);
		const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => v.id)).toEqual([]);
	});
}
