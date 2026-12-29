/**
 * The sales lead's two shortcuts of 29 Dec: looking at a rep's day from Today ("Viewing: Me"), and
 * the "India | International" tabs on Leads and Companies. A rep gets neither.
 *
 * From web/:  npx playwright test sales-today-markets
 */
import { expect, test, type Page } from '@playwright/test';
import { call, hydrated } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, viewport: { width: 1366, height: 768 } });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

test("the sales lead picks a rep's day on Today, and comes back to their own", async ({ page }) => {
	await signInAs(page, f.lead.email);
	await open(page, '/sales/today');
	await page.getByRole('button', { name: 'Viewing: Me' }).click();
	await page.getByRole('menuitem', { name: 'Ravi Rep' }).click();
	await expect(page).toHaveURL(new RegExp(`rep=${f.rep_a.id}`));
	await expect(page.getByTestId('today-viewing')).toContainText("Ravi's day. Read only.");
	await expect(page.getByRole('button', { name: 'Viewing: Ravi Rep' })).toBeVisible();
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	await expect(page.getByTestId('start-calling')).toHaveCount(0);
	await expect(page.getByTestId('row-call')).toHaveCount(0);
	// A name opens the lead's own page, not the rep's calling queue.
	const name = page.locator('[role="gridcell"][data-col="name"] a').first();
	await expect(name).toHaveAttribute('href', /^\/sales\/people\/[0-9a-f-]+$/);

	await page.getByRole('button', { name: 'Viewing: Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Me', exact: true }).click();
	await expect(page).toHaveURL(/\/sales\/today$/);
	await expect(page.getByTestId('today-viewing')).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Viewing: Me' })).toBeVisible();
});

test('a rep has no picker and no market tabs', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await open(page, '/sales/today');
	await expect(page.getByRole('button', { name: /^Viewing:/ })).toHaveCount(0);
	await open(page, '/sales/people');
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	await expect(page.getByTestId('market-india')).toHaveCount(0);
});

/** One lead of rep A made International, through the API as the signed-in sales lead. */
async function oneAbroad(page: Page) {
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	// Rina works International, so a lead she takes may go there.
	const rina = await call(page, 'PUT', `/api/sales/reps/${f.rep_b.id}/day`, {
		day: { target: 50, working_days: [1, 2, 3, 4, 5, 6, 7], time_zone: 'Europe/London' },
		takes: {},
		away: [],
		market: 'international'
	});
	expect(rina.status, rina.text).toBe(200);
	const r = await call(page, 'POST', `/api/sales/people/${lead.id}/market`, { market: 'international', to: f.rep_b.id });
	expect(r.status, r.text).toBe(200);
	return lead;
}

test('Leads: a tab per market, kept in the address, with Select all and the CSV inside it', async ({ page }) => {
	await signInAs(page, f.lead.email);
	const abroad = await oneAbroad(page);
	const all = f.people.length;
	await open(page, '/sales/people');
	const india = page.getByTestId('market-india');
	const intl = page.getByTestId('market-international');
	await expect(india).toHaveAttribute('aria-pressed', 'true');
	await expect(india).toHaveText(`India · ${all - 1}`);
	await expect(intl).toHaveText('International · 1');

	await page.getByTestId('pick-row').first().check();
	await expect(page.getByTestId('bulk-count')).toHaveText('1 selected');
	await intl.click();
	await expect(page.getByTestId('bulk-count')).toHaveCount(0);
	await expect(page).toHaveURL(/\?market=international$/);
	await expect(page.getByTestId('table-row')).toHaveCount(1);
	await expect(page.getByRole('link', { name: abroad.name })).toBeVisible();

	await page.getByTestId('people-menu').click();
	const asked = page.waitForRequest((r) => r.url().includes('/api/sales/people/export'));
	await page.getByRole('menuitem', { name: 'Download these rows (CSV)' }).click();
	expect(decodeURIComponent((await asked).url())).toContain('f=market:any_of:international');

	await page.reload();
	await hydrated(page);
	await expect(intl).toHaveAttribute('aria-pressed', 'true');

	// An old filter link opens the matching tab, with no chip of its own.
	await open(page, '/sales/people?f=market:any_of:international');
	await expect(intl).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByTestId('table-row')).toHaveCount(1);
	await expect(page.getByTestId('filter-remove')).toHaveCount(0);

	// The search narrows both counts.
	await page.getByTestId('people-search').fill(abroad.name);
	await expect(india).toHaveText('India · 0');
});

test('Companies: tabs, a company of both markets in both, one with no lead under India', async ({ page }) => {
	await signInAs(page, f.lead.email);
	const abroad = await oneAbroad(page);
	const company = f.companies.find((c) => c.id === abroad.company_id)!;
	const mates = f.people.filter((p) => p.company_id === company.id).length;
	const made = await call(page, 'POST', '/api/sales/companies', { name: 'Nobody Yet Studios', add_anyway: true });
	expect(made.ok, made.text).toBeTruthy();
	await open(page, '/sales/companies');
	const link = (n: string) => page.getByRole('link', { name: n, exact: true });
	await expect(page.getByTestId('market-india')).toHaveAttribute('aria-pressed', 'true');
	await expect(link('Nobody Yet Studios')).toBeVisible();
	if (mates > 1) await expect(link(company.name)).toBeVisible();
	await page.getByTestId('market-international').click();
	await expect(page).toHaveURL(/\?market=international$/);
	await expect(page.getByTestId('market-international')).toHaveText('International · 1');
	await expect(link(company.name)).toBeVisible();
	await expect(link('Nobody Yet Studios')).toHaveCount(0);
});
