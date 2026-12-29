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
	// The templates stay in Sales settings: the "Brochure" template is there for the lead to fill in.
	await page.goto('/settings/sales/email');
	await hydrated(page);
	const templates = page.getByTestId('email-settings');
	await expect(page.getByRole('heading', { name: 'Email templates', level: 1 })).toBeVisible();
	await expect(templates.getByTestId('email-template-row').first()).toContainText('Brochure');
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

test('a merge code with no value stops Send and names the field; a fallback lets it go @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	const send = tab.getByTestId('email-send');
	const why = tab.getByTestId('email-send-why');
	await tab.getByTestId('email-subject').fill('Films for Brightleaf');
	// The rep has no phone on their profile yet: "My phone" has no value.
	await tab.getByTestId('email-body').fill('Hi Anita,\nCall me on {{rep_phone}}.');
	await expect(send).toBeDisabled();
	await expect(why).toContainText('My phone is empty.');
	await expect(why).toContainText('{{rep_phone|our office line}}');
	// A fallback is fine, and it is what goes out.
	await tab.getByTestId('email-body').fill('Hi Anita,\nCall me on {{rep_phone|our office line}}.');
	await expect(send).toBeEnabled();
	await expect(why).toHaveCount(0);
	await send.click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	await expect(page.getByTestId('activity').locator('[data-kind="email"]')).toContainText('Call me on our office line.');
});

test('the rep adds a phone in Settings and {{rep_phone}} then goes out filled @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.goto('/settings/email');
	await hydrated(page);
	const box = page.getByTestId('sender-details');
	await box.getByTestId('sender-job-title').fill('Sales lead');
	await box.getByTestId('sender-phone').fill('12345');
	await box.getByTestId('sender-save').click();
	await expect(box).toContainText('That is not a valid phone number.');
	await box.getByTestId('sender-phone').fill('98765 43210');
	await box.getByTestId('sender-save').click();
	await expect(page.getByText('Your email details are saved')).toBeVisible();
	await expect(box.getByTestId('sender-phone')).toHaveValue('+91 98765 43210');
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	await tab.getByTestId('email-subject').fill('Films for Brightleaf');
	await tab.getByTestId('email-body').fill('Hi Anita,\n{{rep_job_title}}, {{rep_phone}}');
	await expect(tab.getByTestId('email-send')).toBeEnabled();
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	await expect(page.getByTestId('activity').locator('[data-kind="email"]')).toContainText('Sales lead, +91 98765 43210');
});

test('a link is added to an email, a bad one stops Send, and it shows as a link @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	const body = tab.getByTestId('email-body');
	await tab.getByTestId('email-subject').fill('Films for Brightleaf');
	await body.fill('See our portfolio');
	// "portfolio" selected: the box starts with it.
	await body.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(8, 17));
	await tab.getByTestId('add-link').click();
	await expect(page.getByTestId('link-words')).toHaveValue('portfolio');
	await page.getByTestId('link-address').fill('https://xperie.nz/work');
	await page.getByTestId('link-add').click();
	await expect(body).toHaveValue('See our [portfolio](https://xperie.nz/work)');
	await body.fill('See our [portfolio](javascript:alert(1))');
	await expect(tab.getByTestId('email-send')).toBeDisabled();
	await expect(tab.getByTestId('email-send-why')).toContainText('The link “portfolio” cannot be sent');
	await body.fill('See our [portfolio](https://xperie.nz/work)');
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	const sent = page.getByTestId('activity').locator('[data-kind="email"]');
	await expect(sent.getByRole('link', { name: 'portfolio' })).toHaveAttribute('href', 'https://xperie.nz/work');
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

/** The fake mailbox's sent mail of `mailbox`: subjects and file names. */
async function sentFrom(request: APIRequestContext, mailbox: string) {
	const res = await request.post(`${API}/api/dev/sales/google`, { data: { sent_from: mailbox } });
	expect(res.status(), await res.text()).toBe(200);
	return ((await res.json()) as { sent: { subject: string; to: string[]; files: string[] }[] }).sent;
}

