/**
 * Sales CRM lane H: the sales lead's views. The team board shows the reps and what needs
 * attention; the Numbers page cuts the same calls other ways; onboarding a company makes the
 * portal client and project and tells the studio. Written in Wave 1, run in Wave 2.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { goTo, itemName, mainNav } from './nav';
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
	// UX 7.1: a rep far behind on calls for the hour is flagged (the fixture's reps have made none,
	// so whether they are behind depends on the time of day the test runs).
	await expect(rows.first().getByTestId('board-check')).toHaveText(/Nothing flagged|On track|Behind on calls/);
});

test('the board has the columns Called, Pick-up, Meetings and Check (finding 14)', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/team');
	await hydrated(page);
	// UX 7.3: each measure says its time window.
	await expect(page.getByTestId('list-columns').locator('.col')).toHaveText(['Rep', 'Called', 'Pick-up (3 days)', 'Meetings (week)', 'Check', '']);
	const row = page.getByTestId('board-row').filter({ hasText: 'Ravi Rep' });
	await expect(row.locator('.detail')).toHaveText(/\d+ of \d+\s*$/);
	await expect(row.locator('.next')).toHaveText(/\d+%$/);
	await expect(row.locator('.date')).toHaveText(/\d+$/);
	// The heading row's labels sit over their cells.
	const heads = await page.getByTestId('list-columns').locator('.col').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().left)));
	const cells = await row.locator('.detail, .next, .date').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().left)));
	expect(cells).toEqual(heads.slice(1, 4));
});

test('a rep with too many late next actions is flagged @integration', async ({ page, browser }) => {
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id).slice(0, 6);
	await signInAs(page, f.rep_a.email);
	await lateFollowUps(page, mine.map((p) => p.id));
	const lead = await (await localContext(browser)).newPage();
	await signInAs(lead, f.lead.email);
	await lead.goto('/sales/team');
	await hydrated(lead);
	const row = lead.getByTestId('board-row').filter({ hasText: 'Ravi Rep' });
	// UX 7.1: it may also be behind on calls; the follow-ups are named either way.
	await expect(row.getByTestId('board-check')).toHaveText(/[Bb]ehind on next actions/);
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
	await expect(page.getByTestId('day-covers')).toContainText('nobody is covering for anyone');
	await page.getByRole('button', { name: 'More for Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Cover for leave' }).click();
	await expect(page.getByRole('dialog', { name: 'Cover for Ravi Rep' })).toBeVisible();
});

/** Today in India, as the page counts it. */
const istDay = () => new Date(Date.now() + 5.5 * 3_600_000).toISOString().slice(0, 10);

/** One call by rep A (a status set by hand counts as one). */
async function oneCall(page: Page) {
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await signInAs(page, f.lead.email);
}

test('an exact period shows the team totals and a line per rep', async ({ page }) => {
	await oneCall(page);
	await page.goto(`/sales/numbers?from=${istDay()}&to=${istDay()}`);
	await hydrated(page);
	await expect(page.getByTestId('tile-calls').locator('dd').first()).toHaveText('1');
	await expect(page.getByTestId('rep-line').filter({ hasText: 'Ravi Rep' })).toBeVisible();
	await expect(page.getByTestId('rep-table')).toContainText('Results');
	await expect(page.getByTestId('numbers-trend-chart')).toBeVisible();
	await expect(page.getByTestId('numbers-approximate')).toHaveCount(0);
	await expect(page.getByTestId('numbers-cut-note')).toHaveCount(0);
	await expect(page.getByTestId('numbers-csv')).toHaveAttribute('href', new RegExp(`report\\.csv\\?from=${istDay()}&to=${istDay()}`));
});

test('a period before 14 Dec shows only the approximate months', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/numbers?from=2026-11-01&to=2026-11-30');
	await hydrated(page);
	const old = page.getByTestId('numbers-approximate');
	await expect(old.getByRole('heading', { name: 'Before 14 Dec — from lead statuses, approximate' })).toBeVisible();
	await expect(old).toContainText('when the lead was last worked');
	await expect(page.getByTestId('numbers-exact')).toHaveCount(0);
});

test('a period crossing 14 Dec shows the exact part first, then the approximate one', async ({ page }) => {
	await oneCall(page);
	await page.goto(`/sales/numbers?from=2026-12-01&to=${istDay()}`);
	await hydrated(page);
	await expect(page.getByTestId('numbers-cut-note')).toHaveText('Calls and outcomes are recorded from 14 Dec.');
	const exact = (await page.getByTestId('numbers-exact').boundingBox())!;
	const old = (await page.getByTestId('numbers-approximate').boundingBox())!;
	expect(exact.y).toBeLessThan(old.y);
});

