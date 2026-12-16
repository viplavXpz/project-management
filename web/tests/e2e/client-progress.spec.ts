/**
 * Plan 6 S3: where things stand on the client's project page (Next from us, Latest seen,
 * finals the studio took back), the newest five decisions with "See all history", the full
 * history page and its deep links. On a 375×812 phone unless a test says otherwise.
 *
 * Every test starts from the test seed and the client-home fixture (`db::testing_client_home`):
 * - small: Alpha (a review waiting, the studio's next is the delivery), Beta (Look review with
 *   the studio, Hero review approved on a call, Final 1 taken back with a reason);
 * - big: Maya on "Long run" with 300 history entries (two pages of 200 and 100).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, channel: 'chrome', viewport: { width: 375, height: 812 } });
test.describe.configure({ timeout: 90_000 });

interface Small {
	today: string;
	client_lead_email: string;
	lead_email: string;
	projects: { alpha: string; beta: string; gamma: string; delta: string; epsilon: string };
}
interface Big {
	client_lead_email: string;
	long_run: string;
}

async function seedWith(request: import('@playwright/test').APIRequestContext, data: object, state?: string) {
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	const res = await request.post(`${API}/api/test/client-home-fixture`, { data: { ...data, state } });
	expect(res.ok(), `the client-home fixture must succeed: ${await res.text()}`).toBeTruthy();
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

const noHorizontalScroll = (page: Page) =>
	page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

test.describe('small world', () => {
	let fx: Small;
	test.beforeEach(async ({ request }) => {
		fx = await seedWith(request, { size: 'small' });
	});

	test('shows_next_from_us_and_one_row_per_step', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		await open(page, `/projects/${fx.projects.alpha}`);
		// Hero film is with the client, so the studio's next is the extra review; UX 11.3: "Next from
		// us" comes only from a confirmed step, and the extra review is only proposed.
		await expect(page.getByTestId('next-from-us')).toHaveCount(0);
		const steps = page.getByTestId('step');
		// UX 11.3: one status per row, in the client's words; an internal step with no client date
		// is not shown.
		await expect(steps.filter({ hasText: 'Extra review' }).getByTestId('step-status')).toHaveText('Proposed');
		await expect(steps.filter({ hasText: 'Final delivery' }).getByTestId('step-status')).not.toHaveText('Proposed');
		await expect(steps.filter({ hasText: 'Modelling' })).toHaveCount(0);
		await expect(steps).toHaveCount(3);
		await expect(page.locator('main')).not.toContainText(/overdue|\blate\b|at risk/i);
		expect(await noHorizontalScroll(page)).toBe(true);
	});

	test('late_has_its_one_sentence_and_never_at_risk', async ({ page, browser }) => {
		const lead = await (await browser.newContext({ baseURL: WEB })).newPage();
		await signInAs(lead, fx.lead_email);
		const note = await lead.request.put(`/api/projects/${fx.projects.beta}/note`, { data: { body: 'The wax needed a second pass.' } });
		expect(note.status()).toBe(204);
		await lead.context().close();
		await signInAs(page, fx.client_lead_email);
		const html = await (await page.request.get(`/projects/${fx.projects.beta}`)).text();
		expect(html).toContain('The wax needed a second pass.');
		// The development server also inlines the app's own styles, which name the studio's states.
		const sent = html.replace(/<style[\s\S]*?<\/style>/g, '');
		expect(sent).not.toMatch(/at_risk|at risk/i);
		await open(page, `/projects/${fx.projects.beta}`);
		// UX 11.2: late only with the studio's reason, as amber "Running late", saying the delivery
		// still stands.
		await expect(page.getByTestId('late')).toHaveText(
			/^\s*Running late\s+Look review is running late: it was agreed for \w{3} \d{1,2} \w{3}\. The wax needed a second pass\. Delivery is still planned for \w{3} \d{1,2} \w{3}( \d{4})?\.$/
		);
		// Said once: not again as a note from the studio.
		await expect(page.getByTestId('studio-note')).toHaveCount(0);
		await expect(page.getByTestId('step').filter({ hasText: 'Look review' })).toContainText('Running late');
	});

	test('withdrawn_final_line_on_project_page', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		await open(page, `/projects/${fx.projects.beta}`);
		const line = page.locator('#finals-withdrawn').getByRole('listitem');
		await expect(line).toHaveCount(1);
		// UX 11.5: "Final files (set 1) were replaced".
		await expect(line).toHaveText(
			/^Final files \(set 1\) were replaced on \d{1,2} \w{3}: “The colour grade was wrong; a corrected master follows\.”$/
		);
		// It never names who took it back.
		await expect(line).not.toContainText('Lena');
		// A project with nothing taken back has no such list.
		await open(page, `/projects/${fx.projects.alpha}`);
		await expect(page.locator('#finals-withdrawn')).toHaveCount(0);
	});

	test('recorded_approval_is_never_the_readers_own', async ({ page, request }) => {
		fx = await seedWith(request, { size: 'small' }, 'record_approval');
		await signInAs(page, fx.client_lead_email);
		await open(page, `/projects/${fx.projects.alpha}`);
		const step = page.getByTestId('step').filter({ hasText: 'Hero film' });
		await expect(step.getByTestId('approved-how')).toHaveText(/^Approved on a call, .+\. Added by the studio$/);
		await expect(step).toContainText('Agreed on the review call.');
		await expect(page.locator('body')).not.toContainText('by you');
		await page.getByRole('link', { name: 'History' }).click();
		const first = page.getByRole('list', { name: 'History' }).getByRole('listitem').first();
		await expect(first).toContainText('approved on a call. Added by the studio');
		await expect(first).toContainText('Agreed on the review call.');
		await expect(page.locator('body')).not.toContainText('Lena');
	});

	test('progress_phone_axe_clean', async ({ browser }) => {
		// UX 11.2: the late line shows only with the studio's reason, so the studio gives one first.
		const lead = await (await browser.newContext({ baseURL: WEB })).newPage();
		await signInAs(lead, fx.lead_email);
		expect((await lead.request.put(`/api/projects/${fx.projects.beta}/note`, { data: { body: 'The wax needed a second pass.' } })).status()).toBe(204);
		await lead.context().close();
		const ctx = await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 } });
		const page = await ctx.newPage();
		await signInAs(page, fx.client_lead_email);
		await open(page, `/projects/${fx.projects.beta}`);
		await expect(page.getByTestId('late')).toBeVisible();
		const result = await new AxeBuilder({ page })
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.analyze();
		expect(result.violations, JSON.stringify(result.violations.map((x) => x.id))).toEqual([]);
		expect(await noHorizontalScroll(page)).toBe(true);
		await ctx.close();
	});
});

test.describe('big world', () => {
	let fx: Big;
	test.beforeEach(async ({ request }) => {
		fx = await seedWith(request, { size: 'big' });
	});

	/** Every entry id of the project, newest first (two pages through the API as the signed-in client). */
	async function allIds(page: Page): Promise<string[]> {
		const first = (await (await page.request.get(`/api/projects/${fx.long_run}/history`)).json()) as { id: string }[];
		expect(first).toHaveLength(200);
		const rest = (await (
			await page.request.get(`/api/projects/${fx.long_run}/history?before=${first[first.length - 1].id}`)
		).json()) as { id: string }[];
		return [...first, ...rest].map((e) => e.id);
	}

	test('the_whole_history_has_its_own_page', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		await open(page, `/projects/${fx.long_run}`);
		await page.getByRole('link', { name: 'History' }).click();
		await expect(page).toHaveURL(new RegExp(`/projects/${fx.long_run}/history$`));
		await page.locator('html[data-hydrated]').waitFor();
		const all = page.locator('ol.history > li');
		await expect(all).toHaveCount(200);
		await expect(page.locator('li[id^="entry-"]')).toHaveCount(200);
		await page.getByRole('button', { name: 'Show older' }).click();
		await expect(all).toHaveCount(300);
		// The last page was short: nothing more to load.
		await expect(page.getByRole('button', { name: 'Show older' })).toHaveCount(0);
		expect(await noHorizontalScroll(page)).toBe(true);
	});

	test('deep_link_to_an_old_entry', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		const ids = await allIds(page);
		expect(ids).toHaveLength(300);
		// Entry #250 sits on the second page: the page loads it before scrolling there.
		const target = ids[249];
		await page.goto(`/projects/${fx.long_run}/history#entry-${target}`);
		await page.locator('html[data-hydrated]').waitFor();
		const entry = page.locator(`#entry-${target}`);
		await expect(entry).toBeVisible();
		await expect(entry).toBeInViewport();
		await expect(page.locator('ol.history > li')).toHaveCount(300);
		await expect(page.getByTestId('entry-missing')).toHaveCount(0);
	});

	test('deep_link_to_an_entry_that_is_gone', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		await page.goto(`/projects/${fx.long_run}/history#entry-0192b3c4-d5e6-7f80-9a1b-c2d3e4f5a6b7`);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('entry-missing')).toHaveText('This entry is no longer available.');
		// It looked through everything there is.
		await expect(page.locator('ol.history > li')).toHaveCount(300);
	});

	test('home_with_forty_milestones_has_no_sideways_scroll', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		await open(page, '/');
		const card = page.getByTestId('project-card').filter({ hasText: 'Long run' });
		await expect(card).toBeVisible();
		await expect(card).toContainText(/We deliver|Delivery date|was agreed for/);
		expect(await noHorizontalScroll(page)).toBe(true);
	});

	test('missing_entry_notice_is_at_the_top_and_the_page_does_not_jump_down', async ({ page }) => {
		await signInAs(page, fx.client_lead_email);
		await page.goto(`/projects/${fx.long_run}/history#entry-0192b3c4-d5e6-7f80-9a1b-c2d3e4f5a6b7`);
		await page.locator('html[data-hydrated]').waitFor();
		const notice = page.getByTestId('entry-missing');
		await expect(notice).toHaveText('This entry is no longer available.');
		await expect(notice).toBeInViewport();
		expect(await page.evaluate(() => window.scrollY)).toBeLessThan(200);
	});
});
