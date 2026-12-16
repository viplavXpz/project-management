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

test('things_for_you_across_projects_with_one_button_each', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	// Alpha's plan (with its date question folded in) and review, and Epsilon's review.
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('3 things for you');
	const box = needsBox(page);
	const items = box.getByTestId('need');
	await expect(items).toHaveCount(3);
	for (let i = 0; i < 3; i++) {
		await expect(items.nth(i).getByRole('link')).toHaveCount(1);
		const height = (await items.nth(i).getByRole('link').boundingBox())?.height ?? 0;
		expect(height).toBeGreaterThanOrEqual(44);
	}
	// UX 11.4: the date question first, in plain words.
	const plan = items.filter({ hasText: 'Answer a date change for Final delivery, and confirm the dates' });
	await expect(plan.getByRole('link')).toHaveAttribute('href', `/projects/${fx.projects.alpha}#plan`);
	await expect(plan).toContainText('Alpha');
	await expect(box.getByRole('link', { name: /^Review Epsilon/ })).toHaveAttribute(
		'href',
		new RegExp(`/projects/${fx.projects.epsilon}/versions/`)
	);
	// Lateness is never worded in what waits on the client.
	await expect(box).not.toContainText(/overdue|\blate\b/i);
	// The button leads to the thing.
	await plan.getByRole('link').click();
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}#plan$`));
});

test('projects_show_one_state_and_one_date', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	// Alpha, Beta and Epsilon; never the archived Delta or Gamma (no client login).
	await expect(cards(page)).toHaveCount(3);
	// Neither is in the page's data.
	const html = (await (await page.request.get('/')).text()).replace(/<style[\s\S]*?<\/style>/g, '');
	for (const secret of [fx.projects.gamma, 'Gamma', 'Delta', 'at_risk', 'At risk', 'lena@']) expect(html).not.toContain(secret);
	const alpha = cards(page).filter({ hasText: 'Alpha' });
	await expect(alpha).toContainText('We deliver');
	await expect(alpha).toContainText('Waiting for you');
	// UX 11.2: "Late" only with the studio's reason (Beta has none): the card keeps its one state.
	await expect(cards(page).filter({ hasText: 'Beta' })).toContainText('With the studio');
	await expect(cards(page).filter({ hasText: 'Beta' })).not.toContainText('Late');
});

test('a_reviewer_with_one_project_lands_on_it_and_reads_names', async ({ page }) => {
	// Dev reviews Alpha: the review is his; the plan and the date change are Riya's.
	await signInAs(page, fx.client_reviewer_email);
	await open(page, '/');
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}$`));
	await expect(needsBox(page).getByRole('link', { name: /^Review / })).toBeVisible();
	await expect(waitingBox(page).locator('[data-key]')).toHaveCount(2);
	await expect(waitingBox(page)).toContainText('Riya is confirming the dates');
	await expect(page.getByRole('button', { name: /^(Confirm|Yes,|No,)/ })).toHaveCount(0);
	// UX 11.8: every client person reads the Team page (was People); he cannot invite, so it has no
	// Invite button.
	await expect(page.getByRole('link', { name: 'Team', exact: true })).toBeVisible();
	await open(page, `/projects/${fx.projects.alpha}/people`);
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}/people$`));
	await expect(page.getByRole('button', { name: 'Invite someone' })).toHaveCount(0);
});

test('the_picked_date_answer_is_pressed_and_has_its_own_surface_and_other_dates_can_be_asked_for', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const box = needsBox(page);
	// "Ask for other dates" is the way out of the question (it was "Something doesn't work").
	await expect(box.getByRole('button', { name: 'Ask for other dates' })).toBeVisible();
	const yes = box.getByRole('button', { name: /^Yes, / });
	const no = box.getByRole('button', { name: /^No, / });
	await expect(yes).toHaveAttribute('aria-pressed', 'false');
	const plain = await no.evaluate((el) => getComputedStyle(el).backgroundColor);
	await yes.click();
	await expect(yes).toHaveAttribute('aria-pressed', 'true');
	await expect(no).toHaveAttribute('aria-pressed', 'false');
	// The chosen one has its own surface (not colour of the words alone).
	// (The fill eases in over 120 ms: read it once it has settled.)
	await expect
		.poll(() => yes.evaluate((el) => getComputedStyle(el).backgroundColor), { message: 'the picked answer has the selected surface' })
		.not.toBe(plain);
});

