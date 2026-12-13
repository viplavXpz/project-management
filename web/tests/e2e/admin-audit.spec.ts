/**
 * The Admin audit viewer (Plan 8 H2): `/settings/audit` with the "Recorded for the client" and
 * source filters. The seed: Admin Asha, Lead Lena, client lead Riya (on KES-1 "Alpha").
 * `POST /api/test/decisions-fixture` brings Alpha to a state where the Lead can record the
 * client's confirmation through her own API session (the recorded row carries the note).
 */
import { expect, test, type APIRequestContext, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 300_000 });

interface Seed {
	admin_email: string;
	lead_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

const projectApi = () => `/api/projects/${seed.project_visible}`;

function todayIst(): string {
	return new Date(Date.now() + 330 * 60_000).toISOString().slice(0, 10);
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

async function leadPage(browser: Browser): Promise<Page> {
	const page = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(page, seed.lead_email);
	return page;
}

/** The Lead records the client's confirmation of the sent plan, with a note. */
async function recordConfirmation(req: APIRequestContext, note: string) {
	const fx = await req.post('/api/test/decisions-fixture', {
		data: { project_id: seed.project_visible, state: 'sent' }
	});
	expect(fx.ok(), `decisions fixture: ${await fx.text()}`).toBeTruthy();
	const { plan_version } = (await fx.json()) as { plan_version: number };
	const ms = (await (await req.get(`${projectApi()}/milestones`)).json()) as {
		id: string;
		kind: string;
		agreed_date: string | null;
		planned_end: string;
	}[];
	const dates = ms
		.filter((m) => m.kind !== 'internal')
		.map((m) => ({ milestone_id: m.id, due_date: m.agreed_date ?? m.planned_end }));
	const res = await req.post(`${projectApi()}/plan/record-confirmation`, {
		data: { version: plan_version, dates, agreed: { via: 'call', agreed_on: todayIst(), note } }
	});
	expect(res.status(), `record confirmation: ${await res.text()}`).toBe(200);
}

test('admin_filters_recorded_for_client @ci', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	await recordConfirmation(lead.request, 'Riya agreed the dates on the Monday call.');
	await lead.context().close();

	await signInAs(page, seed.admin_email);
	await open(page, '/settings/audit');
	await expect(page.getByRole('heading', { name: 'Audit', level: 1 })).toBeVisible();
	const all = page.getByTestId('audit-row');
	expect(await all.count()).toBeGreaterThan(1);

	// The rarer filters are one click away.
	await expect(page.getByLabel('Recorded for the client')).toHaveCount(0);
	await page.getByRole('button', { name: 'More filters' }).click();
	await page.getByLabel('Recorded for the client').check();
	await expect(page).toHaveURL(/recorded=1/);
	const rows = page.getByTestId('audit-row');
	await expect(rows.first()).toContainText('Recorded for the client');
	for (const row of await rows.all()) {
		await expect(row.getByTestId('audit-recorded')).toBeVisible();
	}
	await expect(page.getByRole('button', { name: 'Clear filters' })).toBeVisible();
});

test('on_behalf_row_shows_note_and_recorder', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	await recordConfirmation(lead.request, 'Riya agreed the dates on the Monday call.');
	await lead.context().close();

	await signInAs(page, seed.admin_email);
	await open(page, '/settings/audit?recorded=1');
	const row = page.getByTestId('audit-row').first();
	await expect(row.getByTestId('audit-recorded')).toContainText('on a call');
	await expect(row.getByTestId('audit-recorded')).toContainText('agreed');
	await expect(row.getByTestId('audit-recorded')).toContainText('by Lena');
	await expect(row.getByTestId('audit-recorded-note')).toHaveText('Riya agreed the dates on the Monday call.');
	// The raw entry is one click away.
	await expect(row.locator('pre')).toBeHidden();
	await row.getByTestId('audit-label').click();
	await expect(row.getByTestId('audit-label')).toHaveAttribute('aria-expanded', 'true');
	await expect(row.locator('pre')).toContainText('on_behalf');
});

test('alert_link_opens_prefiltered', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, `/settings/audit?recorded=1&group=plans&project=${seed.project_visible}&source=schedule`);
	await expect(page.getByLabel('Recorded for the client')).toBeChecked();
	await expect(page.getByRole('button', { name: 'Plans' })).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByRole('button', { name: 'Review', exact: true })).toHaveAttribute('aria-pressed', 'false');
	// The filters are the app's dropdowns: they show the chosen option's words.
	await expect(page.getByLabel('Project')).toContainText('Alpha');
	await expect(page.getByLabel('Source')).toContainText('Schedule screen');
});

