/**
 * Sales CRM lane E (design §8.5, §8.8): Connect Google, email from the rep's own address,
 * templates, the brochure, replies in the Inbox, and meetings with a Meet link.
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

/** The rep's first person, with an address. */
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

test('Connect Google is a real page load of our own address, never a data request', async ({ page }) => {
	// Nothing reaches Google: our own /api/sales/google/connect is answered here.
	await page.route('**/api/sales/google/connect**', (route) => route.fulfill({ status: 200, contentType: 'text/plain', body: 'consent' }));
	const data: string[] = [];
	page.on('request', (r) => {
		if (r.url().includes('__data.json')) data.push(r.url());
	});
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	const button = page.getByTestId('email-tab').getByTestId('connect-google-button');
	await button.hover();
	const [req] = await Promise.all([
		page.waitForRequest((r) => new URL(r.url()).pathname === '/api/sales/google/connect' && r.isNavigationRequest() && r.frame() === page.mainFrame()),
		button.click()
	]);
	expect(new URL(req.url()).searchParams.get('return_to')).toContain(`/sales/people/${p.id}`);
	await expect(page.getByText('consent', { exact: true })).toBeVisible();
	expect(data.filter((u) => u.includes('/api/')), 'no data request for an /api address').toEqual([]);
});

test('the sales lead connects Google from Settings > Email and calendar', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/settings/email');
	await hydrated(page);
	await expect(page.getByRole('heading', { level: 1, name: 'Email and calendar' })).toBeVisible();
	const section = page.getByTestId('google-connection');
	await expect(section.getByTestId('connect-google')).toHaveAttribute('data-state', 'not_connected');
	await fakeConsent(page, f.lead.email);
	await section.getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(/\/settings\/email\?google=connected$/);
	await expect(page.getByTestId('google-outcome')).toHaveText('Google is connected. Email and meetings now use your own account.');
	await expect(section.getByText(`Connected to Google as ${f.lead.email}`)).toBeVisible();
	// The templates stay in Sales settings: the launch brochure template is there for the lead to fill in.
	await page.goto('/settings/sales/email');
	await hydrated(page);
	const templates = page.getByTestId('email-settings');
	await expect(page.getByRole('heading', { name: 'Email templates', level: 1 })).toBeVisible();
	await expect(templates.getByTestId('email-template-row').first()).toContainText('Xperienz brochure');
});

test('connecting a different Google account is refused', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await fakeConsent(page, 'someone.personal@gmail.com');
	await page.goto('/settings/email');
	await hydrated(page);
	await page.getByTestId('connect-google-button').click();
	await expect(page.getByTestId('google-outcome')).toContainText('not the one you sign in with here');
	await expect(page.getByTestId('connect-google')).toHaveAttribute('data-state', 'not_connected');
});

test('send an email from a template @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	// Nothing has been sent to this lead yet: no email in Activity.
	const mails = page.getByTestId('activity').locator('[data-kind="email"]');
	await expect(mails).toHaveCount(0);
	await expect(tab.getByTestId('email-send')).toBeDisabled();
	await expect(tab.getByTestId('email-send-why')).toHaveText('Add a subject.');
	await tab.getByTestId('email-subject').fill('Films for Brightleaf');
	await tab.getByTestId('email-body').fill('Hi Anita,\nHere is our reel.');
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	await expect(mails).toHaveCount(1);
	await expect(mails).toContainText('Here is our reel.');
});

test('a reply appears in the Inbox @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await dev(request, {
		deliver: { mailbox: f.rep_a.email, from: 'anita@brightleaf.example', subject: 'Re: Films', body: 'Sounds good, call me Thursday.' }
	});
	await page.goto('/sales/inbox');
	await hydrated(page);
	// The Inbox row, and the open message's heading, both carry the name.
	await expect(page.getByTestId('inbox-row').filter({ hasText: p.name }).first()).toBeVisible();
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	await expect(page.getByTestId('activity').locator('[data-kind="email"]').filter({ hasText: 'call me Thursday' })).toBeVisible();
});