/** A day `days` from now in `zone`, `YYYY-MM-DD`. */
function dayIn(zone: string, days: number): string {
	return new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date(Date.now() + days * 86_400_000));
}

test('the Brochure template sends its PDF, from the wrap-up card @integration', async ({ page, request }) => {
	const p = await lead(request);
	// The lead adds the PDF to the "Brochure" template once (17 Dec: there is no Send brochure).
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/email');
	await hydrated(page);
	await page.getByTestId('email-template-row').filter({ hasText: 'Brochure' }).getByRole('button', { name: 'Brochure', exact: true }).click();
	const panel = page.getByTestId('email-panel');
	await panel
		.getByTestId('template-file-input')
		.setInputFiles({ name: 'Xperienz brochure.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 brochure') });
	await expect(panel.getByTestId('template-file')).toContainText('Xperienz brochure.pdf');
	// A file the email cannot carry is refused before it is sent.
	await panel.getByTestId('template-file-input').setInputFiles({ name: 'setup.exe', mimeType: 'application/octet-stream', buffer: Buffer.from('MZ') });
	await expect(page.getByText(/setup\.exe cannot be sent/)).toBeVisible();
	await expect(panel.getByTestId('template-file')).toHaveCount(1);
	// The rep emails it after a call.
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.route('tel:*', (r) => r.abort());
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await card.getByRole('button', { name: 'Answered' }).click();
	await expect(card.getByTestId('send-brochure')).toHaveCount(0);
	await card.getByTestId('email-brochure').click();
	// The Email box opens with the Brochure template, its PDF listed above Send.
	const tab = page.getByTestId('email-tab');
	await expect(tab.getByTestId('email-subject')).toHaveValue(/^Xperienz brochure for /);
	await expect(tab.getByTestId('email-file')).toHaveCount(1);
	await expect(tab.getByTestId('email-file')).toContainText('Xperienz brochure.pdf');
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	const sent = await sentFrom(request, f.rep_a.email);
	expect(sent.at(-1)?.files).toEqual(['Xperienz brochure.pdf']);
	// One more click sends the WhatsApp follow-up template (the fake sender in this build).
	await tab.getByTestId('whatsapp-follow-up').click();
	await expect(page.getByText(/WhatsApp follow-up sent to /)).toBeVisible();
	await expect(tab.getByTestId('files-sent')).toContainText('Email and WhatsApp sent.');
	// The lead page's menu offers it too; no Send brochure anywhere.
	await page.getByRole('button', { name: /^More for/ }).click();
	await expect(page.getByRole('menuitem', { name: 'Email the brochure' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: /Send brochure/ })).toHaveCount(0);
});

test('a file can stay behind for one email @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/email');
	await hydrated(page);
	await page.getByTestId('email-template-row').filter({ hasText: 'Brochure' }).getByRole('button', { name: 'Brochure', exact: true }).click();
	const panel = page.getByTestId('email-panel');
	await panel.getByTestId('template-file-input').setInputFiles([
		{ name: 'Xperienz brochure.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 brochure') },
		{ name: 'Rates.png', mimeType: 'image/png', buffer: Buffer.from('\x89PNG\r\n\x1a\nrest', 'latin1') }
	]);
	await expect(panel.getByTestId('template-file')).toHaveCount(2);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	const tab = page.getByTestId('email-tab');
	await tab.getByTestId('email-template').click();
	await page.getByRole('menuitem', { name: 'Brochure', exact: true }).click();
	await expect(tab.getByTestId('email-file')).toHaveCount(2);
	await tab.getByRole('button', { name: 'Take Rates.png off this email' }).click();
	await expect(tab.getByTestId('email-file')).toHaveCount(1);
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();
	expect((await sentFrom(request, f.rep_a.email)).at(-1)?.files).toEqual(['Xperienz brochure.pdf']);
});

