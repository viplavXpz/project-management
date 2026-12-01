/**
 * Plan 6 S4: the client home (mockup A) on a 375×812 phone. Every test starts from the test seed
 * and the small client-home fixture (`POST /api/test/client-home-fixture {size: "small"}`, see
 * `db::testing_client_home`):
 *
 * - Riya leads Alpha (the updated plan, a request to move Final delivery, and Hero film Version 1
 *   wait) and Beta (nothing waits; decisions recorded on a call), and reviews Epsilon (client lead
 *   only; "Layout review" waits). Delta is archived and Gamma has no client login.
 * - Dev reviews Alpha only: the plan and the change are his client lead's to decide.
 *
 * The browser suite is run once, at the gate (G1); these specs are written and type-checked
 * before that.
 */
import AxeBuilder from '@axe-core/playwright';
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

const needsBox = (page: Page) => page.locator('#needs-you');
const waitingBox = (page: Page) => page.locator('#waiting-for-lead');
const cards = (page: Page) => page.getByTestId('project-card');

test('needs_you_lists_items_across_projects_with_one_button_each', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('Hi Riya');
	// Alpha's plan, change and review, and Epsilon's review: four items, each with one button.
	const box = needsBox(page);
	await expect(box.getByRole('heading', { level: 2 })).toHaveText('Needs you · 4');
	const items = box.getByTestId('need');
	await expect(items).toHaveCount(4);
	for (let i = 0; i < 4; i++) {
		await expect(items.nth(i).getByRole('link')).toHaveCount(1);
		const height = (await items.nth(i).getByRole('link').boundingBox())?.height ?? 0;
		expect(height).toBeGreaterThanOrEqual(44);
	}
	await expect(box.getByRole('link', { name: 'Confirm plan' })).toHaveAttribute('href', `/projects/${fx.projects.alpha}#plan`);
	await expect(box.getByRole('link', { name: 'Confirm the plan first' })).toHaveAttribute(
		'href',
		`/projects/${fx.projects.alpha}#change-${fx.alpha.change}`
	);
	await expect(box.getByRole('link', { name: 'Open the review' }).first()).toHaveAttribute(
		'href',
		new RegExp(`/projects/(${fx.projects.alpha}|${fx.projects.epsilon})/versions/`)
	);
	await expect(box.getByTestId('need').first()).toContainText(/Alpha|Epsilon/);
	// Lateness is never worded in what waits on the client (a project's health chip is D15's own).
	await expect(box).not.toContainText(/overdue|\blate\b/i);
	// The button leads to the thing.
	await box.getByRole('link', { name: 'Confirm plan' }).click();
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}#plan$`));
});

test('project_cards_show_the_progress_line_and_tags', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	// Alpha, Beta and Epsilon; never the archived Delta or Gamma (no client login).
	await expect(cards(page)).toHaveCount(3);
	await expect(page.getByRole('link', { name: 'Delta' })).toHaveCount(0);
	await expect(page.getByRole('link', { name: 'Gamma' })).toHaveCount(0);
	const alpha = cards(page).filter({ has: page.getByRole('link', { name: 'Alpha', exact: true }) });
	await expect(alpha.getByRole('list', { name: 'Progress' })).toBeVisible();
	await expect(alpha.getByRole('listitem').filter({ hasText: 'Hero film' })).toBeVisible();
	await expect(alpha).toContainText(/Now: .+ · \d+ of \d+ done/);
	await expect(alpha).toContainText('Needs you');
	await expect(alpha).toContainText(/Delivery .+ · Rounds used \d+ of \d+/);
	// A step has an accessible name and status, and the current one is marked.
	await expect(alpha.locator('[aria-current="step"]')).toHaveCount(1);
	const beta = cards(page).filter({ has: page.getByRole('link', { name: 'Beta', exact: true }) });
	await expect(beta).not.toContainText('Needs you');
	await expect(beta).not.toContainText('Waiting for your client lead');
});

