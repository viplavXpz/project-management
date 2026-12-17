import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { chooseFrom, openMilestone, panelOf, recordSaid, rowOf, said } from './studio-helpers';

// Plan 4 Slice D (SD3): review milestones follow the review (share, approval, Lead reopen), the
// project's turn and rounds on every surface, and final masters released only after approval of
// the final review (given, or recorded for the client: no override).
//
// Written in SD3 and checked with `npm run check`; per the owner's rule these specs run in the
// plan's one full browser run after every slice has merged (not run in the lane).
test.use({ baseURL: WEB });

// Each fixture adds a project named "Review fixture" to the worker's database; the Projects home
// test reads the first such row, so every test starts from an empty database.
test.beforeEach(async ({ request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok(), 'the test seed must succeed').toBeTruthy();
});

interface Person {
	user_id: string;
	email: string;
}
interface Fixture {
	project_id: string;
	milestone_id: string;
	version_id: string;
	client_number: number;
	items: { item_id: string; slot_id: string; file_id: string }[];
	lead: Person;
	client_lead: Person | null;
	reviewer: Person | null;
	feedback_due_on?: string;
	overdue_days?: number;
	delivery_milestone_id?: string;
	final_version_id?: string;
}

async function fixture(page: Page, body: Record<string, unknown>): Promise<Fixture> {
	const res = await page.request.post(`${API}/api/test/review-fixture`, { data: { kind: 'image', ...body } });
	expect(res.ok(), `the review fixture (${String(body.state)}) must succeed`).toBeTruthy();
	return res.json();
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

const summary = (page: Page) => page.getByTestId('review-summary');

test('approve_completes_review_and_project_shows_done @ci', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.client_lead!.email);
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/approve`, { data: {} });
	expect(res.ok()).toBeTruthy();
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}`);
	await chooseFrom(page.locator('header'), 'Review fixture', 'Review rounds');
	await expect(summary(page).getByTestId('review-summary-row')).toContainText(/Approved \d+ \w+/);
	// Finished milestones fold away.
	await page.getByRole('button', { name: 'Show 1 finished' }).click();
	await openMilestone(page, 'Review fixture');
	await expect(page.getByTestId('status-follows-review').first()).toContainText('Done. Follows the review');
});

test('client_your_action_lists_review_and_drafts', async ({ page }) => {
	const f = await fixture(page, { state: 'drafts' });
	await signInAs(page, f.client_lead!.email);
	await open(page, `/projects/${f.project_id}`);
	const action = page.getByRole('region', { name: 'Your turn' });
	await expect(action.getByTestId('action-review').first()).toContainText(
		`review Review fixture, Version ${f.client_number}`
	);
	await expect(action).toContainText(/\d+ comments? not sent yet/);
	await action.getByRole('link', { name: /^Review / }).click();
	await expect(page).toHaveURL(new RegExp(`/projects/${f.project_id}/versions/${f.version_id}`));
	// A reviewer who may send (default mode) reads the drafts line too. UX 11.3: the rounds are said
	// once: beside the Review button while a review waits (not again under the steps).
	await open(page, `/projects/${f.project_id}`);
	await expect(page.getByTestId('rounds-near-review')).toContainText('You get 3 feedback rounds: each time you send changes uses one. None used yet.');
	await expect(page.getByTestId('rounds-used')).toHaveCount(0);
});

test('home_says_how_late_the_client_is', async ({ page }) => {
	const f = await fixture(page, { state: 'overdue' });
	await signInAs(page, f.lead.email);
	await open(page, '/');
	const row = page.getByTestId('waiting').getByTestId('thing').filter({ hasText: 'review Review fixture' });
	await expect(row.getByTestId('day-bar-words')).toHaveText(/^\d+ working days? late$/);
	await open(page, `/projects/${f.project_id}`);
	await expect(page.getByTestId('rounds-used')).toContainText('Rounds used 0 of 3');
	await expect(rowOf(page, 'Review fixture')).toContainText(`Client ${f.overdue_days} days late`);
	// The client reads the bar's words: how many working days late, as a fact.
	await signInAs(page, f.client_lead!.email);
	await open(page, `/projects/${f.project_id}`);
	await expect(page.getByRole('region', { name: 'Your turn' }).getByTestId('day-bar-words').first()).toHaveText(/working days? late/);
	await expect(page.locator('body')).not.toContainText('overdue');
});

