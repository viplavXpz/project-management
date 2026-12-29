/**
 * Sales CRM lane E (design §8.5, §8.8): Connect Google, email from the rep's own address,
 * templates and their files (the brochure is the "Brochure" template's PDF since 17 Dec), replies
 * in the Inbox, and meetings with a Meet link (the meeting's date asked once).
 *
 * Runs against an API started with `SALES_GOOGLE_FAKE=1` (a debug or test-endpoints build): every
 * Google service is the fake. The consent page is never Google's: the trip there is answered here
 * with the redirect Google would send back (code = the consenting account's address). No request
 * leaves this machine (`localOnly`). `POST /api/dev/sales/google` sets a person's address and puts
 * a reply in a rep's fake mailbox (then checks it at once).
 *
 * Tests that need another lane's screen (the person page of lane A, the Inbox of lane D, the
 * wrap-up card of lane A) are tagged @integration.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/**
 * Answer the trip to Google's consent page as Google would, without ever reaching Google: the
 * click's request to our own `/api/sales/google/connect` is sent here without following its
 * redirect (the state cookie it sets lands in this browser), and the browser is sent straight to
 * our callback with a code (the consenting account's address) and the state Google would echo.
 * A route on accounts.google.com itself cannot do this: Playwright does not route the redirect of
 * a navigation, so the browser would load Google's real page (and `localOnly` refuses it).
 */
async function fakeConsent(page: Page, account: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({
			status: 302,
			headers: {
				location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}`
			}
		});
	});
}

async function dev(request: APIRequestContext, body: Record<string, unknown>) {
	const res = await request.post(`${API}/api/dev/sales/google`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
}

/** The rep's first person, with an address (`''`: none). */
async function lead(request: APIRequestContext, email = 'anita@brightleaf.example') {
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await dev(request, { set_email: { person_id: p.id, email } });
	return p;
}

/**
 * Connect Google as a rep does: from the Email box in the person's Activity (a rep has no settings
 * page), back on that box, where the composer now shows.
 */
async function connect(page: Page, email: string, personId: string) {
	await fakeConsent(page, email);
	await page.goto(`/sales/people/${personId}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	await page.getByTestId('email-tab').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${personId}\\?tab=email&google=connected$`));
	await hydrated(page);
	await expect(page.getByTestId('email-tab').getByTestId('email-composer')).toBeVisible();
}

test('zz shots', async ({ page, request }, info) => {
	test.setTimeout(180_000);
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	await tab.getByTestId('email-subject').fill('Product films for Brightleaf Appliances, our showreel and rates');
	await tab.getByTestId('email-body').fill('Hi Anita,\nHere is our reel.');
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	const shot = async (name: string) => {
		for (const [w, h] of [[1366, 768], [1093, 615]]) {
			await page.setViewportSize({ width: w, height: h });
			await page.waitForTimeout(600);
			await page.screenshot({ path: info.outputPath(`${name}-${w}.png`) });
		}
	};
	await page.goto('/sales/numbers');
	await hydrated(page);
	await shot('my-numbers');
	await page.context().clearCookies();
	await signInAs(page, f.lead.email);
	await page.goto('/sales/people?sort=emails_sent:desc');
	await hydrated(page);
	await page.getByRole('button', { name: 'Columns' }).click();
	await page.getByRole('checkbox', { name: 'Emails sent' }).check();
	await page.getByRole('checkbox', { name: 'Last email' }).check();
	await page.keyboard.press('Escape');
	await page.locator('[role="columnheader"][data-col="emails_sent"]').scrollIntoViewIfNeeded();
	await shot('leads');
	await page.goto('/sales/people?f=never_emailed:yes');
	await hydrated(page);
	await shot('never-emailed');
	await page.goto('/sales/emails');
	await hydrated(page);
	await shot('sent');
	await page.goto('/sales/numbers?by=rep');
	await hydrated(page);
	await page.getByRole('button', { name: 'Columns' }).click();
	await page.getByRole('checkbox', { name: 'Emails sent' }).check();
	await page.keyboard.press('Escape');
	await shot('numbers');
	expect(false).toBe(true);
});
