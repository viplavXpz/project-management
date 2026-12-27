import { expect, test, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { openSaid, recordSaid } from './studio-helpers';

// Plan 8 H5: an Admin exports and erases a person's data (anonymisation). Every test starts from
// the test seed (Admin Asha, Lead Lena, client lead Riya on Alpha) and the decisions fixture.
test.use({ baseURL: WEB });

interface Seed {
	admin_email: string;
	lead_email: string;
	client_email: string;
	project_visible: string;
}
interface Fixture {
	plan_version: number | null;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

/** What the page sends from now on to an address matching `path`, other than GETs: a press that
 *  only says what is missing must send nothing (round-2, "tests changed" table). */
function writesTo(page: Page, path: RegExp): string[] {
	const seen: string[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && path.test(new URL(r.url()).pathname)) seen.push(`${r.method()} ${r.url()}`);
	});
	return seen;
}

async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

async function asNew(browser: Browser, email: string): Promise<Page> {
	const page = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(page, email);
	return page;
}

/** The plan is sent (fixture), then the Lead records Riya's confirmation with a note naming her
 *  (the same dialog as record-decisions.spec.ts). */
async function recordedNoteNamingRiya(page: Page): Promise<void> {
	const f = await page.request.post(`${API}/api/test/decisions-fixture`, {
		data: { project_id: seed.project_visible, state: 'sent' }
	});
	expect(f.ok()).toBeTruthy();
	const lead = await asNew(page.context().browser()!, seed.lead_email);
	await open(lead, `/projects/${seed.project_visible}`);
	await recordSaid(await openSaid(lead), [/^Yes to the plan/], 'Call', 'Riya agreed on the Monday call.');
	await lead.context().close();
}

async function riyaRow(page: Page) {
	await open(page, '/settings/people');
	return page.getByTestId('person-row').filter({ hasText: 'riya@kestrel.com' });
}

/** Personal data is one entry of the person's "..." menu. */
async function openPersonalData(page: Page, row: ReturnType<Page['getByTestId']>, name: string) {
	await row.getByRole('button', { name: `More for ${name}` }).click();
	await page.getByRole('menuitem', { name: 'Personal data' }).click();
}

test('admin_exports_a_persons_data', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	const row = await riyaRow(page);
	await openPersonalData(page, row, 'Riya');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Riya/);
	await expect(page.getByRole('link', { name: 'Staff', exact: true }).first()).toBeVisible();
	const [download] = await Promise.all([
		page.waitForEvent('download'),
		page.getByTestId('download-person-data').click()
	]);
	expect(download.suggestedFilename()).toMatch(/^person-data-.+\.json$/);
	expect(download.suggestedFilename()).not.toContain('Riya');
	const path = await download.path();
	const { readFile } = await import('node:fs/promises');
	const data = JSON.parse(await readFile(path!, 'utf8'));
	expect(data.sections.profile.email).toBe('riya@kestrel.com');
	expect(Object.keys(data.sections)).toEqual(
		expect.arrayContaining(['profile', 'project_memberships', 'notes_mentioning', 'audit_as_actor'])
	);
});