// Plain words: the project is its name, never its code.
test('audit_rows_name_the_project_not_its_code', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	const res = await page.request.patch(projectApi(), { data: { name: 'Alpha 2' } });
	expect(res.ok()).toBeTruthy();
	await open(page, '/settings/audit');
	await expect(page.getByTestId('audit-row').first()).toBeVisible();
	await expect(page.getByTestId('audit-row').first()).toContainText('Alpha 2');
	await expect(page.getByTestId('audit-row').filter({ hasText: 'KES-1' })).toHaveCount(0);
});

test('lead_gets_not_found', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const res = await page.goto('/settings/audit');
	expect(res?.status()).toBe(404);
	const api = await page.request.get('/api/admin/audit');
	expect(api.status()).toBe(404);
});

test('phone_cards_no_horizontal_scroll', async ({ page, browser }) => {
	// A fresh seed has no audit entries: the Lead records one so the page has cards to measure.
	const lead = await leadPage(browser);
	await recordConfirmation(lead.request, 'Riya agreed the dates on the Monday call.');
	await lead.context().close();
	await page.setViewportSize({ width: 375, height: 812 });
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/audit');
	await expect(page.getByTestId('audit-row').first()).toBeVisible();
	const overflow = await page.evaluate(
		() => document.documentElement.scrollWidth - document.documentElement.clientWidth
	);
	expect(overflow).toBeLessThanOrEqual(0);
});

// Plan 8 H4: the correction path is one click from a recorded entry.
test('recorded_row_links_how_to_correct', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	await recordConfirmation(lead.request, 'Riya agreed the dates on the Monday call.');
	await lead.context().close();

	await signInAs(page, seed.admin_email);
	await open(page, '/settings/audit?recorded=1');
	const link = page.getByTestId('audit-row').first().getByTestId('audit-correct-link');
	await expect(link).toHaveText('Recorded by mistake? How to correct it');
	await link.click();
	await expect(page).toHaveURL(/\/help\/correcting-recorded-decisions$/);
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('Correcting a decision recorded by mistake');
	await expect(page.getByRole('heading', { name: 'What you cannot do' })).toBeVisible();
});

// Gate P-1: the people who record decisions (client_decision.record, the Lead) read the
// correction document too; a client does not.
test('lead_reads_the_correction_page_client_does_not', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/help/correcting-recorded-decisions');
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('Correcting a decision recorded by mistake');
	const client = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(client, seed.client_email);
	const res = await client.goto('/help/correcting-recorded-decisions');
	expect(res?.status()).toBe(404);
	await client.context().close();
});

// QA-1: "Load more", then a filter change, used to crash the page (the extra rows were joined
// to the new first page one render before they were dropped: duplicate keys).
test('load_more_then_filter_keeps_the_page', async ({ page, browser }) => {
	await signInAs(page, seed.admin_email);
	const lead = await leadPage(browser);
	// More than one page (50) of entries: the Admin and the Lead take turns renaming the project
	// 60 times. (Rows of the same person, action and minute are said once, so one person alone
	// would make a single line; taking turns keeps 60 lines.)
	for (let i = 0; i < 60; i++) {
		const res = await (i % 2 === 0 ? page : lead).request.patch(projectApi(), { data: { name: `Alpha ${i}` } });
		expect(res.ok(), `rename ${i}: ${await res.text()}`).toBeTruthy();
	}
	await lead.context().close();
	await open(page, '/settings/audit');
	const rows = page.getByTestId('audit-row');
	await expect(rows).toHaveCount(50);
	await page.getByRole('button', { name: 'Load more' }).click();
	await expect(rows).not.toHaveCount(50);
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await page.getByRole('button', { name: 'More filters' }).click();
	await page.getByRole('button', { name: 'Plans' }).click();
	await expect(page).toHaveURL(/group=plans/);
	await expect(page.getByRole('heading', { name: 'Audit', level: 1 })).toBeVisible();
	await expect(page.getByText('Something went wrong')).toHaveCount(0);
	await expect(rows.first()).toBeVisible();
	expect(await rows.count()).toBeLessThanOrEqual(50);
	expect(errors).toEqual([]);
});