test('waiting_for_lead_group_for_reviewer', async ({ page }) => {
	// Dev reviews Alpha: the review is his; the plan and the date change are his client lead's.
	await signInAs(page, fx.client_reviewer_email);
	await open(page, '/');
	await expect(needsBox(page).getByRole('heading', { level: 2 })).toHaveText('Needs you · 1');
	await expect(needsBox(page).getByRole('link', { name: 'Open the review' })).toBeVisible();
	const waiting = waitingBox(page);
	await expect(waiting.getByRole('heading', { level: 2 })).toHaveText('Waiting for your client lead · 2');
	await expect(waiting.getByTestId('need')).toHaveCount(2);
	await expect(waiting).toContainText('A client lead confirms this here, or tells the studio, who records it for you.');
	await expect(waiting).toContainText('A client lead decides this here, or tells the studio, who records it for you.');
	await expect(waiting.getByRole('link', { name: 'Confirm plan' })).toHaveCount(0);
	// Alpha's card tags what waits.
	await expect(cards(page)).toHaveCount(1);
	await expect(cards(page).first()).toContainText('Needs you');
});

test('single_project_nothing_pending_is_just_the_card', async ({ page, request }) => {
	// The seed's own client has one project and nothing waiting: no groups, no recent decisions.
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok()).toBeTruthy();
	await signInAs(page, 'riya@kestrel.com');
	await open(page, '/');
	await expect(cards(page)).toHaveCount(1);
	await expect(page.locator('#needs-you')).toHaveCount(0);
	await expect(page.locator('#waiting-for-lead')).toHaveCount(0);
	await expect(page.getByRole('heading', { name: 'Recent decisions' })).toHaveCount(0);
	await expect(page.getByRole('heading', { name: 'Your projects' })).toHaveCount(0);
});

test('recorded_item_leaves_the_home', async ({ page, browser }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	await expect(needsBox(page).getByRole('heading', { level: 2 })).toHaveText('Needs you · 4');
	await expect(needsBox(page).getByRole('link', { name: 'Confirm plan' })).toBeVisible();

	// Lena records Riya's plan confirmation, as the studio does after a call.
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

	// Coming back to the window reloads the home (D18): here a reload does the same.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(needsBox(page).getByRole('heading', { level: 2 })).toHaveText('Needs you · 3');
	await expect(needsBox(page).getByRole('link', { name: 'Confirm plan' })).toHaveCount(0);
	// The decision shows under Recent decisions, with its project and "On your behalf".
	const recent = page.locator('section', { has: page.getByRole('heading', { name: 'Recent decisions' }) });
	await expect(recent).toContainText('Alpha');
	await expect(recent).toContainText('On your behalf');
});

test('recent_decisions_name_their_project', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	const recent = page.locator('section', { has: page.getByRole('heading', { name: 'Recent decisions' }) });
	await expect(recent.getByRole('heading', { level: 2 })).toBeVisible();
	const rows = recent.getByRole('listitem');
	const count = await rows.count();
	expect(count).toBeGreaterThan(0);
	expect(count).toBeLessThanOrEqual(5);
	// Each entry is prefixed by its project, linking to its place in that project's history.
	const first = rows.first().getByRole('link');
	await expect(first).toHaveAttribute('href', /\/projects\/[0-9a-f-]+\/history#entry-[0-9a-f-]+$/);
	await expect(first).toHaveText(/Alpha|Beta|Epsilon/);
});

test('home_phone_no_horizontal_scroll', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	await expect(cards(page).first()).toBeVisible();
	const scroll = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(scroll).toBeLessThanOrEqual(0);
});

test('home_axe_clean', async ({ browser }) => {
	// axe needs a page from a context it can open its own frames in.
	const ctx = await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 } });
	const page = await ctx.newPage();
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	await expect(cards(page).first()).toBeVisible();
	const result = await new AxeBuilder({ page })
		.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
		.analyze();
	expect(result.violations, JSON.stringify(result.violations.map((x) => x.id))).toEqual([]);
	await ctx.close();
});

test('keyboard_reaches_every_button_in_order', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	const hrefs = await needsBox(page).getByTestId('need').getByRole('link').evaluateAll((els) => els.map((e) => (e as HTMLAnchorElement).pathname + (e as HTMLAnchorElement).hash));
	expect(hrefs.length).toBe(4);
	// Tab until the first Needs-you button has focus, then each next button follows in order.
	const first = needsBox(page).getByTestId('need').getByRole('link').first();
	await first.focus();
	await expect(first).toBeFocused();
	for (let i = 1; i < hrefs.length; i++) {
		await page.keyboard.press('Tab');
		const focused = await page.evaluate(() => {
			const a = document.activeElement as HTMLAnchorElement | null;
			return a ? a.pathname + a.hash : '';
		});
		expect(focused).toBe(hrefs[i]);
	}
});