test('admin_erases_with_chosen_note_redacted', async ({ page }) => {
	await recordedNoteNamingRiya(page);
	await signInAs(page, seed.admin_email);
	const row = await riyaRow(page);
	await openPersonalData(page, row, 'Riya');
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('erase-person').click();
	const dialog = page.getByRole('dialog');
	await expect(dialog.getByTestId('erase-explainer')).toHaveText(
		'Their name and contact details are removed. Their comments and decisions stay, shown as Former client member. Backups keep the old details for about 65 days.'
	);
	// The Admin decides: nothing is ticked by default.
	const boxes = dialog.getByTestId('redact-note');
	await expect(boxes.first()).not.toBeChecked();
	// Pressed too soon, it says what is missing under each field and erases nothing (UI audit 23 Dec, no. 76).
	const erases = writesTo(page, /\/erase$/);
	await dialog.getByRole('button', { name: 'Erase their data' }).click();
	await expect(dialog.getByRole('alert')).toHaveText(['Write why, in 300 characters at most.', 'Type Riya exactly as it is written here.']);
	expect(erases, 'nothing was sent').toEqual([]);
	const users = (await (await page.request.get('/api/admin/users')).json()) as { email?: string }[];
	expect(users.some((u) => u.email === 'riya@kestrel.com'), 'Riya is not erased').toBe(true);
	await boxes.first().check();
	await dialog.getByTestId('erase-reason').fill('Asked by email on 1 Dec');
	await dialog.getByTestId('erase-confirm-name').fill('Riya');
	await dialog.getByRole('button', { name: 'Erase their data' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('toast').filter({ hasText: 'Former client member' })).toBeVisible();

	// The plan's recorded note now reads the replacement.
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByText(/Removed at the person's request on/).first()).toBeVisible();
	await expect(page.getByText('Riya agreed on the Monday call.')).toHaveCount(0);
	// The people list says so, and offers no reactivation.
	await open(page, '/settings/people');
	const after = page.getByTestId('person-row').filter({ hasText: 'Former client member' });
	await expect(after).toContainText(/data erased/i);
	await after.getByRole('button', { name: /More for/ }).click();
	await expect(page.getByRole('menuitem', { name: 'Reactivate' })).toHaveCount(0);
	await expect(page.getByRole('menuitem', { name: 'Personal data' })).toBeVisible();
});

test('history_shows_former_client_member', async ({ page, browser }) => {
	const f = await page.request.post(`${API}/api/test/decisions-fixture`, {
		data: { project_id: seed.project_visible, state: 'sent' }
	});
	expect(f.ok()).toBeTruthy();
	const fixture = (await f.json()) as Fixture;
	// Riya confirms in the portal herself.
	const riya = await asNew(browser, seed.client_email);
	const ok = await riya.request.post(`/api/projects/${seed.project_visible}/plan/confirm`, {
		data: { version: fixture.plan_version }
	});
	expect(ok.ok(), await ok.text()).toBeTruthy();

	await signInAs(page, seed.admin_email);
	const people = await page.request.get('/api/admin/users');
	const riyaId = ((await people.json()) as { id: string; email?: string }[]).find(
		(u) => u.email === 'riya@kestrel.com'
	)!.id;
	const erased = await page.request.post(`/api/admin/people/${riyaId}/erase`, {
		data: { confirm_name: 'Riya', reason: 'Asked by email', redact_notes: [] }
	});
	expect(erased.status()).toBe(204);

	const lead = await asNew(browser, seed.lead_email);
	// The studio project page's history (Plan 6 may move it to /projects/{id}/history).
	await open(lead, `/projects/${seed.project_visible}`);
	await expect(lead.getByText(/Former client member/).first()).toBeVisible();
	await expect(lead.getByText(/Riya/)).toHaveCount(0);
});

// Gate C-12: after an erasure, an Admin removes a note that names the person on its own.
test('admin_removes_one_note_after_erasure', async ({ page }) => {
	await recordedNoteNamingRiya(page);
	await signInAs(page, seed.admin_email);
	const people = await page.request.get('/api/admin/users');
	const riyaId = ((await people.json()) as { id: string; email?: string }[]).find(
		(u) => u.email === 'riya@kestrel.com'
	)!.id;
	const erased = await page.request.post(`/api/admin/people/${riyaId}/erase`, {
		data: { confirm_name: 'Riya', reason: 'Asked by email', redact_notes: [] }
	});
	expect(erased.status()).toBe(204);

	await open(page, `/settings/people/${riyaId}/data`);
	const notes = page.getByTestId('all-notes');
	await expect(notes).toContainText('Riya agreed on the Monday call.');
	await notes.getByTestId('remove-note').first().click();
	const dialog = page.getByRole('dialog');
	const redactions = writesTo(page, /\/redact$/);
	await dialog.getByRole('button', { name: 'Remove note' }).click();
	await expect(dialog.getByRole('alert')).toHaveText('Write why, in 300 characters at most.');
	expect(redactions, 'nothing was sent').toEqual([]);
	const kept = await (await page.request.get(`/api/admin/people/${riyaId}/privacy`)).text();
	expect(kept, 'the note is still there').toContain('Riya agreed on the Monday call.');
	await dialog.getByTestId('redact-reason').fill('Found after the erasure');
	await dialog.getByRole('button', { name: 'Remove note' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('toast').filter({ hasText: 'The note was removed.' })).toBeVisible();
	await expect(notes).toContainText(/Removed at the person's request on/);
	await expect(notes).not.toContainText('Riya agreed on the Monday call.');
});

test('lead_has_no_privacy_or_media_admin', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const users = await page.request.get('/api/admin/users');
	expect(users.status()).toBe(404);
	const any = '0190d6a2-0000-7000-8000-000000000000';
	for (const path of [
		`/api/admin/people/${any}/privacy`,
		`/api/admin/people/${any}/data-export`,
		`/api/admin/projects/${seed.project_visible}/media`
	]) {
		expect((await page.request.get(path)).status(), path).toBe(404);
	}
	expect(
		(await page.request.post(`/api/admin/projects/${seed.project_visible}/media/delete`, { data: { confirm_code: 'x' } })).status()
	).toBe(404);
	const res = await page.goto(`/settings/people/${any}/data`);
	expect(res?.status()).toBe(404);
});