test('settings_wording_and_limit_zero_help', async ({ page }) => {
	const f = await fixture(page, { state: 'shared', round_limit: 0 });
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}`);
	await chooseFrom(page.locator('header'), 'Review fixture', 'Project details');
	await expect(page.getByLabel('Who can send feedback')).toContainText('Anyone at the client (default)');
	await page.getByLabel('Who can send feedback').click();
	await expect(page.getByRole('option', { name: 'Only client leads' })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panelOf(page)).toContainText('Every review round needs your OK');
	await open(page, '/projects/new');
	await page.getByRole('button', { name: 'Change the settings' }).click();
	await page.getByLabel('Review rounds included').fill('0');
	await expect(page.locator('main')).toContainText('Every review round needs your OK');
});

test('review_milestone_has_no_manual_status', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}`);
	await expect(rowOf(page, 'Review fixture').getByLabel(/^Status of/)).toHaveCount(0);
	await openMilestone(page, 'Review fixture');
	await expect(page.getByTestId('status-follows-review').first()).toContainText('In progress. Follows the review');
	const res = await page.request.put(`/api/projects/${f.project_id}/milestones/${f.milestone_id}/status`, {
		data: { status: 'done' }
	});
	expect(res.status()).toBe(422);
	expect((await res.json()).error).toBe('review_status_automatic');
});

test('reopen_review_then_share_again', async ({ page }) => {
	const f = await fixture(page, { state: 'approved' });
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}`);
	await page.getByRole('button', { name: 'Show 1 finished' }).click();
	await chooseFrom(rowOf(page, 'Review fixture'), 'Review fixture', 'Reopen review');
	const dialog = page.getByRole('dialog', { name: /Reopen the review of/ });
	await dialog.getByLabel(/Reason/).fill('The client wants one more pass on the logo.');
	await dialog.getByRole('button', { name: 'Reopen review' }).click();
	await expect(page.getByText('Review reopened.')).toBeVisible();
	await openMilestone(page, 'Review fixture');
	await expect(page.getByTestId('status-follows-review').first()).toContainText('In progress');
	// The client reads it in the history, with the reason.
	await signInAs(page, f.client_lead!.email);
	await open(page, `/projects/${f.project_id}`);
	await expect(page.getByTestId('reopened')).toContainText('The studio opened this review again');
	await open(page, `/projects/${f.project_id}/history`);
	await expect(page.getByText('Review of Review fixture reopened by the studio')).toBeVisible();
});

test('release_gate_and_recorded_approval', async ({ page }) => {
	const f = await fixture(page, { state: 'final_ready', no_client_login: true });
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}/delivery`);
	await page.getByRole('button', { name: 'Deliver to client' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Deliver to client' }).click();
	const gate = page.getByTestId('release-gate');
	await expect(page.getByText(`The client has not approved Version ${f.client_number} of Review fixture in the portal.`)).toBeVisible();
	// No override: the only way on is recording the client's approval.
	await expect(page.getByRole('button', { name: /override/i })).toHaveCount(0);
	await gate.getByRole('button', { name: "Record the client's answer" }).click();
	// It is about that review and starts on the approval; how they told you is still asked.
	const record = said(page);
	await expect(record.getByRole('radio', { name: /^Approved Review fixture/ })).toBeChecked();
	await recordSaid(record, [], 'Call', 'Riya approved it on the call.');
	// The final's own line.
	await expect(page.locator('p.state', { hasText: /^\s*Delivered \d/ })).toBeVisible();
});

test('release_refused_without_final_review @ci', async ({ page }) => {
	// Every fixture shares a review, so "no final review at all" (`no_final_review`) is covered by
	// the API tests; here: a review taken back is still the one that was shared, so the release
	// keeps naming it (`not_approved`), and the page offers no override.
	const f = await fixture(page, { state: 'final_ready' });
	await signInAs(page, f.lead.email);
	const unshare = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/unshare`);
	expect(unshare.status()).toBe(204);
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.final_version_id}/release`);
	expect(res.status()).toBe(422);
	const body = await res.json();
	expect(body.error).toBe('not_approved');
	expect(body.final_review.version_id).toBe(f.version_id);
});

test('no_cycle_or_plan_version_wording', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	for (const [who, paths] of [
		[f.lead.email, [`/projects/${f.project_id}`, '/']],
		[f.client_lead!.email, [`/projects/${f.project_id}`, '/']]
	] as const) {
		await signInAs(page, who);
		for (const path of paths) {
			await open(page, path);
			const text = (await page.locator('main').innerText()).toLowerCase();
			expect(text, path).not.toContain('cycle');
			expect(text, path).not.toMatch(/plan v\d/);
			expect(text, path).not.toMatch(/plan version/);
		}
	}
});

test('client_project_review_items_at_375px', async ({ page }) => {
	await page.setViewportSize({ width: 375, height: 812 });
	const f = await fixture(page, { state: 'drafts' });
	await signInAs(page, f.client_lead!.email);
	await open(page, `/projects/${f.project_id}`);
	await expect(page.getByTestId('action-review').first()).toBeVisible();
	const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
	expect(overflow).toBeLessThanOrEqual(0);
});

test('project_pages_axe_clean', async ({ page }) => {
	const f = await fixture(page, { state: 'approved' });
	for (const who of [f.lead.email, f.client_lead!.email]) {
		await signInAs(page, who);
		await open(page, `/projects/${f.project_id}`);
		// Buttons fade from disabled to their colour when the page wakes: measure the end of it.
		await page.evaluate(() => Promise.allSettled(document.getAnimations().map((x) => x.finished)));
		const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
		expect(results.violations).toEqual([]);
	}
});
