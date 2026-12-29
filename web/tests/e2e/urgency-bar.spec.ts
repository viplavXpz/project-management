/**
 * The bar ("Day 3 of 6, 3 working days left") on the client's project page, the client's home and
 * the Lead's home, on a phone (390) and a desktop (1440), axe clean, no sideways scroll. Colour is
 * never alone: the words are read, not the colour. The fixture is the client-home one (Alpha waits
 * on Riya: plan, a date question, Hero film). The browser suite is run once, at the gate.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, channel: 'chrome' });
test.describe.configure({ timeout: 90_000 });

const WORDS = /^(Day \d+ of \d+, \d+ working days? left|Last day, until 18:00 IST|\d+ working days? late)$/;

let fx: { lead_email: string; client_lead_email: string; projects: { alpha: string } };

test.beforeEach(async ({ request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const res = await request.post(`${API}/api/test/client-home-fixture`, { data: { size: 'small' } });
	expect(res.ok(), await res.text()).toBeTruthy();
	fx = await res.json();
});

async function open(page: Page, email: string, path: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

async function clean(page: Page) {
	const results = await new AxeBuilder({ page }).analyze();
	expect(results.violations, JSON.stringify(results.violations.map((v) => v.id))).toEqual([]);
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
}

for (const [name, size] of [['phone', { width: 390, height: 844 }], ['desktop', { width: 1440, height: 900 }]] as const) {
	test.describe(name, () => {
		test.use({ viewport: size });

		test('client_project_shows_the_bar_in_words', async ({ page }) => {
			await open(page, fx.client_lead_email, `/projects/${fx.projects.alpha}`);
			const words = page.getByTestId('turn-card').getByTestId('day-bar-words');
			expect(await words.count()).toBeGreaterThan(0);
			for (const w of await words.allTextContents()) expect(w).toMatch(WORDS);
			// The answer's date stays beside each bar.
			await expect(page.getByTestId('turn-card').getByTestId('day-bar-due').first()).toHaveText(/^Your answer (by|was due) \w{3} \d{1,2} \w{3}(?: \d{4})?, 18:00 IST$/);
			await clean(page);
		});

		test('client_home_shows_a_small_bar_in_each_row', async ({ page }) => {
			await open(page, fx.client_lead_email, '/');
			const rows = page.locator('#needs-you').getByTestId('need');
			for (const row of await rows.all()) await expect(row.getByTestId('day-bar-words')).toHaveText(WORDS);
			await clean(page);
		});

		test('lead_home_shows_the_bar_on_waiting_rows', async ({ page }) => {
			await open(page, fx.lead_email, '/');
			const rows = page.getByTestId('waiting').getByTestId('thing');
			for (const row of await rows.all()) await expect(row.getByTestId('day-bar-words')).toHaveText(WORDS);
			await clean(page);
		});
	});
}