test('send the brochure from the wrap-up card @integration', async ({ page, request }) => {
	const p = await lead(request);
	// The lead adds the brochure file once.
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/email');
	await hydrated(page);
	// UX 1.2: a list page; the brochure template's Edit panel holds its file (saved at once).
	await page.getByTestId('email-template-row').filter({ hasText: 'Xperienz brochure' }).getByRole('button', { name: 'Xperienz brochure', exact: true }).click();
	await page
		.getByTestId('email-panel')
		.getByTestId('brochure-file')
		.setInputFiles({ name: 'Xperienz brochure.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 brochure') });
	await expect(page.getByText('File: Xperienz brochure.pdf')).toBeVisible();
	// The rep sends it after a call.
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	// No dialler in a test browser.
	await page.route('tel:*', (r) => r.abort());
	await page.getByTestId('call-main').click();
	// The form's own Send brochure (the page's "…" menu has one too).
	const card = page.getByTestId('outcome-form');
	await card.getByRole('button', { name: 'Answered' }).click();
	await card.getByTestId('send-brochure').click();
	await expect(page.getByText(/Brochure sent to .*\(anita@brightleaf\.example\)/)).toBeVisible();
	// One more click sends the WhatsApp follow-up template (the fake sender in this build).
	await card.getByTestId('whatsapp-follow-up').click();
	await expect(page.getByText(/WhatsApp follow-up sent to /)).toBeVisible();
	await expect(card.getByTestId('brochure-sent')).toHaveText('Brochure and WhatsApp sent.');
});

test('a meeting booked on the wrap-up card shows as MS on the card and is what is saved @integration', async ({ page, request }) => {
	// QA I2: the card kept CB and Tomorrow pressed while the save recorded MS.
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.route('tel:*', (r) => r.abort());
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await card.getByRole('button', { name: 'Answered' }).click();
	await card.getByTestId('status-CB').click();
	await card.getByTestId('chip-Tomorrow').click();
	await card.getByTestId('wrapup-remark').fill('Wants to see the reel.');
	await card.getByTestId('book-meeting').click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	await dialog.getByTestId('meeting-book').click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done.getByTestId('meet-link')).toBeVisible();
	await done.getByRole('button', { name: 'Close' }).click();
	// The card now says what will be saved: MS with the meeting, not CB tomorrow.
	await expect(card.getByTestId('status-MS')).toHaveAttribute('aria-pressed', 'true');
	await expect(card.getByTestId('status-CB')).toHaveAttribute('aria-pressed', 'false');
	await expect(card.getByTestId('status-detail')).toContainText(/Meeting .*\d{2}:\d{2}/);
	await card.getByTestId('wrapup-save').click();
	await expect(card).toHaveCount(0);
	const after = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as {
		status: string;
		meeting_at: string | null;
		follow_up_on: string | null;
	};
	expect(after.status).toBe('MS');
	expect(after.meeting_at).not.toBeNull();
	expect(after.follow_up_on).toBeNull();
});

test('book a meeting and copy the text @integration', async ({ page, request, context }) => {
	await context.grantPermissions(['clipboard-read', 'clipboard-write']);
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: 'Book meeting' }).click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(dialog.getByTestId('meeting-date')).toHaveAttribute('data-value', /^\d{4}-\d{2}-\d{2}$/);
	await dialog.getByLabel('45 min').check();
	await dialog.getByTestId('meeting-book').click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done.getByTestId('meet-link')).toHaveAttribute('href', /^https:\/\/meet\.google\.com\//);
	await expect(done.getByTestId('meeting-copy-text')).toHaveValue(/^Hi .*, confirming our call on .* Join here: https:\/\/meet\.google\.com\/.*Xperienz$/);
	await done.getByTestId('meeting-copy').click();
	await expect(page.getByText('Copied')).toBeVisible();
	await done.getByRole('button', { name: 'Close' }).click();
	const line = page.getByTestId('meeting-line');
	await expect(line).toContainText('Check your calendar if this was changed there.');
	await expect(line.getByRole('link', { name: 'Meet link' })).toHaveAttribute('href', /^https:\/\/meet\.google\.com\//);
	await expect(line.getByTestId('meeting-move')).toBeVisible();
	await expect(line.getByTestId('meeting-cancel')).toBeVisible();
});

for (const [name, width] of [
	['desktop', 1280],
	['phone', 390]
] as const) {
	test(`the email settings have no accessibility violations at ${name} width`, async ({ page }) => {
		await page.setViewportSize({ width, height: 900 });
		await signInAs(page, f.lead.email);
		for (const [address, part] of [
			['/settings/sales/email', 'email-settings'],
			['/settings/email', 'google-connection']
		]) {
			await page.goto(address);
			await hydrated(page);
			await expect(page.getByTestId(part)).toBeVisible();
			const axe = await new AxeBuilder({ page })
				.include(`[data-testid="${part}"]`)
				.withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
				.analyze();
			expect(axe.violations.map((v) => v.id), address).toEqual([]);
		}
	});
}
