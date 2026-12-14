/**
 * Plan 8 H3: the studio's "Decision history" page and its export (CSV at once, PDF through the
 * worker and the render service). Studio only, with `history.export` (Lead and Admin by
 * default): an artist has no link and gets the not-found page, and so does a client.
 *
 * The seed: Lead Lena, artist Arjun (assigned to KES-1 "Alpha"), client lead Riya (on Alpha).
 * `POST /api/test/decisions-fixture` brings Alpha to `request_pending`; the Lead records the
 * client's approval through her own API session.
 *
 * `@pipeline` specs need the real worker and the render service (compose `render` and
 * `worker-general`, as in review-3d.spec.ts).
 */
import { expect, test, type APIRequestContext, type Browser, type Page } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, channel: 'chrome' });
test.describe.configure({ timeout: 120_000 });

interface Seed {
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

const projectPage = () => `/projects/${seed.project_visible}`;
const historyPage = () => `/projects/${seed.project_visible}/history`;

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

async function signedIn(browser: Browser, email: string): Promise<Page> {
	const page = await (await browser.newContext({ baseURL: WEB, acceptDownloads: true })).newPage();
	await signInAs(page, email);
	return page;
}

/** The Lead records the client's approval of a pending date change, with `note`. */
async function recordedApproval(req: APIRequestContext, note: string) {
	const res = await req.post('/api/test/decisions-fixture', {
		data: { project_id: seed.project_visible, state: 'request_pending' }
	});
	expect(res.ok(), `fixture: ${await res.text()}`).toBeTruthy();
	const { request_id } = (await res.json()) as { request_id: string };
	const rec = await req.post(`/api/date-changes/${request_id}/record-decision`, {
		data: { approve: true, agreed: { via: 'call', agreed_on: todayIst(), note } }
	});
	expect(rec.status(), `record decision: ${await rec.text()}`).toBe(204);
}

/** The export is in the page's "…". */
async function openExport(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
	// The project's head (and its "...") is the same on every tab: the export is in it on History.
	await page.locator('header.ph').getByRole('button', { name: /^More for / }).click();
	await page.getByRole('menuitem', { name: 'Export the history' }).click();
	await expect(page.getByRole('dialog', { name: 'Export the history' })).toBeVisible();
}

test('lead_downloads_csv_with_recorded_row @ci', async ({ browser }) => {
	const lead = await signedIn(browser, seed.lead_email);
	await recordedApproval(lead.request, '=SUM(A1) Riya agreed on the call');

	await open(lead, projectPage());
	await lead.getByRole('navigation', { name: 'Project pages' }).getByRole('link', { name: 'History' }).click();
	await expect(lead).toHaveURL(new RegExp(`${historyPage()}$`));
	await expect(lead.getByRole('heading', { name: 'History', exact: true })).toBeVisible();
	await expect(lead.locator('main')).toContainText('Recorded for the client');
	await openExport(lead);

	const [download] = await Promise.all([
		lead.waitForEvent('download'),
		lead.getByRole('button', { name: 'Download CSV' }).click()
	]);
	expect(download.suggestedFilename()).toMatch(/^[A-Za-z][A-Za-z-]+-decision-history-\d{8}\.csv$/);
	// The project's name, never its hidden code.
	expect(download.suggestedFilename()).not.toContain('KES-1');
	const bytes = await readFile((await download.path())!);
	const text = bytes.toString('utf8');
	expect(text.startsWith('﻿')).toBe(true);
	expect(text).toContain('"Recorded by the studio","Recorded for the client: agreed on a call"');
	// The note's formula is neutralised.
	expect(text).toContain(`"'=SUM(A1) Riya agreed on the call"`);
	// The page names the fingerprint of exactly these bytes.
	const sha = createHash('sha256').update(bytes).digest('hex');
	await expect(lead.getByTestId('csv-fingerprint')).toContainText(sha);
	// Gate P-11: what the fingerprint is for, and the export's order.
	await expect(lead.getByTestId('csv-fingerprint')).toContainText('it proves the copy is unchanged');
	await expect(lead.getByTestId('export-order-note')).toContainText('oldest first');
});

test('pdf_becomes_ready_and_downloads @pipeline', async ({ browser }) => {
	test.skip(process.env.E2E_PIPELINE !== '1', 'needs the worker and the render service');
	const lead = await signedIn(browser, seed.lead_email);
	await recordedApproval(lead.request, 'Riya agreed on the call');
	await open(lead, historyPage());
	await openExport(lead);
	await lead.getByRole('button', { name: 'Make PDF' }).click();
	await expect(lead.getByRole('button', { name: 'Preparing PDF…' })).toBeVisible();
	const link = lead.getByTestId('download-pdf');
	await expect(link).toBeVisible({ timeout: 100_000 });
	const res = await lead.request.get((await link.getAttribute('href'))!);
	expect(res.ok()).toBeTruthy();
	expect(res.headers()['content-disposition']).toMatch(/attachment; filename="[A-Za-z][A-Za-z-]+-decision-history-\d{8}\.pdf"/);
	expect((await res.body()).subarray(0, 5).toString()).toBe('%PDF-');
});

test('artist_has_no_link_and_gets_404 @ci', async ({ browser }) => {
	const artist = await signedIn(browser, seed.artist_email);
	await open(artist, projectPage());
	await expect(artist.getByRole('link', { name: 'History' })).toBeVisible();
	// The full history may be read (Plan 6 opens it to every audience); the export is not offered,
	// and the export itself is the identical 404.
	await open(artist, historyPage());
	// The project's "..." is there for everyone; the export is not among its items.
	await artist.locator('header.ph').getByRole('button', { name: /^More for / }).click();
	await expect(artist.getByRole('menuitem', { name: 'Review rounds' })).toBeVisible();
	await expect(artist.getByRole('menuitem', { name: 'Export the history' })).toHaveCount(0);
	await artist.keyboard.press('Escape');
	await expect(artist.getByRole('button', { name: 'Download CSV' })).toHaveCount(0);
	await expect(artist.getByRole('button', { name: 'Make PDF' })).toHaveCount(0);
	for (const r of [
		await artist.request.get(`/api/projects/${seed.project_visible}/history/export.csv`),
		await artist.request.post(`/api/projects/${seed.project_visible}/history/export`, { data: { format: 'pdf' } })
	]) {
		expect(r.status()).toBe(404);
	}
});

test('client_gets_404 @ci', async ({ page }) => {
	await signInAs(page, seed.client_email);
	// Plan 6's shared history page is open to the client, but it never offers the export (H3-R1).
	const res = await page.goto(historyPage());
	expect(res?.status()).toBe(200);
	await page.locator('html[data-hydrated]').waitFor();
	// The client's page is titled "What was agreed" (history report, L4).
	await expect(page.getByRole('heading', { name: 'What was agreed', exact: true })).toBeVisible();
	await expect(page.getByRole('region', { name: 'Export' })).toHaveCount(0);
	// The client's head has no "..." at all.
	await expect(page.locator('header.ph').getByRole('button', { name: /^More for / })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Download CSV' })).toHaveCount(0);
	for (const r of [
		await page.request.get(`/api/projects/${seed.project_visible}/history/export.csv`),
		await page.request.post(`/api/projects/${seed.project_visible}/history/export`, { data: { format: 'pdf' } })
	]) {
		expect(r.status()).toBe(404);
		expect(await r.json()).toEqual({ error: 'not_found' });
	}
	await open(page, projectPage());
	await expect(page.getByTestId('decision-history-link')).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Download CSV' })).toHaveCount(0);
});