test('Meeting scheduled, then Book meeting: the date is asked once @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-MS').click();
	// The rep's day is in Kolkata (the default): 15:00 there is 09:30 UTC.
	const day = dayIn('Asia/Kolkata', 3);
	await pickDate(form.getByTestId('status-detail').getByRole('button', { name: /^Meeting day/ }).first(), day);
	await pickOption(form.getByTestId('meeting-time'), '15:00');
	// Book meeting sits beside the meeting's day and time, and takes them.
	await form.getByTestId('status-detail').getByTestId('book-meeting').click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(dialog.getByTestId('meeting-when')).toContainText('at 15:00');
	await expect(dialog.getByTestId('meeting-date')).toHaveCount(0);
	await dialog.getByTestId('meeting-book').click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done.getByTestId('meet-link')).toBeVisible();
	await done.getByRole('button', { name: 'Close' }).click();
	// Booked: the form shows it, and does not ask again.
	await expect(form.getByTestId('meeting-booked')).toContainText('at 15:00');
	await expect(form.getByTestId('status-MS')).toHaveAttribute('aria-pressed', 'true');
	await form.getByTestId('wrapup-save').click();
	await expect(form).toHaveCount(0);
	const after = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { status: string; meeting_at: string | null };
	expect(after.status).toBe('MS');
	expect(Date.parse(after.meeting_at ?? '')).toBe(Date.parse(`${day}T09:30:00Z`));
	const list = (await (await page.request.get(`/api/sales/meetings?person_id=${p.id}`)).json()) as { meetings: { at: string; state: string }[] };
	expect(list.meetings.filter((m) => m.state === 'booked').map((m) => Date.parse(m.at))).toEqual([Date.parse(`${day}T09:30:00Z`)]);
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
	// Booked: its day and time are fixed on the card (17 Dec: asked once).
	await expect(card.getByTestId('meeting-booked')).toContainText(/\d{2}:\d{2}/);
	await card.getByTestId('wrapup-save').click();
	await expect(card).toHaveCount(0);
	const after = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as {
		status: string;
		meeting_at: string | null;
		follow_up_on: string | null;
		follow_up_action: string | null;
	};
	expect(after.status).toBe('MS');
	expect(after.meeting_at).not.toBeNull();
	// Round 7, 1.1 (B22): the next action is the call on the lead's day after the meeting (India
	// here), to log how it went; Tomorrow's call-back went with the CB.
	const meetingDay = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata' }).format(new Date(after.meeting_at!));
	const [y, m, d] = meetingDay.split('-').map(Number);
	expect(after.follow_up_on).toBe(new Date(Date.UTC(y, m - 1, d + 1)).toISOString().slice(0, 10));
	expect(after.follow_up_action).toBe('call');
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
	await line.getByTestId('meeting-options').click();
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

/** The Book meeting window from the lead page's "…" menu. */
async function openBooking(page: Page) {
	await page.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: 'Book meeting' }).click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(dialog).toBeVisible();
	return dialog;
}

test('no email: Book asks for the client’s email, lists the guests, and saves the email @integration', async ({ page, request }) => {
	// 23 Dec: no booking without the client as a guest; the window asks for the address.
	// Connected while the lead has an address (the email box shows), then the address goes.
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await lead(request, '');
	await page.reload();
	await hydrated(page);
	const dialog = await openBooking(page);
	await expect(dialog.getByTestId('meeting-email-ask')).toContainText('The invite goes to the client, so their email is needed.');
	await expect(dialog.getByText('Invite the person by email')).toHaveCount(0);
	const bookButton = dialog.getByTestId('meeting-book');
	await expect(bookButton).toHaveAttribute('aria-disabled', 'true');
	const guests = dialog.getByTestId('meeting-guests');
	await expect(guests).toContainText(`${p.name}, no email yet`);
	await expect(guests).toContainText('you, organizer');
	const email = dialog.getByTestId('meeting-email');
	await email.fill('not an address');
	await email.blur();
	await expect(dialog.getByText('Type a full email address, like name@company.com.')).toBeVisible();
	await expect(bookButton).toHaveAttribute('aria-disabled', 'true');
	await email.fill('Kiran@Shah.example');
	await expect(guests).toContainText(`${p.name}, kiran@shah.example`);
	// A colleague ticked joins the guests, by name.
	const colleague = dialog.locator('fieldset.team label').first();
	const colleagueName = (await colleague.locator('.name').textContent())?.trim() ?? '';
	expect(colleagueName).not.toBe('');
	await colleague.getByRole('checkbox').check();
	await expect(guests).toContainText(colleagueName);
	// Anyone else by address (the owner, 27 Dec): added, shown as a guest, and invited.
	await dialog.getByTestId('meeting-guest-input').fill('CFO@Shah.example');
	await dialog.getByTestId('meeting-guest-add').click();
	await expect(guests).toContainText('cfo@shah.example');
	await expect(bookButton).not.toHaveAttribute('aria-disabled', 'true');
	await bookButton.click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	const invited = done.getByTestId('meeting-result-guests');
	await expect(invited).toContainText(`${p.name}, kiran@shah.example`);
	await expect(invited).toContainText('you, organizer');
	await expect(invited).toContainText(colleagueName);
	await expect(invited).toContainText('cfo@shah.example');
	await done.getByRole('button', { name: 'Close' }).click();
	// The meeting line on the lead page shows who was invited; the lead keeps the address.
	await expect(page.getByTestId('meeting-line').getByTestId('meeting-guests-line')).toContainText(`${p.name}, kiran@shah.example`);
	const after = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { email: string | null };
	expect(after.email).toBe('kiran@shah.example');
});

