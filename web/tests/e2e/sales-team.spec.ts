/**
 * Sales CRM lane H: the sales lead's views. The team board shows the reps and what needs
 * attention; the Numbers page cuts the same calls other ways; onboarding a company makes the
 * portal client and project and tells the studio. Written in Wave 1, run in Wave 2.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { localContext, localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

interface Seed {
	admin_email: string;
	artist_email: string;
}
let seed: Seed;
let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
	f = await salesFixture(request);
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** Make `n` of the rep's people late for a follow-up, as the rep would (through Lane A's status call). */
async function lateFollowUps(page: Page, personIds: string[]) {
	for (const id of personIds) {
		const res = await page.request.post(`/api/sales/people/${id}/status`, {
			data: { code: 'CB', follow_up_on: '2026-01-05' }
		});
		expect(res.ok(), await res.text()).toBeTruthy();
	}
}

test('the board shows the reps in a row each', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/team');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Team', level: 1 })).toBeVisible();
	const rows = page.getByTestId('board-row');
	await expect(rows).toHaveCount(2);
	await expect(rows.first()).toContainText('Ravi Rep');
	await expect(rows.nth(1)).toContainText('Rina Rep');
	await expect(rows.first().getByTestId('board-check')).toHaveText(/On track/);
});

test('a rep with too many late follow-ups is flagged @integration', async ({ page, browser }) => {
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id).slice(0, 6);
	await signInAs(page, f.rep_a.email);
	await lateFollowUps(page, mine.map((p) => p.id));
	const lead = await (await localContext(browser)).newPage();
	await signInAs(lead, f.lead.email);
	await lead.goto('/sales/team');
	await hydrated(lead);
	const row = lead.getByTestId('board-row').filter({ hasText: 'Ravi Rep' });
	await expect(row.getByTestId('board-check')).toHaveText(/Behind on follow-ups/);
	await expect(lead.getByTestId('board-alerts')).toBeVisible();
});

test('clicking a rep opens their day, read-only @integration', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/team');
	await hydrated(page);
	await page.getByRole('link', { name: 'Ravi Rep' }).click();
	await expect(page).toHaveURL(new RegExp(`/sales/today\\?rep=${f.rep_a.id}$`));
	await expect(page.getByText("You are viewing Ravi's day")).toBeVisible();
});

test('a row menu has cover for leave, move their leads and open their day, and no role', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/team');
	await hydrated(page);
	await page.getByRole('button', { name: 'More for Ravi Rep' }).click();
	await expect(page.getByRole('menuitem')).toHaveText(['Cover for leave', 'Move their leads to…', 'Open their day']);
	await page.keyboard.press('Escape');
	await expect(page.getByRole('combobox', { name: /Sales role/ })).toHaveCount(0);
});

test('cover for leave opens from the row menu and its list is on Team', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/team');
	await hydrated(page);
	await expect(page.getByTestId('day-covers')).toContainText('Nobody is covering for anyone');
	await page.getByRole('button', { name: 'More for Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Cover for leave' }).click();
	await expect(page.getByRole('dialog', { name: 'Cover for Ravi Rep' })).toBeVisible();
});

test('the numbers table changes with Cut by', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/numbers');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Numbers', level: 1 })).toBeVisible();
	await page.getByRole('combobox', { name: 'Cut by' }).click();
	await page.getByRole('option', { name: 'Rep' }).click();
	await expect(page).toHaveURL(/by=rep/);
	await expect(page.getByTestId('numbers-csv')).toHaveAttribute('href', /by=rep/);
});

test('a rep sees only their own numbers, without a cut', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await page.getByRole('navigation', { name: 'Sales' }).getByRole('link', { name: 'Numbers' }).click();
	await expect(page.getByRole('heading', { name: 'Numbers', level: 1 })).toBeVisible();
	await expect(page.getByRole('combobox', { name: 'Cut by' })).toHaveCount(0);
	await expect(page.getByTestId('numbers-csv')).toHaveCount(0);
});

test('a rep cannot open Team', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/team');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByRole('navigation', { name: 'Sales' }).getByRole('link', { name: 'Team' })).toHaveCount(0);
});

/** Whether the tab named `label` shows whole inside the tab row (not under its faded edge). */
async function inRow(page: Page, label: string) {
	const nav = page.getByRole('navigation', { name: 'Sales' });
	const row = (await nav.boundingBox())!;
	const tab = (await nav.getByRole('link', { name: label, exact: true }).boundingBox())!;
	return tab.x >= row.x && tab.x + tab.width <= row.x + row.width;
}