test('the calls breakdown changes with Cut by', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/numbers');
	await hydrated(page);
	await page.getByTestId('numbers-view-calls').click();
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Numbers', level: 1 })).toBeVisible();
	await pickOption(page.getByTestId('numbers-cut'), 'By rep');
	await expect(page).toHaveURL(/by=rep/);
	await expect(page.getByTestId('numbers-csv')).toHaveAttribute('href', /by=rep/);
});

test('a rep sees only their own numbers, without a cut', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await goTo(page, 'My numbers');
	await expect(page.getByRole('heading', { name: 'My numbers', level: 1 })).toBeVisible();
	await expect(page.getByTestId('numbers-cut')).toHaveCount(0);
	await expect(page.getByTestId('numbers-csv')).toHaveCount(0);
	await expect(page.getByTestId('report-text')).toContainText('Calls Dialed : 0');
	await expect(page.getByTestId('report-copy')).toBeVisible();
});

test('a rep cannot open Team', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/team');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(mainNav(page).getByRole('link', { name: itemName('Team') })).toHaveCount(0);
});

test('at phone width the lead reaches Team, Numbers and Settings through the bottom bar and More', async ({ page }) => {
	// QA I4 (the sales tab row hid Team, Numbers, Imports, Parked and Settings off-screen) is the
	// sidebar's now: a phone has the bottom bar's first three items and More for the rest.
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.lead.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await goTo(page, 'Team');
	await expect(page.getByRole('heading', { name: 'Team', level: 1 })).toBeVisible();
	await goTo(page, 'Numbers');
	await expect(page.getByRole('heading', { name: 'Numbers', level: 1 })).toBeVisible();
	await goTo(page, 'Statuses', { area: 'Settings' });
	await expect(page.getByRole('heading', { name: 'Statuses', level: 1 })).toBeVisible();
});

test('at phone width a rep row keeps a gap between each label and its number', async ({ page }) => {
	// Area review: "Called2 of 50" ran together; a flex cell drops a trailing space.
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.lead.email);
	await page.goto('/sales/team');
	await hydrated(page);
	const row = page.getByTestId('board-row').first();
	await expect(row).toBeVisible();
	const gaps = await row.locator('.what').evaluateAll((spans) =>
		spans.map((span) => {
			const number = span.nextSibling as Text;
			const r = document.createRange();
			r.selectNodeContents(number);
			return Math.round(r.getBoundingClientRect().left - span.getBoundingClientRect().right);
		})
	);
	expect(gaps).toHaveLength(3);
	for (const g of gaps) expect(g).toBeGreaterThanOrEqual(3);
});

test('at phone width the total carries its labels', async ({ page }) => {
	// QA I6: the Total card showed bare numbers (4, 1, 0, 0%…).
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	// The table is the sales manager's; a rep has their own dashboard.
	await signInAs(page, f.lead.email);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/sales/numbers?view=calls');
	await hydrated(page);
	// A single week is one row: the Total repeats it, so it is not drawn (screen review 09). The row
	// carries the same labels.
	const total = page.getByTestId('numbers-row').first();
	await expect(total).toBeVisible();
	const cells = total.locator('td.num');
	const labels = () => cells.evaluateAll((tds) => tds.map((td) => getComputedStyle(td, '::before').content));
	// The four numbers that judge a rep; the others are under Columns.
	await expect(cells).toHaveCount(4);
	expect(await labels()).toEqual(['Calls', 'Pick-ups', 'Pick-up rate', 'Meetings'].map((l) => `"${l}"`));
	await page.getByTestId('numbers-columns').click();
	await page.getByRole('checkbox', { name: 'Discovery calls' }).check();
	await expect(cells).toHaveCount(5);
	expect((await labels())[4]).toBe('"Discovery calls"');
	await expect(cells.nth(4)).toHaveText('1');
});

test('onboarding a company makes the project and an Admin sees the notice @integration', async ({ page, browser }) => {
	// A company has no owner since 15 Dec: take the company of one of rep A's people.
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	const company = f.companies.find((c) => c.id === person.company_id)!;
	await signInAs(page, f.rep_a.email);
	// The contact has had the discovery call.
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.goto(`/companies/${company.id}`);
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
	// A company has no owner since 15 Dec: take the company of one of rep A's people.
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	const company = f.companies.find((c) => c.id === person.company_id)!;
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

for (const path of ['/sales/team', '/sales/numbers', '/sales/numbers?view=calls']) {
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
