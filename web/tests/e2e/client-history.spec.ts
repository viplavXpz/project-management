/**
 * The client's view of decisions the studio recorded on their behalf (Plan 3B, Task 11): the
 * History section, the confirmed-plan line, the sentence for people who cannot confirm, and an
 * early-shared version named by its milestone. On a 375×812 phone unless a test says otherwise.
 *
 * The seed: Lead Lena, client lead Riya (on KES-1 "Alpha", which has "Modelling" (internal),
 * "Layout review" and "Final delivery"). `POST /api/test/decisions-fixture` brings Alpha to a
 * state (`sent`, `request_pending`); recordings go through the Lead's own API session.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB, channel: 'chrome', viewport: { width: 375, height: 812 } });
test.describe.configure({ timeout: 90_000 });

interface Seed {
	lead_email: string;
	client_email: string;
	client_user_id: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

const projectApi = () => `/api/projects/${seed.project_visible}`;
const projectPage = () => `/projects/${seed.project_visible}`;

/** Today in the studio's zone (IST), as the API's "not after today" rule reads it. */
function todayIst(): string {
	return new Date(Date.now() + 330 * 60_000).toISOString().slice(0, 10);
}
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
/** "2026-11-30" as "30 Nov". */
function day(iso: string): string {
	const [, m, d] = iso.split('-').map(Number);
	return `${d} ${MONTHS[m - 1]}`;
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

/** A page signed in as the Lead (its request context carries the session). */
async function leadPage(browser: Browser): Promise<Page> {
	const page = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(page, seed.lead_email);
	return page;
}

async function fixture(req: APIRequestContext, state: string): Promise<{ request_id: string | null; plan_version: number | null }> {
	const res = await req.post('/api/test/decisions-fixture', { data: { project_id: seed.project_visible, state } });
	expect(res.ok(), `decisions fixture ${state}: ${await res.text()}`).toBeTruthy();
	return res.json();
}

/** The Lead records the client's confirmation of the sent plan, with the dates the studio sees. */
async function recordConfirmation(req: APIRequestContext, version: number, via: string, note: string) {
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
		data: { version, dates, agreed: { via, agreed_on: todayIst(), note } }
	});
	expect(res.status(), `record confirmation: ${await res.text()}`).toBe(200);
}

async function recordApproval(req: APIRequestContext, requestId: string, via: string, note: string) {
	const res = await req.post(`/api/date-changes/${requestId}/record-decision`, {
		data: { approve: true, agreed: { via, agreed_on: todayIst(), note } }
	});
	expect(res.status(), `record decision: ${await res.text()}`).toBe(204);
}

const historyPage = () => `${projectPage()}/history`;
const history = (page: Page) => page.getByRole('list', { name: 'History' });

test('client_sees_a_recorded_confirmation_in_history_on_a_phone', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	const { plan_version } = await fixture(lead.request, 'sent');
	await recordConfirmation(lead.request, plan_version!, 'call', 'Riya agreed the dates on the Monday call.');

	await signInAs(page, seed.client_email);
	await open(page, historyPage());
	const today = day(todayIst());
	const entry = history(page).getByRole('listitem').first();
	await expect(entry).toContainText('Plan confirmed on a call. Added by the studio');
	// The day is the entry's own column, never said twice on the line.
	await expect(entry.locator('time')).toContainText(today);
	await expect(entry.locator('.line')).not.toContainText(today);
	await expect(entry).toContainText('“Riya agreed the dates on the Monday call.”');
	expect(await page.locator('body').innerText()).not.toContain('Lena');
	await open(page, projectPage());
	// The plan line says how it was confirmed, with the note.
	const planLine = page.getByTestId('plan-confirmed');
	await expect(planLine).toContainText(new RegExp(`Dates agreed on a call, \\w{3} ${today}\\. Added by the studio`));
	await expect(planLine).toContainText('Riya agreed the dates on the Monday call.');
	// Nothing waits for the client any more.
	await expect(page.getByRole('heading', { name: 'Nothing for you right now' })).toBeVisible();
	await expect(page.getByTestId('action-plan')).toHaveCount(0);
	// Never the studio person who recorded it.
	const text = await page.locator('body').innerText();
	expect(text).not.toContain('Lena');
	expect(text).not.toContain('lena@');
	await lead.context().close();
});

test('client_sees_own_and_recorded_decisions_in_order @ci', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	// Riya confirms the plan herself; then the studio asks to move Final delivery a week.
	const { request_id } = await fixture(lead.request, 'request_pending');
	await recordApproval(lead.request, request_id!, 'email', 'Riya approved the new date by email.');

	await signInAs(page, seed.client_email);
	await open(page, historyPage());
	const today = day(todayIst());
	const entries = history(page).getByRole('listitem');
	await expect(entries).toHaveCount(2);
	// Newest first: the recorded approval, then Riya's own confirmation ("by you" to her: UX 11.5).
	await expect(entries.nth(0)).toContainText(
		'New date for Final delivery agreed: 20 Mar 2030 to 27 Mar 2030, by email. Added by the studio'
	);
	await expect(entries.nth(0)).toContainText('“Riya approved the new date by email.”');
	await expect(entries.nth(1)).toContainText('Plan confirmed by you');
	await expect(entries.nth(1).locator('time')).toContainText(today);
	await expect(entries.nth(1)).not.toContainText('Added by');
	expect(await page.locator('body').innerText()).not.toContain('Lena');
	await open(page, projectPage());
	// The decision is no longer waiting.
	await expect(page.getByRole('region', { name: 'Date changes' })).toHaveCount(0);
	await expect(page.getByTestId('action-date-change')).toHaveCount(0);
	expect(await page.locator('body').innerText()).not.toContain('Lena');
	await lead.context().close();
});

