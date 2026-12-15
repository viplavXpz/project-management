/**
 * One company record (15 Dec): a prospect and a client are the same company, on one page,
 * `/companies/{id}`. Written with the screens, not run yet. A Lead Artist opens a client and sees
 * Projects only; a rep onboards their prospect and the address keeps its id with "Client since";
 * the sales lead merges a duplicate and the removed company's address answers Not found; the old
 * addresses land on the new ones.
 *
 * From web/:  npx playwright test companies
 */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let seed: { admin_email: string; lead_email: string; project_visible: string };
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

/** The id of a client the caller can see, by name (the New project list reads the same endpoint). */
async function clientId(page: Page, name: string): Promise<string> {
	const res = await page.request.get(`/api/companies?stage=client&q=${encodeURIComponent(name)}`);
	expect(res.ok(), await res.text()).toBeTruthy();
	const items = (await res.json()).items as { id: string; name: string }[];
	const found = items.find((c) => c.name === name);
	expect(found, `a client called ${name}`).toBeTruthy();
	return found!.id;
}

test('a Lead Artist opens a client and sees its projects, with no Sales and no People', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const id = await clientId(page, 'Kestrel Films');
	await page.goto(`/companies/${id}`);
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Kestrel Films', level: 1 })).toBeVisible();
	await expect(page.getByTestId('company-stage')).toContainText('Client since');
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await expect(page.getByTestId('company-project').first()).toBeVisible();
	await expect(page.getByRole('heading', { name: 'Sales', exact: true })).toHaveCount(0);
	// The People list's heading carries its count ("People 4").
	await expect(page.getByRole('heading', { name: /^People( \d+)?$/ })).toHaveCount(0);
	// The studio reader's rows open the project.
	await expect(page.getByTestId('company-project').first().getByRole('link')).toHaveAttribute('href', /^\/projects\//);
});

test('a rep onboards their prospect: the address keeps its id and the page says "Client since"', async ({ page }) => {
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	const company = f.companies.find((c) => c.id === person.company_id)!;
	await signInAs(page, f.rep_a.email);
	// The contact has had the discovery call.
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();

	await page.goto(`/companies/${company.id}`);
	await hydrated(page);
	await expect(page.getByTestId('company-stage')).toHaveText('Prospect');
	await expect(page.getByRole('heading', { name: /^People( \d+)?$/ })).toBeVisible();
	await expect(page.getByRole('heading', { name: 'Sales', exact: true })).toBeVisible();
	// A rep sees no "Who can sign in".
	await expect(page.getByRole('heading', { name: 'Who can sign in' })).toHaveCount(0);

	await page.getByTestId('onboard-button').click();
	const dialog = page.getByRole('dialog', { name: `Mark ${company.name} onboarded` });
	await dialog.getByLabel('Project name').fill('Launch film');
	await dialog.getByRole('button', { name: 'Mark onboarded' }).click();

	await expect(page).toHaveURL(new RegExp(`/companies/${company.id}$`));
	await expect(page.getByTestId('company-stage')).toContainText('Client since');
	// The rep's Projects row is one line with no link.
	const row = page.getByTestId('company-project').first();
	await expect(row).toContainText('Launch film · Setting up');
	await expect(row.getByRole('link')).toHaveCount(0);
});

test('the sales lead merges a duplicate, and the removed company\'s address answers Not found', async ({ page }) => {
	// Two reps each added a prospect called Twin Films. Prospects may share a name (imports make
	// them); the sales Add company refuses a name another rep holds (with_sales_team), so they are
	// made through POST /api/companies as prospects.
	const mk = async (email: string) => {
		await signInAs(page, email);
		const res = await page.request.post('/api/companies', { data: { name: 'Twin Films', as_client: false } });
		expect(res.ok(), await res.text()).toBeTruthy();
		return (await res.json()).id as string;
	};
	const first = await mk(f.rep_a.email);
	const second = await mk(f.rep_b.email);

	await signInAs(page, f.lead.email);
	await page.goto('/sales/companies');
	await hydrated(page);
	const dupes = page.getByTestId('duplicates');
	await expect(dupes).toContainText('Possible duplicates');
	const group = dupes.getByTestId('duplicate-group').filter({ hasText: 'Twin Films' });
	// The button reads "Merge…" and is named for the group ("Merge Twin Films").
	await group.getByRole('button', { name: 'Merge Twin Films' }).click();
	const dialog = page.getByRole('dialog', { name: /^Merge Twin Films into Twin Films$/ });
	await expect(dialog).toContainText("Twin Films's people, projects and sign-in people move to Twin Films. Twin Films is removed. This cannot be undone.");
	await dialog.getByRole('button', { name: 'Merge' }).click();
	await expect(dialog).toBeHidden();

	// Exactly one of the two is left: the server keeps the client, else the oldest (the first made).
	const open = async (id: string) => (await page.request.get(`/api/companies/${id}`)).status();
	expect([await open(first), await open(second)].sort()).toEqual([200, 404]);
	const gone = (await open(first)) === 404 ? first : second;
	await page.goto(`/companies/${gone}`);
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('the old addresses land on the new ones', async ({ page }) => {
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	// The old company page keeps its query string.
	await page.goto(`/sales/companies/${person.company_id}?from=bookmark`);
	await expect(page).toHaveURL(new RegExp(`/companies/${person.company_id}\\?from=bookmark$`));

	// Clients: each name leads to its page.
	await signInAs(page, seed.admin_email);
	await page.goto('/settings/clients');
	await hydrated(page);
	await page.getByTestId('company-row').filter({ hasText: 'Kestrel Films' }).getByRole('link', { name: 'Kestrel Films' }).click();
	await expect(page).toHaveURL(/\/companies\/[0-9a-f-]{36}$/);
	await expect(page.getByRole('heading', { name: 'Who can sign in' })).toBeVisible();
});
