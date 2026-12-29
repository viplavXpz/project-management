/**
 * Add lead, refreshed (17 Dec 2026, ux-review/outdated-17-dec): what the lead page shows, saved in
 * one go. A rep's own adds are theirs (no Rep, no List, no Apollo); the sales lead picks the rep
 * (default: nobody yet) and the list. From a lead page the page stays, with an "Open" link.
 * Apollo is never called: the tick is only checked for not being offered to a rep.
 */
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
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

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** A day well ahead, so "today" never gets in the way. */
const LATER = '2030-03-29';

async function openAddLead(page: Page) {
	await page.goto('/sales/people');
	await hydrated(page);
	await page.getByTestId('add-person').click();
	const dialog = page.getByRole('dialog', { name: 'Add a lead' });
	await expect(dialog).toBeVisible();
	return dialog;
}

/** The lead's detail as the signed-in person sees it. */
async function leadOf(page: Page, id: string) {
	const res = await page.request.get(`/api/sales/people/${id}`);
	expect(res.ok()).toBeTruthy();
	return (await res.json()) as Record<string, unknown> & { phones: { e164: string; is_main: boolean }[] };
}

const idInUrl = (page: Page) => page.url().match(/\/sales\/people\/([0-9a-f-]{36})/)?.[1] ?? '';

test('a rep adds a whole lead, with a new company, in one go', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	const dialog = await openAddLead(page);
	await expect(dialog).toContainText('It will be your lead.');
	// The sales lead's fields are not a rep's.
	await expect(dialog.getByTestId('new-rep')).toHaveCount(0);
	await expect(dialog.getByTestId('new-apollo')).toHaveCount(0);

	await dialog.getByTestId('new-name').fill('Priya Shah');
	await dialog.getByTestId('new-company').fill('Nordwind Studio E2E');
	await expect(dialog.getByTestId('new-company-facts')).toBeVisible();
	await dialog.getByTestId('new-company-website').fill('nordwind-e2e.example');
	await dialog.getByTestId('new-company-location').fill('Hamburg, Germany');
	await dialog.getByLabel('Job title').fill('Head of Marketing');
	// A mobile: a landline is refused since 23 Dec (only mobiles can be called).
	await dialog.getByTestId('new-phone').fill('+49 151 2345 6789');
	await dialog.getByTestId('add-another-number').click();
	await dialog.getByTestId('new-phone-more').fill('98765 07777');
	await dialog.getByTestId('new-email').fill('priya@nordwind-e2e.example');
	await dialog.getByTestId('new-linkedin').fill('https://www.linkedin.com/in/priya-e2e');
	// Next action: Do and Waiting for appear once there is a day.
	await expect(dialog.getByText('With no next action they join New leads in Today.')).toBeVisible();
	await pickDate(dialog.getByLabel('Next action day').first(), LATER);
	await dialog.getByTestId('next-do-email').click();
	await expect(dialog.getByTestId('next-do-email')).toHaveAttribute('aria-pressed', 'true');
	await dialog.getByTestId('new-note').fill('Met at the Hamburg design fair.');
	await dialog.getByText('More details').click();
	await dialog.getByTestId('new-location').fill('Hamburg, Germany');
	await dialog.getByTestId('new-source').fill('Referral');
	await expect(dialog.getByTestId('new-list')).toHaveCount(0);
	await dialog.getByTestId('new-save').click();

	await expect(page.getByRole('heading', { name: 'Priya Shah', level: 1 })).toBeVisible();
	const id = idInUrl(page);
	const lead = await leadOf(page, id);
	expect(lead.company_name).toBe('Nordwind Studio E2E');
	expect(lead.data_source).toBe('Referral');
	expect(lead.linkedin_url).toBe('https://www.linkedin.com/in/priya-e2e');
	expect(lead.follow_up_on).toBe(LATER);
	expect(lead.follow_up_action).toBe('email');
	expect(lead.phones.map((p) => p.is_main)).toEqual([true, false]);
	// The note is the brief's Last note.
	await expect(page.getByText('Met at the Hamburg design fair.').first()).toBeVisible();
	// It is the rep's own lead (a rep is not told rep ids: the sales lead reads it).
	await signInAs(page, f.lead.email);
	expect((await leadOf(page, id)).owner_id).toBe(f.rep_a.id);
});