test('client_sees_the_milestone_of_an_early_shared_version', async ({ page, browser }) => {
	// The plan was never sent: share a review version of "Layout review" anyway.
	const lead = await leadPage(browser);
	const ms = (await (await lead.request.get(`${projectApi()}/milestones`)).json()) as { id: string; name: string }[];
	const layout = ms.find((m) => m.name === 'Layout review')!;
	const created = await lead.request.post(`${projectApi()}/versions`, { data: { milestone_id: layout.id, kind: 'review' } });
	expect(created.status()).toBe(201);
	const version = (await created.json()) as { id: string };
	const item = await lead.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, version_id: version.id, fixture: 'image', slot_name: 'Still 07' }
	});
	expect(item.ok()).toBeTruthy();
	expect((await lead.request.post(`${projectApi()}/versions/${version.id}/share`)).ok()).toBeTruthy();

	await signInAs(page, seed.client_email);
	await open(page, `${projectPage()}/versions`);
	await expect(page.getByRole('heading', { level: 2, name: 'Layout review', exact: true })).toBeVisible();
	await expect(page.getByRole('heading', { level: 2, name: /^(Other versions|Versions)$/ })).toHaveCount(0);
	await expect(page.getByTestId('client-version')).toHaveCount(1);
	await expect(page.getByTestId('client-version')).toContainText('Version 1');

	await open(page, `${projectPage()}/versions/${version.id}`);
	await expect(page.getByTestId('review-title')).toHaveText('Layout review · Version 1');

	// The rest of the never-sent plan stays the studio's: no progress line.
	await open(page, projectPage());
	await expect(page.getByText('The studio is still planning this project.')).toBeVisible();
	await expect(page.getByTestId('step')).toHaveCount(0);
	await lead.context().close();
});

test('reviewer_reads_who_confirms', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	const { plan_version } = await fixture(lead.request, 'sent');
	// Riya becomes a Client reviewer: she can no longer confirm or decide herself.
	const people = (await (await lead.request.get(`${projectApi()}/people`)).json()) as {
		roles: { id: string; name: string }[];
	};
	const reviewer = people.roles.find((r) => r.name === 'Client reviewer');
	expect(reviewer, 'the Client reviewer role').toBeTruthy();
	const changed = await lead.request.patch(`${projectApi()}/people/${seed.client_user_id}`, { data: { role_id: reviewer!.id } });
	expect(changed.status()).toBe(204);

	await signInAs(page, seed.client_email);
	await open(page, projectPage());
	// P-2: she was the only lead, so no active client lead remains: the studio is waiting.
	await expect(page.getByTestId('action-plan')).toContainText('No one on your side can confirm the dates here. Ask Asha.');
	await expect(page.getByRole('button', { name: /^Confirm/ })).toHaveCount(0);

	// The plan is agreed (recorded); then the studio asks to move a date.
	await recordConfirmation(lead.request, plan_version!, 'meeting', 'Agreed in the kickoff meeting.');
	const ms = (await (await lead.request.get(`${projectApi()}/milestones`)).json()) as { id: string; name: string }[];
	const delivery = ms.find((m) => m.name === 'Final delivery')!;
	const asked = await lead.request.post(`${projectApi()}/date-changes`, {
		data: { milestone_id: delivery.id, to_date: '2030-03-27', reason: 'Assets arrived late' }
	});
	expect(asked.status()).toBe(201);
	await open(page, projectPage());
	await expect(page.getByTestId('action-date-change')).toContainText('No one on your side can answer this here. Ask Asha.');
	await expect(page.getByRole('button', { name: /^No, / })).toHaveCount(0);
	await lead.context().close();
});

/** A project with a recorded confirmation and a recorded approval, for the scans below. */
async function recordedProject(browser: Browser, note: string) {
	const lead = await leadPage(browser);
	const { request_id } = await fixture(lead.request, 'request_pending');
	await recordApproval(lead.request, request_id!, 'whatsapp', note);
	await lead.context().close();
}

test('client_history_axe_clean', async ({ browser }) => {
	await recordedProject(browser, 'Riya approved on WhatsApp.');
	// axe needs a page from a context it can open its own frames in.
	const ctx = await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 } });
	const page = await ctx.newPage();
	await signInAs(page, seed.client_email);
	await open(page, historyPage());
	await expect(history(page).getByRole('listitem')).toHaveCount(2);
	const result = await new AxeBuilder({ page })
		.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
		.analyze();
	expect(result.violations, JSON.stringify(result.violations.map((x) => x.id))).toEqual([]);
	await ctx.close();
});

test('client_history_no_horizontal_scroll_at_375px', async ({ page, browser }) => {
	// A long note with a long unbroken word must wrap, not widen the page.
	await recordedProject(
		browser,
		`Riya approved the new date on WhatsApp after the review: ${'x'.repeat(80)} and the rest of the note runs on for a while.`
	);
	await signInAs(page, seed.client_email);
	await open(page, historyPage());
	await expect(history(page).getByRole('listitem')).toHaveCount(2);
	const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
	expect(fits, 'no horizontal scrolling at 375px').toBe(true);
});
