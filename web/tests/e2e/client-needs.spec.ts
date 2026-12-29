/**
 * The client's "Your turn" card comes from the server's one rule (`GET …/progress`, Plan 6 S1;
 * redesign W2): the plan with the open date question in one card, then the review.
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

test('lead_sees_plan_with_the_date_question_then_the_review', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const box = action(page);
	await expect(box.getByRole('heading', { level: 2 })).toHaveText('Your turn: confirm the changed dates');
	// The date moved into the bar: the words say how many working days are left.
	await expect(box.getByTestId('day-bar-words').first()).toHaveText(
		/^(Day \d+ of \d+, \d+ working days? left|Last day, until 18:00 IST|\d+ working days? late)$/
	);
	const plan = box.getByTestId('action-plan');
	await expect(plan.getByRole('button', { name: 'Confirm these dates' })).toBeVisible();
	// One date per step: the one the studio wants to move stands as a question, with equal answers.
	const change = plan.getByTestId('action-date-change');
	await expect(change).toContainText(/Can Final delivery move from \w{3} \d{1,2} \w{3}.* to \w{3} \d{1,2} \w{3}/);
	const yes = change.getByRole('button', { name: /^Yes, / });
	const no = change.getByRole('button', { name: /^No, / });
	const look = (b: typeof yes) =>
		b.evaluate((e) => [getComputedStyle(e).backgroundColor, getComputedStyle(e).color, e.clientHeight, e.clientWidth]);
	// The buttons fade in from disabled: compare them once they are at rest.
	await expect.poll(async () => JSON.stringify(await look(yes)) === JSON.stringify(await look(no))).toBe(true);
	await expect(yes).toHaveClass(/quiet/);
	await expect(plan.getByRole('listitem').filter({ hasText: 'Extra review' })).toContainText('New');
	await expect(plan.getByRole('listitem').filter({ hasText: 'Hero film' })).not.toContainText('New');
	// Internal steps are not part of what is agreed.
	await expect(plan).not.toContainText('Modelling');
	const review = box.getByTestId('action-review');
	await expect(review).toContainText('Then: review Hero film, Version 1');
	// The bar says how long; the answer's date stays beside it.
	await expect(review.getByTestId('day-bar-words')).toHaveText(/Day \d+ of \d+, \d+ working days? left|Last day, until 18:00 IST|\d+ working days? late/);
	await expect(review).toContainText(/Your answer (by|was due) \w{3} \d{1,2} \w{3}(?: \d{4})?, 18:00 IST/);
	await expect(review.getByTestId('action-drafts')).toHaveText('2 comments not sent yet');
	await expect(page.getByTestId('cannot-finish')).toHaveCount(0);
	// Never a lateness word for the client; no horizontal scroll on a phone.
	await expect(box).not.toContainText(/overdue|\blate\b|at risk/i);
	const scroll = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(scroll).toBeLessThanOrEqual(0);
});

test('two_taps_confirm_the_plan_and_answer_the_date', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const box = action(page);
	// Without an answer nothing is sent: the question is named and gets the focus.
	let sent = 0;
	page.on('request', (r) => {
		if (r.url().endsWith('/plan/confirm')) sent += 1;
	});
	// The button waits (disabled) until the question has an answer, and says why.
	await expect(box.getByRole('button', { name: 'Confirm these dates' })).toBeDisabled();
	await expect(box).toContainText('Choose Yes or No for the question first.');
	const yes = box.getByRole('button', { name: /^Yes, / });
	expect(sent).toBe(0);

	await yes.click();
	await expect(yes).toHaveAttribute('aria-pressed', 'true');
	await box.getByRole('button', { name: 'Confirm these dates' }).click();
	await expect(box.getByTestId('action-plan')).toHaveCount(0);
	await expect(page.getByTestId('action-date-change')).toHaveCount(0);
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(page.getByTestId('plan-confirmed')).toContainText('Dates confirmed');
	const base = `/api/projects/${fx.projects.alpha}`;
	const changes = (await (await page.request.get(`${base}/date-changes`)).json()) as { id: string; status: string }[];
	expect(changes.find((c) => c.id === fx.alpha.change)?.status).toBe('approved');
	expect((await (await page.request.get(`${base}/plan`)).json()).plan_status).toBe('confirmed');
});

test('a_confirmation_that_does_not_arrive_is_never_shown_as_done', async ({ page, context }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const box = action(page);
	await box.getByRole('button', { name: /^No, / }).click();
	await context.setOffline(true);
	await box.getByRole('button', { name: 'Confirm these dates' }).click();
	await expect(box.getByRole('alert')).toContainText('Not confirmed. Check your connection and try again.');
	await expect(box.getByTestId('action-plan')).toBeVisible();
	await expect(box.getByRole('button', { name: /^No, / })).toHaveAttribute('aria-pressed', 'true');
	await context.setOffline(false);
	// The plan arrives but the answer does not: the question stays, and the page says so.
	await page.route('**/api/date-changes/*/decide', (r) => r.abort());
	await box.getByRole('button', { name: 'Confirm these dates' }).click();
	await expect(page.getByRole('alert')).toContainText('The dates are confirmed. Your answer about Final delivery was not saved');
	await expect(page.getByTestId('action-date-change')).toContainText('move Final delivery to');
	await page.unroute('**/api/date-changes/*/decide');
	await page.getByRole('button', { name: /^No, keep/ }).click();
	await page.getByLabel('Tell the studio why (optional)').fill('Our launch is fixed');
	await page.getByRole('button', { name: /^No, keep/ }).click();
	await expect(page.getByTestId('action-date-change')).toHaveCount(0);
});

test('ask_for_other_dates_reaches_the_studio_and_the_plan_stays', async ({ page, context }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const text = 'Friday is a holiday here. Can it move?';
	await page.getByRole('button', { name: 'Ask for other dates' }).click();
	await page.getByLabel("What doesn't work?").fill(text);
	// Typed text survives a reload and a lost connection.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByLabel("What doesn't work?")).toHaveValue(text);
	await context.setOffline(true);
	await page.getByRole('button', { name: /^Send to / }).click();
	await expect(page.getByRole('alert')).toContainText('Not sent. Your text is kept.');
	await expect(page.getByLabel("What doesn't work?")).toHaveValue(text);
	await context.setOffline(false);
	await page.getByRole('button', { name: /^Send to / }).click();
	await expect(page.getByTestId('plan-question')).toContainText(`You asked: “${text}”`);
	await expect(page.getByRole('button', { name: 'Confirm these dates' })).toBeVisible();
});

test('reviewer_reads_who_is_doing_it_by_name', async ({ page }) => {
	// Dev reviews Alpha: the plan and the change are Riya's; the review is his too (any member
	// sends on Alpha).
	await signInAs(page, fx.client_reviewer_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const waiting = page.locator('#waiting-for-lead');
	await expect(action(page).getByRole('heading', { level: 2 })).toHaveText('Your turn: review Hero film, Version 1');
	await expect(waiting.getByTestId('action-plan')).toHaveText('Riya is confirming the dates');
	await expect(waiting.getByTestId('action-date-change')).toContainText('Riya is answering about');
	await expect(page.getByRole('button', { name: /^(Confirm|Yes,|No,)/ })).toHaveCount(0);
	await expect(action(page).getByTestId('cannot-finish')).toHaveCount(0);

	// Riya is a reviewer on Epsilon (client lead only) and its only member: nobody there can
	// finish it, so the page says whom to ask (P-2).
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.epsilon}`);
	await expect(action(page).getByTestId('cannot-finish')).toHaveText(
		'No one on your side can send or approve here. Ask Asha.'
	);
	await expect(page.getByRole('link', { name: /^Review / })).toBeVisible();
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
	await expect(box.getByRole('button', { name: 'Yes, move it' })).toBeVisible();
	await expect(box.locator('[data-key]')).toHaveCount(2);
});

test('review_button_opens_the_version', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	const link = action(page).getByTestId('action-review').getByRole('link', { name: /^Review / });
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
	await expect(change).toContainText('Can Final delivery move from');
	// The other anchors exist for Plan 7's links.
	await expect(page.locator('#plan')).toHaveCount(1);
	await expect(page.locator('#needs-you')).toHaveCount(1);
});

// ---- Plan 6 fix round, part B ----

test('signed_out_deep_link_keeps_its_fragment_through_sign_in', async ({ page, request }) => {
	const link = `/projects/${fx.projects.alpha}#change-${fx.alpha.change}`;
	await page.goto(link);
	await expect(page).toHaveURL(/\/sign-in\?return_to=/);
	await page.locator('html[data-hydrated]').waitFor();
	const emailOf = async (to: string) => {
		const res = await request.get(`${API}/api/test/last-email`, { params: { to } });
		return res.ok() ? (/(\d{6})/.exec((await res.json()).text)?.[1] ?? null) : null;
	};
	const before = await emailOf(fx.client_lead_email);
	await page.getByLabel('Email or WhatsApp number').fill(fx.client_lead_email);
	await page.getByRole('button', { name: 'Send me a code' }).click();
	await expect(page).toHaveURL(/\/sign-in\/code/);
	let code: string | null = before;
	for (let i = 0; i < 40 && (!code || code === before); i++) {
		await new Promise((r) => setTimeout(r, 250));
		code = await emailOf(fx.client_lead_email);
	}
	await page.getByLabel('6-digit code').fill(code ?? '');
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}#change-${fx.alpha.change}$`));
	const change = page.locator(`#change-${fx.alpha.change}`);
	await expect(change).toBeVisible();
	await expect(change).toBeInViewport();
});

test('next_from_us_and_the_version_stand_once', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, `/projects/${fx.projects.alpha}`);
	// UX 11.3: "Next from us" comes only from a confirmed step; Alpha's next one is not agreed yet,
	// so the line is not drawn at all (never twice).
	await expect(page.getByTestId('next-from-us')).toHaveCount(0);
	const step = page.getByTestId('step').filter({ hasText: 'Hero film' });
	await expect(step.getByRole('link', { name: 'Hero film, Version 1' })).toHaveAttribute('href', /\/versions\/[0-9a-f-]{36}$/);
	// UX 11.3: one status per row, in the client's words.
	await expect(step.getByTestId('step-status')).toHaveText('With you');
});

test('home_skip_link_jumps_past_needs_you', async ({ page }) => {
	await signInAs(page, fx.client_lead_email);
	await open(page, '/');
	const skip = page.getByRole('link', { name: 'Skip to your projects' });
	await skip.focus();
	await expect(skip).toBeVisible();
	await page.keyboard.press('Enter');
	await expect(page.locator('#projects-box h2')).toBeFocused();
});
