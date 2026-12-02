import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// Plan 5 S5: client fixes in My work. The fixture gives Meera one fix: comment #4 on the
// "Hero review" milestone, logged by the studio and recorded on a call yesterday.
test.use({ baseURL: WEB });

interface Fixture {
	artist_email: string;
	project: string;
	fix: { comment: string; version: string; file: string };
}
let fx: Fixture;

test.beforeEach(async ({ request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok(), 'the test seed must succeed').toBeTruthy();
	const sched = await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(sched.ok(), await sched.text()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true } });
	expect(mine.ok(), await mine.text()).toBeTruthy();
	fx = await mine.json();
});

async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

test('fix_card_reads_from_the_clients_call_and_names_no_client', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.locator(`[data-work-fix="${fx.fix.comment}"]`);
	await expect(card).toBeVisible();
	await expect(card).toContainText('Fix #4');
	await expect(card).toContainText('Make the cap darker');
	await expect(card.getByTestId('fix-source')).toHaveText(/^From the client's call, \d{1,2} [A-Z][a-z]{2}$/);
	await expect(card).not.toContainText('Riya');
	// It is in the block "From the client", first on the page.
	await expect(card.locator('xpath=ancestor::section[@data-work-fixes]')).toBeVisible();
	await expect(page.getByRole('heading', { level: 2 }).first()).toHaveText('1 comment from the client to fix');
	const axe = await new AxeBuilder({ page }).analyze();
	expect(axe.violations).toEqual([]);
});

test('fix_card_deep_link_opens_the_frame', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	const card = page.locator(`[data-work-fix="${fx.fix.comment}"]`);
	await card.getByTestId('fix-link').click();
	const want = `/projects/${fx.project}/versions/${fx.fix.version}?item=${fx.fix.file}&comment=${fx.fix.comment}`;
	await page.waitForURL((u) => u.pathname + u.search === want);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByText('Make the cap darker').first()).toBeVisible();
});