test('a_new_colleague_can_comment_unless_ticked', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}/people`);
	const html = (await page.content()).replace(/<style[\s\S]*?<\/style>/g, '');
	// Names and what they may do; never an address of a colleague.
	expect(html).not.toContain('dev@kestrel.com');
	await page.getByRole('button', { name: 'Add a colleague' }).click();
	// UX 12.2: the box also says it lets them send everyone's comments.
	await expect(page.getByLabel("Can also approve, confirm dates and send everyone's comments")).not.toBeChecked();
	await page.getByRole('button', { name: 'Send invitation' }).click();
	await expect(page.getByLabel('Name')).toBeFocused();
	await page.getByLabel('Name').fill('Kim Client');
	await page.getByLabel('Email or WhatsApp number').fill('kim@kestrel.example');
	const [req] = await Promise.all([
		page.waitForRequest((r) => r.url().endsWith('/invitations') && r.method() === 'POST'),
		page.getByRole('button', { name: 'Send invitation' }).click()
	]);
	const roles = (await (await page.request.get(`/api/projects/${fx.projects.alpha}/people`)).json()).roles as {
		id: string;
		can_confirm: boolean;
	}[];
	expect(roles.find((r) => r.id === req.postDataJSON().role_id)?.can_confirm).toBe(false);
	// Said on the page until they sign in, also after a reload, so nobody invites twice.
	await expect(page.getByTestId('just-invited')).toContainText('Kim Client');
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('just-invited')).toContainText('Invitation sent');
});

test('single_project_opens_directly_and_says_nothing_is_needed', async ({ page, request }) => {
	// The seed's own client has one project and nothing waiting.
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok()).toBeTruthy();
	const { project_visible } = (await seed.json()) as { project_visible: string };
	await signInAs(page, 'riya@kestrel.com');
	await open(page, '/');
	await expect(page).toHaveURL(new RegExp(`/projects/${project_visible}$`));
	await expect(needsBox(page)).toContainText('Nothing for you right now');
	await expect(waitingBox(page)).toHaveCount(0);
	await expect(page.getByRole('link', { name: 'Back to Your projects', exact: true })).toHaveCount(0);
});

test('recorded_item_leaves_the_home', async ({ page, browser }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('3 things for you');
	await expect(needsBox(page)).toContainText('confirm the dates');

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
	// The plan is gone; its date question now stands on its own.
	await expect(needsBox(page)).not.toContainText(/confirm the dates/i);
	await expect(needsBox(page)).toContainText('Move Final delivery to');
	// How it was agreed is in that project's history.
	await open(page, `/projects/${fx.projects.alpha}/history`);
	await expect(page.getByRole('list', { name: 'History' }).getByRole('listitem').first()).toContainText(
		'on a call. Added by the studio'
	);
});

test('someone_taken_off_their_last_project_is_told_whom_to_ask', async ({ page, browser }) => {
	await signInAs(page, fx.client_reviewer_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const lead = await leadPage(browser);
	const base = `/api/projects/${fx.projects.alpha}/people`;
	const people = (await (await lead.request.get(base)).json()) as { people: { user_id: string; name: string }[] };
	const dev = people.people.find((p) => p.name === 'Dev')!;
	expect((await lead.request.delete(`${base}/${dev.user_id}`)).status()).toBe(204);
	await page.goto(`/projects/${fx.projects.alpha}`);
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	await expect(page.locator('main')).toContainText('ask your contact at the studio');
	expect(await page.locator('body').innerText()).not.toContain('Alpha');
	await page.goto('/');
	await expect(page.locator('main')).toContainText('You are not on a project right now');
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
	expect(hrefs.length).toBe(3);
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