test('at phone width the tabs that do not fit are hinted, and the open one shows', async ({ page }) => {
	// QA I4: at 390 px Team, Numbers, Imports, Parked and Settings were off-screen with no hint.
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.lead.email);
	await page.goto('/sales/today');
	await hydrated(page);
	const nav = page.getByRole('navigation', { name: 'Sales' });
	await expect(nav.getByRole('link')).toHaveText(['Today', 'Inbox', 'People', 'Companies', 'Team', 'Numbers', 'Imports', 'Parked', 'Settings'].map((l) => new RegExp(`^${l}`)));
	// More to the right: that edge fades.
	await expect(nav).toHaveAttribute('data-more-right', '');
	await expect(nav).not.toHaveAttribute('data-more-left', /.*/);
	expect(await nav.evaluate((n) => getComputedStyle(n).maskImage)).toContain('gradient');
	expect(await inRow(page, 'Settings')).toBe(false);
	// Opening a page at the far end brings its tab into view; now the start fades.
	await page.goto('/sales/settings');
	await hydrated(page);
	await expect.poll(() => inRow(page, 'Settings')).toBe(true);
	await expect(nav).toHaveAttribute('data-more-left', '');
	// And back by the tabs themselves.
	await nav.getByRole('link', { name: 'Team', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Team', level: 1 })).toBeVisible();
	await expect.poll(() => inRow(page, 'Team')).toBe(true);
	// At desktop width every tab fits: no fade.
	await page.setViewportSize({ width: 1280, height: 800 });
	await expect(nav).not.toHaveAttribute('data-more-left', /.*/);
	await expect(nav).not.toHaveAttribute('data-more-right', /.*/);
});

test('at phone width the total carries its labels', async ({ page }) => {
	// QA I6: the Total card showed bare numbers (4, 1, 0, 0%…).
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/sales/numbers');
	await hydrated(page);
	const total = page.getByTestId('numbers-total');
	await expect(total).toBeVisible();
	const cells = total.locator('td.num');
	await expect(cells).toHaveCount(9);
	const labels = await cells.evaluateAll((tds) => tds.map((td) => getComputedStyle(td, '::before').content));
	expect(labels).toEqual(['Dials', 'People called', 'Pick-ups', 'Pick-up rate', 'Talk time', 'Meetings', 'Discovery calls', 'Onboarded', 'Not going ahead'].map((l) => `"${l}"`));
	await expect(cells.nth(6)).toHaveText('1'); // Discovery calls
});

test('onboarding a company makes the project and an Admin sees the notice @integration', async ({ page, browser }) => {
	const company = f.companies.find((c) => c.owner_id === f.rep_a.id)!;
	const person = f.people.find((p) => p.company_id === company.id)!;
	await signInAs(page, f.rep_a.email);
	// The contact has had the discovery call.
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.goto(`/sales/companies/${company.id}`);
	await hydrated(page);
	await page.getByTestId('onboard-button').click();
	const dialog = page.getByRole('dialog', { name: `Mark ${company.name} onboarded` });
	await dialog.getByLabel('Project name').fill('Launch film');
	await dialog.getByRole('button', { name: 'Mark onboarded' }).click();
	await expect(page.getByTestId('onboarded')).toContainText('Onboarded');

	const admin = await (await localContext(browser)).newPage();
	await signInAs(admin, seed.admin_email);
	await admin.goto('/notifications');
	await hydrated(admin);
	await expect(admin.getByText(`Sales onboarded ${company.name}. Set up the project.`)).toBeVisible();
});

test('choosing Company onboarded on the person page opens onboarding, not a plain status', async ({ page }) => {
	const company = f.companies.find((c) => c.owner_id === f.rep_a.id)!;
	const person = f.people.find((p) => p.company_id === company.id)!;
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.goto(`/sales/people/${person.id}`);
	await hydrated(page);
	// The status is set through the outcome form (Log an outcome); statuses are shown by name.
	await page.getByTestId('log-outcome').click();
	await pickOption(page.getByTestId('outcome-form').getByTestId('status-more'), 'Company onboarded');
	const dialog = page.getByRole('dialog', { name: `Mark ${company.name} onboarded` });
	await expect(dialog).toBeVisible();
	await dialog.getByLabel('Project name').fill('Launch film');
	await dialog.getByRole('button', { name: 'Mark onboarded' }).click();
	// Saved: the dialog (titled "Mark … onboarded", the same words) closes, the toast says so.
	await expect(dialog).toHaveCount(0);
	await expect(page.getByText(`${company.name} onboarded`, { exact: true })).toBeVisible();
	await expect
		.poll(async () => ((await (await page.request.get(`/api/sales/people/${person.id}`)).json()) as { status: string }).status)
		.toBe('CO');
});

for (const path of ['/sales/team', '/sales/numbers']) {
	for (const width of [1280, 390]) {
		test(`${path} has no accessibility violations at ${width}px`, async ({ page }) => {
			await page.setViewportSize({ width, height: 900 });
			await signInAs(page, f.lead.email);
			await page.goto(path);
			await hydrated(page);
			const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
			expect(axe.violations.map((v) => v.id)).toEqual([]);
		});
	}
}
