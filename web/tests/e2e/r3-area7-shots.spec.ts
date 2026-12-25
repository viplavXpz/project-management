/** TEMPORARY: round-3 area 7 screenshots. Deleted before the final commit. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.setTimeout(180_000);

let f: SalesFixture;
const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok()).toBeTruthy();
	f = await salesFixture(request);
});

async function shot(page: Page, name: string, full = false) {
	await page.waitForTimeout(400);
	await page.screenshot({ path: `test-results/r3-area7/${name}.png`, fullPage: full });
}
async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
	await page.waitForTimeout(600);
}
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);
const ist = (plus: number) => {
	const d = new Date(Date.now() + plus * 86_400_000);
	return d.toLocaleDateString('en-CA', { timeZone: 'Asia/Kolkata' });
};

async function dates(page: Page) {
	for (const [i, p] of mine().slice(0, 4).entries()) {
		const detail = await (await page.request.get(`/api/sales/people/${p.id}`)).json();
		await page.request.patch(`/api/sales/people/${p.id}`, {
			data: { updated_at: detail.updated_at, follow_up_on: ist(i + 1), ...(i === 1 ? { follow_up_action: 'email', waiting_for: 'A reply to my email' } : {}) }
		});
	}
}

test('lead page composer, status form hint, company plus, help pages', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.setViewportSize(D);
	await open(page, `/sales/people/${p.id}`);
	const composer = page.getByTestId('activity-composer');
	await composer.scrollIntoViewIfNeeded();
	await composer.screenshot({ path: 'test-results/r3-area7/composer-d.png' });
	console.log('email name', await page.getByTestId('compose-email').evaluate((e) => e.textContent));
	await page.setViewportSize(M);
	await open(page, `/sales/people/${p.id}`);
	await page.getByTestId('tab-activity').click();
	await page.getByTestId('activity-composer').scrollIntoViewIfNeeded();
	await shot(page, 'composer-m');

	// Status cell -> Meeting scheduled
	await page.setViewportSize(D);
	await open(page, '/sales/people');
	const cell = page.getByTestId('table-row').first().locator('[data-col="status"]');
	await cell.dblclick();
	await page.getByRole('combobox', { name: 'Status, edit' }).fill('Meeting scheduled');
	await page.keyboard.press('Enter');
	await page.getByTestId('status-form').waitFor();
	await shot(page, 'status-cell-meeting');
	await page.setViewportSize(M);
	await shot(page, 'status-cell-meeting-m');
	await page.setViewportSize(D);
	await page.keyboard.press('Escape');

	// Company page, forced colours
	await open(page, `/companies/${p.company_id}`);
	await shot(page, 'company-d');
	await page.emulateMedia({ forcedColors: 'active' });
	await open(page, `/companies/${p.company_id}`);
	await shot(page, 'company-d-forced');
	await page.emulateMedia({ forcedColors: 'none' });

	for (const w of [D, M]) {
		await page.setViewportSize(w);
		const tag = w === D ? 'd' : 'm';
		await open(page, '/help/logging-a-call');
		await shot(page, `help-logging-${tag}`, true);
		await open(page, '/help/booking-a-meeting');
		await shot(page, `help-booking-${tag}`, true);
	}
});

test('zz keep the artifact', async () => {
	expect(1, 'deliberate failure so the screenshots are uploaded').toBe(2);
});
