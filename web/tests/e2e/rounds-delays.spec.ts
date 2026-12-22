/**
 * Review rounds on each review milestone, delays and pausing (owner decision, 18 Dec 2026;
 * docs/superpowers/specs/2026-12-18-rounds-and-delays-design.md). Each flow runs on a laptop and
 * on a 390 px phone, from the review fixture (`POST /api/test/review-fixture`).
 *
 * From web/:  npx playwright test rounds-delays
 */
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

interface Person {
	user_id: string;
	email: string;
}
interface Fixture {
	project_id: string;
	milestone_id: string;
	version_id: string;
	items: { item_id: string; slot_id: string; file_id: string }[];
	lead: Person;
	client_lead: Person | null;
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

async function go(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

/** Nothing on the page scrolls sideways (the 390 px phone above all). */
async function fitsTheScreen(page: Page) {
	const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(wide).toBeLessThanOrEqual(1);
}

for (const [width, viewport] of [
	['a laptop', { width: 1280, height: 800 }],
	['a 390px phone', { width: 390, height: 844 }]
] as const) {
	test.describe(`on ${width}`, () => {
		test.use({ viewport });

		test('rounds counted on each review milestone name the step', async ({ page }) => {
			const f = await fixture(page, { state: 'shared', round_limit: 1, round_mode: 'milestone' });
			await signInAs(page, f.client_lead!.email);
			const draft = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`, {
				data: { item_id: f.items[0].item_id, body: 'Warmer light, please.', anchor: { kind: 'point', x: 0.5, y: 0.5 } }
			});
			expect(draft.status()).toBe(201);
			// The next round is the step's own: round 1 of 1 on it, named.
			const panel = await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/round`);
			expect(panel.ok()).toBeTruthy();
			const next = ((await panel.json()) as { round_next: { number: number; limit: number; extra: boolean; step?: string } }).round_next;
			expect(next).toMatchObject({ number: 1, limit: 1, extra: false });
			expect(next.step).toBeTruthy();
			await go(page, `/projects/${f.project_id}/versions/${f.version_id}`);
			await fitsTheScreen(page);
			// The project page says how rounds are counted, beside the review.
			await go(page, `/projects/${f.project_id}`);
			await expect(page.getByTestId('rounds-near-review')).toContainText(/feedback round on /);
			await fitsTheScreen(page);
			// The studio reads the mode too, and it is fixed only once a round is sent.
			await signInAs(page, f.lead.email);
			await go(page, `/projects/${f.project_id}`);
			await expect(page.getByTestId('rounds-used')).toContainText('Review rounds: 1 on each review milestone');
		});

		test('a project put on hold says so to the client, and comes back', async ({ page }) => {
			const f = await fixture(page, { state: 'shared' });
			await signInAs(page, f.lead.email);
			await go(page, `/projects/${f.project_id}`);
			await page.getByRole('button', { name: /^More for / }).first().click();
			await page.getByRole('menuitem', { name: 'Put the project on hold' }).click();
			const dialog = page.getByRole('dialog', { name: 'Put the project on hold?' });
			await dialog.getByLabel(/^Reason/).fill('Waiting for the new packaging artwork.');
			await dialog.getByRole('button', { name: 'Put on hold' }).click();
			await expect(dialog).toHaveCount(0);
			await expect(page.getByTestId('on-hold')).toContainText('On hold since');
			await fitsTheScreen(page);

			// The client reads it, with the reason; no lateness count.
			await signInAs(page, f.client_lead!.email);
			await go(page, `/projects/${f.project_id}`);
			await expect(page.getByTestId('on-hold')).toContainText('On hold since');
			await expect(page.getByTestId('on-hold')).toContainText('Waiting for the new packaging artwork.');
			await fitsTheScreen(page);

			// Picked up the same day: nothing to move, the hold ends.
			await signInAs(page, f.lead.email);
			await go(page, `/projects/${f.project_id}`);
			await page.getByRole('button', { name: 'Resume…' }).click();
			const resume = page.getByRole('dialog', { name: 'Pick the project up again' });
			await expect(resume.getByTestId('resume-line')).toContainText('no date moves');
			await resume.getByRole('button', { name: 'Resume, keep dates' }).click();
			await expect(page.getByTestId('on-hold')).toHaveCount(0);
		});

		test('late feedback is suggested and the dates move with one press', async ({ page }) => {
			const f = await fixture(page, { state: 'overdue' });
			await signInAs(page, f.lead.email);
			await go(page, `/projects/${f.project_id}`);
			const banner = page.getByTestId('delay-suggestion').filter({ has: page.getByRole('heading', { name: /feedback on .+ late$/ }) });
			await expect(banner).toBeVisible();
			// On a laptop the new dates stand beside the words; on a phone they unfold.
			if (viewport.width < 768) await banner.getByText(/^See the/).click();
			await expect(banner.getByTestId('delay-moves')).toBeVisible();
			await fitsTheScreen(page);
			await banner.getByRole('button', { name: 'Move dates now' }).click();
			await expect(page.getByText(/Dates moved\./).first()).toBeVisible();
			await expect(page.getByTestId('delay-suggestion').filter({ has: page.getByRole('heading', { name: /feedback on .+ late$/ }) })).toHaveCount(0);
		});

		test('the studio is late: the client approves the new dates with one press', async ({ page }) => {
			// The fixture is built on the seed's studio and Lead.
			const seed = await page.request.post(`${API}/api/test/seed`);
			expect(seed.ok()).toBeTruthy();
			const { lead_email } = (await seed.json()) as { lead_email: string };
			const made = await page.request.post(`${API}/api/test/client-home-fixture`, { data: { size: 'big' } });
			expect(made.ok()).toBeTruthy();
			const { long_run, client_lead_email } = (await made.json()) as { long_run: string; client_lead_email: string };
			await signInAs(page, lead_email);
			await go(page, `/projects/${long_run}`);
			const banner = page.locator('[data-testid="delay-suggestion"][data-cause="studio_late"]');
			// What the row in "Now" offered about it is in the banner's "…": the client can be told why.
			await banner.getByRole('button', { name: /^More for / }).click();
			await page.getByRole('menuitem', { name: 'Tell the client why it is late' }).click();
			await expect(page.getByRole('dialog', { name: /^(Why|Note|Reason)/ })).toBeVisible();
			await page.keyboard.press('Escape');
			await expect(page.getByRole('dialog')).toHaveCount(0);
			await banner.getByRole('button', { name: /^Ask .+ to approve…$/ }).click();
			const dialog = page.getByRole('dialog', { name: /^New date for / });
			await dialog.getByLabel(/^Why, for /).fill('The render farm needs two more days.');
			await fitsTheScreen(page);
			await dialog.getByRole('button', { name: /^Ask .+ to approve$/ }).click();
			await expect(dialog).toHaveCount(0);
			await expect(page.getByText(/^Asked .+ to approve the new dates\./).first()).toBeVisible();
			// Asked: not suggested again while it waits.
			await expect(banner).toHaveCount(0);

			await signInAs(page, client_lead_email);
			await go(page, `/projects/${long_run}`);
			const group = page.getByTestId('date-change-group');
			await expect(group).toHaveCount(1);
			await expect(group).toContainText('The render farm needs two more days.');
			await fitsTheScreen(page);
			// Yes and No weigh the same (neither is orange); No can say why.
			await expect(group.getByRole('button', { name: 'Approve the new dates' })).toHaveClass(/quiet/);
			await group.getByRole('button', { name: 'Keep the dates' }).click();
			await expect(group.getByLabel('Tell the studio why (optional)')).toBeVisible();
			await group.getByRole('button', { name: 'Back' }).click();
			await group.getByRole('button', { name: 'Approve the new dates' }).click();
			await expect(group).toHaveCount(0);
		});

		test('Create offers rounds on each review milestone, and the plan rows say them', async ({ page, request }) => {
			const seed = await request.post(`${API}/api/test/seed`);
			expect(seed.ok()).toBeTruthy();
			const { lead_email } = (await seed.json()) as { lead_email: string };
			await signInAs(page, lead_email);
			await go(page, '/projects/new');
			await page.getByTestId('draft-settings').getByRole('button', { name: /^Change/ }).click();
			await pickOption(page.getByLabel('How review rounds are counted'), 'On each review milestone');
			await expect(page.getByTestId('draft-settings')).toContainText('3 review rounds on each review milestone');
			await expect(page.getByTestId('row-rounds').first()).toContainText('3 review rounds');
			await fitsTheScreen(page);
		});
	});
}