test('the sales lead gives a new lead to a rep and a list; left alone it stays in the pool', async ({ page }) => {
	await signInAs(page, f.lead.email);
	const reps = ((await (await page.request.get('/api/sales/reps')).json()) as { reps: { user_id: string; name: string }[] }).reps;
	const ravi = reps.find((r) => r.user_id === f.rep_a.id)!;
	const lists = ((await (await page.request.get('/api/sales/lists')).json()) as { items: { id: string; name: string }[] }).items;
	const hot = lists.find((l) => l.id === f.lists.hot)!;

	const dialog = await openAddLead(page);
	await expect(dialog).not.toContainText('It will be your lead.');
	await expect(dialog.getByTestId('new-rep')).toContainText('Nobody yet');
	await dialog.getByTestId('new-name').fill('Arjun Mehta');
	await pickOption(dialog.getByTestId('new-rep'), ravi.name);
	await dialog.getByText('More details').click();
	await pickOption(dialog.getByTestId('new-list'), hot.name);
	await dialog.getByTestId('new-save').click();
	await expect(page.getByRole('heading', { name: 'Arjun Mehta', level: 1 })).toBeVisible();
	const given = await leadOf(page, idInUrl(page));
	expect(given.owner_id).toBe(f.rep_a.id);
	expect(given.list_id).toBe(f.lists.hot);
	expect(given.data_source).toBe('Added by hand');

	const again = await openAddLead(page);
	await again.getByTestId('new-name').fill('Pool Lead');
	await again.getByTestId('new-save').click();
	await expect(page.getByRole('heading', { name: 'Pool Lead', level: 1 })).toBeVisible();
	expect((await leadOf(page, idInUrl(page))).owner_id ?? null).toBeNull();
});

test('a number you already have is said at the number, with the lead to open', async ({ page }) => {
	const mine = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const dialog = await openAddLead(page);
	await dialog.getByTestId('new-name').fill('Same Number');
	await dialog.getByTestId('new-phone').fill(mine.phone);
	await dialog.getByTestId('new-save').click();
	await expect(dialog.getByText('You already have this lead.')).toBeVisible();
	await expect(dialog.getByTestId('open-existing')).toHaveAttribute('href', `/sales/people/${mine.id}`);
});

test('from a lead page the page stays, and the toast opens the new lead', async ({ page }) => {
	const mine = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${mine.id}`);
	await hydrated(page);
	await page.getByRole('button', { name: `More for ${mine.name}` }).click();
	await page.getByRole('menuitem', { name: /^Add lead at / }).click();
	const dialog = page.getByRole('dialog', { name: /^Add a lead at / });
	// The company is fixed: not asked.
	await expect(dialog.getByTestId('new-company')).toHaveCount(0);
	await dialog.getByTestId('new-name').fill('Kavya Rao');
	await dialog.getByTestId('new-save').click();
	await expect(dialog).toHaveCount(0);
	await expect(page.getByRole('heading', { name: mine.name, level: 1 })).toBeVisible();
	const open = page.getByTestId('toast').filter({ hasText: 'Kavya Rao added' }).getByTestId('toast-link');
	await expect(open).toHaveText('Open');
	await open.click();
	await expect(page.getByRole('heading', { name: 'Kavya Rao', level: 1 })).toBeVisible();
});

test('a landline is refused in plain words and nothing is saved', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	const dialog = await openAddLead(page);
	await dialog.getByTestId('new-name').fill('Landline Only');
	await dialog.getByTestId('new-phone').fill('080 4123 4567');
	await dialog.getByTestId('new-save').click();
	await expect(dialog).toContainText('This is a landline or customer-care number.');
	await expect(dialog).toBeVisible();
});