test('the outcome form asks for the email once: Book starts from it, and Save is ready after booking @integration', async ({ page, request }) => {
	// Review of 23 Dec: the form and the booking window both asked for the address.
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await lead(request, '');
	await page.reload();
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-MS').click();
	const box = form.getByTestId('outcome-email-input');
	await box.fill('Kiran@Shah.example');
	await pickDate(form.getByTestId('status-detail').getByRole('button', { name: /^Meeting day/ }).first(), dayIn('Asia/Kolkata', 3));
	await pickOption(form.getByTestId('meeting-time'), '15:00');
	await form.getByTestId('status-detail').getByTestId('book-meeting').click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	// The window starts from the address typed in the form.
	await expect(dialog.getByTestId('meeting-email')).toHaveValue('Kiran@Shah.example');
	await expect(dialog.getByTestId('meeting-guests')).toContainText(`${p.name}, kiran@shah.example`);
	await dialog.getByTestId('meeting-book').click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done.getByTestId('meeting-result-guests')).toContainText('kiran@shah.example');
	await done.getByRole('button', { name: 'Close' }).click();
	// Booked: the lead has the address the invitation went to, so the box goes and Save is ready.
	await expect(form.getByTestId('outcome-email')).toHaveCount(0);
	const save = form.getByTestId('wrapup-save');
	await expect(save).not.toHaveAttribute('aria-disabled', 'true');
	// The save sends no email of its own over the one the invitation went to.
	const sent: unknown[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && /\/api\/sales\/people\/[^/]+\/(wrap-up|status)$/.test(r.url())) sent.push(r.postDataJSON());
	});
	await save.click();
	await expect(form).toHaveCount(0);
	expect(sent.length).toBeGreaterThan(0);
	expect(JSON.stringify(sent)).not.toContain('"email"');
	const after = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { status: string; email: string | null };
	expect([after.status, after.email]).toEqual(['MS', 'kiran@shah.example']);
});

test('a lead who opted out of email: the window says so before Book, and does not list them as invited @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	const now = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { updated_at: string };
	const res = await page.request.patch(`/api/sales/people/${p.id}`, { data: { updated_at: now.updated_at, email_opt_out: true } });
	expect(res.ok(), await res.text()).toBeTruthy();
	await page.reload();
	await hydrated(page);
	const dialog = await openBooking(page);
	await expect(dialog.getByTestId('meeting-opted-out')).toHaveText("This client opted out of email, so an invite can't be sent.");
	await expect(dialog.getByTestId('meeting-email-ask')).toHaveCount(0);
	await expect(dialog.getByTestId('meeting-guests')).toContainText(`${p.name}, opted out of email: not invited`);
	await expect(dialog.getByTestId('meeting-guests')).not.toContainText('anita@brightleaf.example');
	await expect(dialog.getByTestId('meeting-book')).toHaveAttribute('aria-disabled', 'true');
});

