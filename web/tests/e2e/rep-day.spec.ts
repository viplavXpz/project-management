/**
 * A sales rep's whole working day, walked through the real screens (owner, 22 Dec 2026: "nothing
 * should break in that at all"). The API tests in `crates/api/tests/it/sales/rep_day.rs` check
 * every rule; this walks the same day as a rep presses it:
 *
 *  Today › Open first lead › Call from my phone, Answered, Call back tomorrow › Save and next ›
 *  Log outcome by hand (Not interested) › Save and next › a note (Ctrl+Enter) › an email from the
 *  Brochure template › Call, Answered, Book meeting › Save and next › Call, No answer › Save and
 *  next › Today has shrunk › Numbers: the end-of-day report, and Copy for WhatsApp copies exactly it.
 *
 * And the hand-off: a rep sets DC, the lead goes to the closer, the rep reads it under "Booked by
 * me" with nothing to press, and keeps the DC in their own report.
 *
 * Runs against an API with `SALES_GOOGLE_FAKE=1` (playwright.config.ts): Google is the fake, and
 * nothing leaves this machine (`localOnly`). The fixture marks the morning top-up done; the top-up
 * Today asks for on opening is answered "not now" here (CLAUDE.md), so the list is the fixture's.
 *
 * From web/:  npx playwright test rep-day
 */
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 150_000 });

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

/** Rep A's people (the fixture gives them eight). */
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

/** The address each of rep A's people gets, so any of them can be emailed. */
const addressOf = (name: string) => `${name.toLowerCase().replace(/\s+/g, '.')}@brightleaf.example`;

async function giveAddresses(request: APIRequestContext) {
	for (const p of mine()) {
		const res = await request.post(`${API}/api/dev/sales/google`, {
			data: { set_email: { person_id: p.id, email: addressOf(p.name) } }
		});
		expect(res.status(), await res.text()).toBe(200);
	}
}

/** The top-up Today asks for when opened: "not now", so the list stays the fixture's. */
async function noTopUp(page: Page) {
	await page.route('**/api/sales/today/top-up', (r) =>
		r.fulfill({
			status: 200,
			contentType: 'application/json',
			body: JSON.stringify({ queued: false })
		})
	);
}

/** The phone dialler is not there in a test browser: stop the `tel:` navigation. */
async function noDialler(page: Page) {
	await page.route('tel:*', (r) => r.abort());
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			const a = (e.target as HTMLElement).closest('a[href^="tel:"]');
			if (a) e.preventDefault();
		});
	});
}

/** What "Copy for WhatsApp" writes, kept on the page (whatever the browser's clipboard allows). */
async function catchCopies(page: Page) {
	await page.addInitScript(() => {
		const w = window as unknown as { __copied?: string };
		const clip = navigator.clipboard;
		if (!clip) return;
		const write = clip.writeText?.bind(clip);
		Object.defineProperty(clip, 'writeText', {
			configurable: true,
			value: async (text: string) => {
				w.__copied = text;
				try {
					await write?.(text);
				} catch {
					// The page's own copy still counts: the text is what is checked.
				}
			}
		});
	});
}

/**
 * Connect Google as a rep does: from the Email box of a lead's Activity (the fake consent page,
 * as `sales-email-meetings.spec.ts` does).
 */
