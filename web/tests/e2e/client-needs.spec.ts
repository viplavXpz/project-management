/**
 * Plan 6 S1: the client's "Your action" comes from the server's one rule (`GET …/progress`).
 * On a 375×812 phone. Every test starts from the test seed and the small client-home fixture
 * (`POST /api/test/client-home-fixture {size: "small"}`, see `db::testing_client_home`):
 *
 * - Alpha: the updated plan waits (v2), a request to move Final delivery waits, and Version 1 of
 *   "Hero film" waits with Riya's 2 drafts, feedback due in 2 days. Riya leads, Dev reviews.
 * - Epsilon (client lead only): Riya is a reviewer; "Layout review" waits.
 */
import { expect, test, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, channel: 'chrome', viewport: { width: 375, height: 812 } });
test.describe.configure({ timeout: 90_000 });

interface Fixture {
	today: string;
	lead_email: string;
	client_lead_email: string;
	client_reviewer_email: string;
	projects: { alpha: string; beta: string; gamma: string; delta: string; epsilon: string };
	alpha: { plan_version: number; change: string; review_milestone: string; version: string };
	epsilon: { version: string };
}
let fx: Fixture;

test.beforeEach(async ({ request }) => {
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	const res = await request.post(`${API}/api/test/client-home-fixture`, { data: { size: 'small' } });
	expect(res.ok(), `the client-home fixture must succeed: ${await res.text()}`).toBeTruthy();
	fx = await res.json();
});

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
	await signInAs(page, fx.lead_email);
	return page;
}

const action = (page: Page) => page.locator('#needs-you');

test('lead_sees_plan_change_and_review_in_order', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const box = action(page);
	await expect(box.getByRole('heading', { level: 2 })).toHaveText('Your action');
	// The server's order: the plan, the change, the review.
	const items = box.locator('[data-key]');
	await expect(items).toHaveCount(3);
	await expect(items.nth(0)).toHaveAttribute('data-testid', 'action-plan');
	await expect(items.nth(1)).toHaveAttribute('data-testid', 'action-date-change');
	await expect(items.nth(2)).toHaveAttribute('data-testid', 'action-review');
	await expect(items.nth(0)).toContainText('Please confirm the updated plan');
	await expect(items.nth(0).getByRole('button', { name: 'Confirm plan' })).toBeVisible();
	// Approving waits for the plan; declining does not.
	await expect(items.nth(1).getByTestId('decide-wait')).toHaveText(
		'Confirm the plan above first; then you can approve this request.'
	);
	await expect(items.nth(1).getByRole('button', { name: 'Decline' })).toBeVisible();
	await expect(items.nth(1).getByRole('button', { name: 'Approve new date' })).toHaveCount(0);
	await expect(items.nth(2)).toContainText(/Review Version 1 of Hero film · feedback due \w{3} \d{1,2} \w{3}/);
	await expect(items.nth(2).getByTestId('action-drafts')).toHaveText(
		'Your team has 2 draft comments waiting to be sent'
	);
	await expect(box.getByTestId('cannot-finish')).toHaveCount(0);
	// Never a lateness word for the client; no horizontal scroll on a phone.
	await expect(box).not.toContainText(/overdue|\blate\b/i);
	const scroll = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(scroll).toBeLessThanOrEqual(0);
});

test('reviewer_reads_the_lead_sentence', async ({ page }) => {
	// Dev reviews Alpha: the plan and the change are the lead's; the review is his too (any
	// member sends on Alpha).
	await signInAs(page, fx.client_reviewer_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const box = action(page);
	await expect(box.getByRole('heading', { level: 2 })).toHaveText('Your action');
	await expect(box.getByTestId('action-plan').getByTestId('cannot-finish')).toHaveText(
		'A client lead confirms this here, or tells the studio, who records it for you.'
	);
	await expect(box.getByTestId('action-date-change').getByTestId('cannot-finish')).toHaveText(
		'A client lead decides this here, or tells the studio, who records it for you.'
	);
	await expect(box.getByRole('button', { name: 'Confirm plan' })).toHaveCount(0);
	await expect(box.getByRole('button', { name: 'Decline' })).toHaveCount(0);
	await expect(box.getByTestId('action-review').getByTestId('cannot-finish')).toHaveCount(0);

	// Riya is a reviewer on Epsilon (client lead only): she comments, a client lead finishes.
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.epsilon}`);
	const eps = action(page);
	await expect(eps.getByRole('heading', { level: 2 })).toHaveText('Your action');
	await expect(eps.getByTestId('action-review').getByTestId('cannot-finish')).toHaveText(
		'A client lead approves or sends the feedback here, or tells the studio, who records it for you.'
	);
	await expect(eps.getByRole('link', { name: 'Open the review' })).toBeVisible();
});

test('recorded_plan_disappears_from_your_action', async ({ page, browser }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	await expect(action(page).getByTestId('action-plan')).toBeVisible();

	// Lena records Riya's confirmation through the API, with the dates the studio sees.
	const lead = await leadPage(browser);
	const ms = (await (await lead.request.get(`/api/projects/${fx.projects.alpha}/milestones`)).json()) as {
		id: string;
		kind: string;
		name: string;
		agreed_date: string | null;
		planned_end: string;
	}[];
	const dates = ms
		.filter((m) => m.kind !== 'internal')
		.map((m) => ({ milestone_id: m.id, due_date: m.agreed_date ?? m.planned_end, name: m.name }));
	const res = await lead.request.post(`/api/projects/${fx.projects.alpha}/plan/record-confirmation`, {
		data: {
			version: fx.alpha.plan_version,
			dates,
			agreed: { via: 'call', agreed_on: fx.today, note: 'Riya agreed the new dates on the call.' }
		}
	});
	expect(res.status(), `record confirmation: ${await res.text()}`).toBe(200);

	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	const box = action(page);
	await expect(box.getByTestId('action-plan')).toHaveCount(0);
	// The change is no longer held by the plan: it can be approved now.
	await expect(box.getByTestId('action-date-change').getByTestId('decide-wait')).toHaveCount(0);
	await expect(box.getByRole('button', { name: 'Approve new date' })).toBeVisible();
	await expect(box.locator('[data-key]')).toHaveCount(2);
});

test('review_button_opens_the_version', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const link = action(page).getByTestId('action-review').getByRole('link', { name: 'Open the review' });
	await expect(link).toHaveAttribute('href', `/projects/${fx.projects.alpha}/versions/${fx.alpha.version}`);
	const box = await link.boundingBox();
	expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
	await link.click();
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}/versions/${fx.alpha.version}$`));
});

test('hash_link_scrolls_to_the_change', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}#change-${fx.alpha.change}`);
	const change = page.locator(`#change-${fx.alpha.change}`);
	await expect(change).toBeVisible();
	await expect(change).toBeInViewport();
	await expect(change).toContainText('The studio asks to move a date');
	// The other anchors exist for Plan 7's links.
	await expect(page.locator('#plan')).toHaveCount(1);
	await expect(page.locator('#needs-you')).toHaveCount(1);
});