test('with an email on file the guests are listed and nothing is asked @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	const dialog = await openBooking(page);
	await expect(dialog.getByTestId('meeting-guests')).toContainText(`${p.name}, anita@brightleaf.example`);
	await expect(dialog.getByTestId('meeting-email-ask')).toHaveCount(0);
	await expect(dialog.getByTestId('meeting-book')).not.toHaveAttribute('aria-disabled', 'true');
});

test('a time at night on the rep’s clock is asked about before booking @integration', async ({ page, request }) => {
	// 23 Dec: 03:00 IST was booked meaning 3 pm.
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	const booked = async () =>
		((await (await page.request.get(`/api/sales/meetings?person_id=${p.id}`)).json()) as { meetings: { at: string; state: string }[] }).meetings.filter((m) => m.state === 'booked');
	const dialog = await openBooking(page);
	const day = dayIn('Asia/Kolkata', 2);
	await pickDate(dialog.getByTestId('meeting-date'), day);
	await pickOption(dialog.getByTestId('meeting-time'), '03:00');
	await dialog.getByTestId('meeting-book').click();
	await expect(dialog.getByTestId('meeting-odd-hour')).toHaveText("That's 3:00 at night for you. Book anyway?");
	await expect(dialog.getByTestId('meeting-book')).toHaveText('Book anyway');
	expect(await booked(), 'nothing is booked before Book anyway').toHaveLength(0);
	// The rep meant 3 pm: no question, and it books.
	await pickOption(dialog.getByTestId('meeting-time'), '15:00');
	await expect(dialog.getByTestId('meeting-odd-hour')).toHaveCount(0);
	await expect(dialog.getByTestId('meeting-book')).toHaveText('Book');
	await dialog.getByTestId('meeting-book').click();
	await expect(page.getByRole('dialog', { name: 'Meeting booked' }).getByTestId('meet-link')).toBeVisible();
	expect((await booked()).map((m) => Date.parse(m.at))).toEqual([Date.parse(`${day}T09:30:00Z`)]);
});

test('a sent email shows on Leads, in My numbers and in the lead’s Sent emails list @integration', async ({ page, request }) => {
	const p = await lead(request);
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	await tab.getByTestId('email-subject').fill('Films for Brightleaf');
	await tab.getByTestId('email-body').fill('Hi Anita,\nHere is our reel.');
	await tab.getByTestId('email-send').click();
	await expect(page.getByText('Email sent to anita@brightleaf.example')).toBeVisible();

	// The Leads columns, picked under Columns.
	await page.setViewportSize({ width: 1440, height: 900 });
	await page.goto('/sales/people');
	await hydrated(page);
	await page.getByRole('button', { name: 'Columns' }).click();
	await page.getByRole('checkbox', { name: 'Emails sent' }).check();
	await page.getByRole('checkbox', { name: 'Last email' }).check();
	await page.keyboard.press('Escape');
	const row = page.getByTestId('table-row').filter({ hasText: p.name });
	await expect(row.locator('[data-col="emails_sent"]')).toHaveText('1');
	await expect(row.locator('[data-col="last_email"] .txt')).toHaveAttribute('title', /: Films for Brightleaf$/);
	await page.goto('/sales/people?f=never_emailed:yes');
	await hydrated(page);
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	await expect(page.getByTestId('table-row').filter({ hasText: p.name })).toHaveCount(0);

	// The rep's own report counts it; the list itself is not for a rep.
	await page.goto('/sales/numbers');
	await hydrated(page);
	await expect(page.getByTestId('report-text')).toContainText('Emails sent: 1');
	expect((await page.goto('/sales/emails'))?.status()).toBe(404);

	await page.context().clearCookies();
	await signInAs(page, f.lead.email);
	await page.goto('/sales/emails');
	await hydrated(page);
	const list = page.getByTestId('sent-table');
	await expect(list.getByRole('row')).toHaveCount(2);
	await expect(list).toContainText('Films for Brightleaf');
	await expect(list).toContainText('Portal');
	await list.getByRole('link', { name: p.name }).click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${p.id}`));
});