async function connectGoogle(page: Page, personId: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({
			status: 302,
			headers: {
				location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(f.rep_a.email)}&state=${encodeURIComponent(state)}`
			}
		});
	});
	await page.goto(`/sales/people/${personId}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	await page.getByTestId('email-tab').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${personId}\\?tab=email&google=connected$`));
	await hydrated(page);
	await expect(page.getByTestId('email-tab').getByTestId('email-composer')).toBeVisible();
}

/** The lead the page shows now: its id (from the address) and name (the heading). */
async function current(page: Page): Promise<{ id: string; name: string }> {
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?queue=today$/);
	await hydrated(page);
	const id = /\/sales\/people\/([0-9a-f-]+)/.exec(page.url())![1];
	const p = mine().find((x) => x.id === id);
	expect(p, 'Save and next stays on rep A’s own leads').toBeTruthy();
	await expect(page.getByRole('heading', { name: p!.name, level: 1 })).toBeVisible();
	return { id, name: p!.name };
}

/** Save and next, then the next lead of Today (never the one just saved). */
async function saveAndNext(page: Page, from: string) {
	const save = page.getByTestId('outcome-form').getByTestId('wrapup-save');
	await expect(save).toContainText('Save and next');
	await save.click();
	await expect(page).not.toHaveURL(new RegExp(`/sales/people/${from}\\b`));
	return current(page);
}

// ---- The report, worked out here (not with the page's own code) ----

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

function ordinal(n: number): string {
	if (n % 100 >= 11 && n % 100 <= 13) return `${n}th`;
	return `${n}${['th', 'st', 'nd', 'rd'][n % 10] ?? 'th'}`;
}

interface StatusRow {
	code: string;
	short_code: string;
	hidden: boolean;
	position: number;
}

/**
 * The WhatsApp text for `day` (`YYYY-MM-DD`): the date, Calls Dialed, Connected Calls, then every
 * status not hidden, in the studio's order, by its shown code, 0 included.
 */
async function expectedReport(
	page: Page,
	day: string,
	dials: number,
	connected: number,
	counts: Record<string, number>,
	emails = 0
): Promise<string> {
	const res = await page.request.get('/api/sales/statuses');
	expect(res.ok(), await res.text()).toBeTruthy();
	const statuses = ((await res.json()) as { statuses: StatusRow[] }).statuses
		.filter((s) => !s.hidden)
		.sort((a, b) => a.position - b.position || (a.code < b.code ? -1 : a.code > b.code ? 1 : 0));
	// Every code this test counted is a line of the report.
	for (const code of Object.keys(counts))
		expect(
			statuses.map((s) => s.code),
			code
		).toContain(code);
	const [y, m, d] = day.split('-').map(Number);
	return [
		`${ordinal(d)} ${MONTHS[m - 1]} ${y} Report:`,
		`Calls Dialed : ${dials}`,
		`Connected Calls: ${connected}`,
		// A status with 0 is not a line (the owner, 23 Dec).
		...statuses.filter((s) => (counts[s.code] ?? 0) > 0).map((s) => `${s.short_code}: ${counts[s.code]}`),
		// Emails sent that day, left out when 0 (29 Dec).
		...(emails > 0 ? [`Emails sent: ${emails}`] : [])
	].join('\n');
}

/** Today in the rep's zone (the fixture sets none: India), as the API says it. */
async function reportDay(page: Page): Promise<string> {
	const res = await page.request.get('/api/sales/numbers/rep');
	expect(res.ok(), await res.text()).toBeTruthy();
	const body = (await res.json()) as { today: string; report: { day: string } };
	expect(body.report.day).toBe(body.today);
	const india = new Intl.DateTimeFormat('en-CA', {
		timeZone: 'Asia/Kolkata',
		year: 'numeric',
		month: '2-digit',
		day: '2-digit'
	}).format(new Date());
	expect(body.today, 'the rep’s day is India’s').toBe(india);
	return body.today;
}

test('a rep’s day: Today, four leads worked four ways, a note, an email, a meeting, and the report to copy @ci', async ({ page, request }) => {
	await giveAddresses(request);
	await noTopUp(page);
	await noDialler(page);
	await catchCopies(page);
	await signInAs(page, f.rep_a.email);
	await connectGoogle(page, mine()[0].id);

	// ---- Today: the eight fresh leads, nobody called yet ----
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Today', level: 1 })).toBeVisible();
	await expect(page.getByTestId('today-waiting')).toHaveText('0 due now · 8 in the queue');
	await expect(page.getByTestId('today-progress')).toHaveText('0 of 50 calls');
	await expect(page.locator('[role="grid"] .section').first()).toHaveText(/^New leads 8$/);
	await page.getByTestId('start-calling').click();
	const first = await current(page);

	// ---- Lead 1: Call from my phone, Answered, Call back tomorrow ----
	await page.getByTestId('call-main').click();
	const form = page.getByTestId('outcome-form');
	await expect(form).toBeVisible();
	await form.getByTestId('toggle-connected').click();
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-Tomorrow').click();
	await form.getByTestId('wrapup-remark').fill('Wants the reel next week.');
	const second = await saveAndNext(page, first.id);

	// ---- Lead 2: Log outcome by hand (called from the rep's own phone): Not interested ----
	await page.getByTestId('log-outcome').click();
	await expect(form).toBeVisible();
	await form.getByTestId('status-NI').click();
	await expect(form.getByTestId('status-NI')).toHaveAttribute('aria-pressed', 'true');
	const third = await saveAndNext(page, second.id);

	// ---- Lead 3: a note, an email from a template, then a call that books a meeting ----
	const activity = page.getByTestId('activity');
	await page.getByTestId('compose-note').click();
	await page.getByTestId('note-text').fill('Asked for prices, wants the brochure.');
	await page.getByTestId('note-text').press('Control+Enter');
	await expect(activity.locator('[data-kind="notes"]').filter({ hasText: 'Asked for prices, wants the brochure.' })).toBeVisible();

	await page.getByTestId('compose-email').click();
	const tab = page.getByTestId('email-tab');
	await expect(tab.getByTestId('email-composer')).toBeVisible();
	await tab.getByTestId('email-template').click();
	await page.getByRole('menuitem', { name: 'Brochure', exact: true }).click();
	await expect(tab.getByTestId('email-subject')).toHaveValue(/^Xperienz brochure for \S/);
	await expect(tab.getByTestId('email-body')).toHaveValue(new RegExp(`^Hi ${third.name.split(' ')[0]},`));
	await expect(tab.getByTestId('email-send')).toBeEnabled();
	await tab.getByTestId('email-send').click();
	await expect(page.getByText(`Email sent to ${addressOf(third.name)}`)).toBeVisible();
	await expect(activity.locator('[data-kind="email"]')).toHaveCount(1);

	await page.getByTestId('call-main').click();
	await expect(form).toBeVisible();
	await form.getByTestId('toggle-connected').click();
	await form.getByTestId('book-meeting').click();
	const book = page.getByRole('dialog', { name: 'Book a meeting' });
	await book.getByTestId('meeting-book').click();
	const booked = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(booked.getByTestId('meet-link')).toHaveAttribute('href', /^https:\/\/meet\.google\.com\//);
	await booked.getByRole('button', { name: 'Close' }).click();
	await expect(form.getByTestId('status-MS')).toHaveAttribute('aria-pressed', 'true');
	await expect(form.getByTestId('meeting-booked')).toContainText(/\d{2}:\d{2}/);
	const fourth = await saveAndNext(page, third.id);
	const meetings = (await (await page.request.get(`/api/sales/meetings?person_id=${third.id}`)).json()) as { meetings: { state: string }[] };
	expect(meetings.meetings.filter((m) => m.state === 'booked')).toHaveLength(1);

	// ---- Lead 4: Call from my phone, No answer ----
	await page.getByTestId('call-main').click();
	await expect(form).toBeVisible();
	await form.getByTestId('toggle-no-answer').click();
	const fifth = await saveAndNext(page, fourth.id);
	expect(new Set([first.id, second.id, third.id, fourth.id, fifth.id]).size, 'five different leads').toBe(5);

	// What each lead holds now.
	const lead = async (id: string) =>
		(await (await page.request.get(`/api/sales/people/${id}`)).json()) as {
			status: string;
			follow_up_on: string | null;
			tries: number;
			meeting_at: string | null;
		};
	expect((await lead(first.id)).status).toBe('CB');
	expect((await lead(first.id)).follow_up_on).not.toBeNull();
	expect((await lead(second.id)).status).toBe('NI');
	expect((await lead(third.id)).status).toBe('MS');
	expect((await lead(third.id)).meeting_at).not.toBeNull();
	const missed = await lead(fourth.id);
	expect([missed.status, missed.tries]).toEqual(['NR', 1]);

	// ---- Today has shrunk: four leads left, four called ----
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('today-waiting')).toHaveText(/(^|· )4 in the queue$/);
	await expect(page.getByTestId('today-progress')).toHaveText('4 of 50 calls');
	await expect(page.locator('[role="grid"] .section').first()).toHaveText(/^New leads 4$/);

	// ---- Numbers: the end-of-day report, and Copy for WhatsApp ----
	await page.goto('/sales/numbers');
	await hydrated(page);
	const card = page.getByTestId('day-report');
	await expect(card).toBeVisible();
	const day = await reportDay(page);
	// Four calls (the hand-logged one included); three answered; one line each for CB, NI, MS, NR.
	// One email sent from the lead page (above).
	const text = await expectedReport(
		page,
		day,
		4,
		3,
		{
			CB: 1,
			NI: 1,
			MS: 1,
			NR: 1
		},
		1
	);
	await expect(card.getByTestId('report-text')).toHaveText(text);
	await expect(card).not.toContainText('no outcome saved yet');
	await expect(page.getByTestId('target')).toContainText('Today: 4 of 50 calls');
	await card.getByTestId('report-copy').click();
	await expect(page.getByText('Report copied')).toBeVisible();
	expect(await page.evaluate(() => (window as unknown as { __copied?: string }).__copied)).toBe(text);
});

test('a lead the rep sets to DC goes to the closer; the rep reads it under Booked by me and keeps the DC', async ({ page }) => {
	const p = mine()[0];
	await noTopUp(page);
	await catchCopies(page);
	// The sales manager is the closer (Settings: who closes deals after a meeting).
	await signInAs(page, f.lead.email);
	const now = await page.request.get('/api/sales/settings/follow-ups');
	expect(now.ok(), await now.text()).toBeTruthy();
	const settings = (await now.json()) as Record<string, unknown>;
	const put = await page.request.put('/api/sales/settings/follow-ups', {
		data: { ...settings, closer_id: f.lead.id }
	});
	expect(put.ok(), await put.text()).toBeTruthy();

	// The rep logs the discovery call by hand.
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-DC').click();
	await expect(form.getByTestId('status-DC')).toHaveAttribute('aria-pressed', 'true');
	await form.getByTestId('wrapup-save').click();
	await expect(page.getByText('Outcome saved')).toBeVisible();

	// The move is a job: the lead becomes the rep's to read only.
	await expect
		.poll(async () => ((await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { read_only?: boolean }).read_only, {
			timeout: 30_000
		})
		.toBe(true);

	// The ordinary page sends the rep to the booked one: everything to read, nothing to press.
	await page.goto(`/sales/people/${p.id}`);
	await expect(page).toHaveURL(new RegExp(`/sales/booked/${p.id}$`));
	await hydrated(page);
	await expect(page.getByRole('heading', { name: p.name, level: 1 })).toBeVisible();
	await expect(page.getByText('You booked this lead. You can read it, not change or call it.')).toBeVisible();
	await expect(page.getByTestId('booked-lead')).toContainText('Discovery call done');
	for (const id of ['call-main', 'log-outcome', 'activity-composer', 'person-more']) await expect(page.getByTestId(id)).toHaveCount(0);

	// Not on the rep's leads any more; under "Booked by me", read only.
	await page.goto('/sales/people');
	await hydrated(page);
	// The other seven are listed (so the list has loaded), this one is not.
	await expect(page.getByTestId('table-row').filter({ hasText: mine()[1].name })).toHaveCount(1);
	await expect(page.getByTestId('table-row').filter({ hasText: p.name })).toHaveCount(0);
	await page.goto('/sales/people?booked_by_me=true');
	await hydrated(page);
	await expect(page.getByText('Leads you booked. You can open and read them, not change or call them.')).toBeVisible();
	await expect(page.getByTestId('table-row').filter({ hasText: p.name })).toHaveCount(1);

	// Nothing can be written on it.
	const note = await page.request.post(`/api/sales/people/${p.id}/notes`, {
		data: { text: 'Still mine?' }
	});
	expect(note.status()).toBe(404);
	const status = await page.request.post(`/api/sales/people/${p.id}/status`, {
		data: { code: 'NI' }
	});
	expect(status.status()).toBe(404);

	// The DC stays in the rep's own report: one answered call, ending in DC.
	await page.goto('/sales/numbers');
	await hydrated(page);
	const day = await reportDay(page);
	const text = await expectedReport(page, day, 1, 1, { DC: 1 });
	await expect(page.getByTestId('day-report').getByTestId('report-text')).toHaveText(text);
	await page.getByTestId('report-copy').click();
	await expect(page.getByText('Report copied')).toBeVisible();
	expect(await page.evaluate(() => (window as unknown as { __copied?: string }).__copied)).toBe(text);
});
