/**
 * THROWAWAY (23 Dec 2026, branch claude/sales-rules-ui): full-page screenshots of the screens the
 * sales rules of 23 Dec changed, for the UI review pass. Every test fails at its end on purpose so
 * CI keeps the pictures (test-results). Removed before the branch is done.
 */
import { expect, test, type APIRequestContext, type Page, type TestInfo } from '@playwright/test';
import { callingOn, fakeSoftphone } from './calls';
import { pickDate, pickOption } from './controls';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let f: SalesFixture;
const problems: string[] = [];

test.beforeEach(async ({ context, request, page }) => {
	test.setTimeout(300_000);
	page.setDefaultTimeout(8_000);
	page.setDefaultNavigationTimeout(90_000);
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	f = await salesFixture(request);
	problems.length = 0;
});

const DESK = { width: 1366, height: 768 };
const PHONE = { width: 390, height: 844 };

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

async function shot(page: Page, info: TestInfo, name: string, fullPage = true) {
	await page.waitForTimeout(400);
	await page.screenshot({ path: info.outputPath(`${name}.png`), fullPage });
}

/** One step; a failure is noted and the rest of the pictures still get taken. */
async function step(name: string, fn: () => Promise<void>) {
	try {
		await fn();
	} catch (e) {
		problems.push(`${name}: ${(e as Error).message.split('\n')[0]}`);
	}
}

function dayIn(zone: string, days = 0): string {
	const d = new Date(Date.now() + days * 86_400_000);
	return new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}

const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

async function patch(page: Page, id: string, data: Record<string, unknown>) {
	const now = (await (await page.request.get(`/api/sales/people/${id}`)).json()) as { updated_at: string };
	const r = await page.request.patch(`/api/sales/people/${id}`, { data: { updated_at: now.updated_at, ...data } });
	if (!r.ok()) problems.push(`patch ${id}: ${r.status()} ${await r.text()}`);
}

async function status(page: Page, id: string, body: Record<string, unknown>) {
	const r = await page.request.post(`/api/sales/people/${id}/status`, { data: body });
	if (!r.ok()) problems.push(`status ${JSON.stringify(body)}: ${r.status()} ${await r.text()}`);
}

function finish(info: TestInfo) {
	info.annotations.push({ type: 'problems', description: problems.join(' | ') || 'none' });
	expect(problems, 'look only: fails so CI keeps the screenshots').toEqual(['look only']);
}

/** Rep A's day: a long name and company, every section, leads that need an email. */
async function rich(page: Page) {
	const m = mine();
	const today = dayIn('Asia/Kolkata');
	const past = dayIn('Asia/Kolkata', -2);
	await patch(page, m[0].id, { name: 'Venkataraghavan Subramaniam-Krishnamurthy', company_name: 'Brightleaf Appliances and Home Electronics Private Limited' });
	await status(page, m[0].id, { code: 'CB', follow_up_on: past });
	if (m[1]) await status(page, m[1].id, { code: 'FP', follow_up_on: today });
	if (m[2]) await status(page, m[2].id, { code: 'CB', follow_up_on: today, follow_up_time: '16:30' });
	if (m[3]) await status(page, m[3].id, { code: 'DC', follow_up_on: past });
	if (m[4]) await status(page, m[4].id, { code: 'NR' });
}

test('look: Today, the calling queue and the needs-email card', async ({ page, request }, info) => {
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	await page.route('tel:*', (r) => r.abort());
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await rich(page);
	for (const [vp, name] of [
		[DESK, 'desktop'],
		[PHONE, 'phone']
	] as const) {
		await page.setViewportSize(vp);
		await page.goto('/sales/today');
		await hydrated(page);
		await page.waitForTimeout(800);
		await shot(page, info, `01-today-${name}`, false);
		await shot(page, info, `01-today-${name}-full`);
		await step(`card open ${name}`, async () => {
			await page.getByTestId('needs-email-show').click();
			await shot(page, info, `02-card-open-${name}`, false);
			const row = page.getByTestId('needs-email-row').first();
			await row.getByTestId('needs-email-input').fill('bad');
			await row.getByTestId('needs-email-save').click();
			await shot(page, info, `02-card-error-${name}`, false);
			await row.getByTestId('needs-email-input').focus();
			await page.keyboard.press('Tab');
			await shot(page, info, `02-card-focus-${name}`, false);
		});
		await step(`card fold ${name}`, async () => {
			await page.getByTestId('needs-email-hide').click();
			await shot(page, info, `03-card-folded-${name}`, false);
			await page.getByTestId('needs-email-pill').click();
			if (await page.getByTestId('needs-email-show').getAttribute('aria-expanded') === 'true') await page.getByTestId('needs-email-show').click();
		});
		await step(`last call ${name}`, async () => {
			await page.evaluate(() => {
				for (const el of document.querySelectorAll('*')) if (el.scrollHeight > el.clientHeight + 4) el.scrollTop = el.scrollHeight;
				document.scrollingElement?.scrollTo(0, document.scrollingElement.scrollHeight);
			});
			await shot(page, info, `04-today-bottom-${name}`, false);
		});
	}
	// A toast beside the card.
	await step('toast', async () => {
		await page.setViewportSize(DESK);
		await page.goto('/sales/today');
		await hydrated(page);
		await page.getByTestId('needs-email-show').click();
		const row = page.getByTestId('needs-email-row').first();
		await row.getByTestId('needs-email-input').fill('toast@example.test');
		await row.getByTestId('needs-email-save').click();
		await page.getByTestId('toast').first().waitFor();
		await shot(page, info, '05-card-toast-desktop', false);
	});
	// The calling queue, with the dock.
	await step('queue', async () => {
		await page.setViewportSize(DESK);
		await page.goto(`/sales/people/${mine()[0].id}?queue=today`);
		await hydrated(page);
		await page.waitForTimeout(800);
		await shot(page, info, '06-calling-layout-desktop', false);
		await page.getByTestId('queue-all').click();
		await shot(page, info, '06-queue-open-desktop', false);
		const dims = await page.evaluate(() =>
			[...document.querySelectorAll<HTMLElement>('[data-testid="queue-row"]')].slice(0, 3).map((el) => {
				const r = el.getBoundingClientRect();
				return `${Math.round(r.width)}x${Math.round(r.height)} ${getComputedStyle(el).gridTemplateColumns}`;
			})
		);
		problems.push(`queue rows: ${dims.join(' / ')}`);
		await page.keyboard.press('Escape');
		// The card on the next page after it was opened on Today: one line.
		await page.goto('/sales/today');
		await hydrated(page);
		await page.getByTestId('needs-email-show').click();
		await page.goto(`/sales/people/${mine()[2].id}`);
		await hydrated(page);
		await shot(page, info, '06-lead-after-open-desktop', false);
	});
	await step('queue phone', async () => {
		await page.setViewportSize(PHONE);
		await page.goto(`/sales/people/${mine()[0].id}?queue=today`);
		await hydrated(page);
		await page.waitForTimeout(800);
		await shot(page, info, '06-calling-layout-phone', false);
	});
	// The call card on the lead page.
	await step('call card', async () => {
		await page.setViewportSize(DESK);
		const p = mine()[1];
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		await shot(page, info, '07-lead-before-call-desktop', false);
		await page.getByRole('button', { name: /^Options for / }).first().click();
		await page.getByRole('menuitem', { name: /^Call/ }).click();
		await page.getByTestId('call-card').waitFor();
		await shot(page, info, '07-call-card-desktop', false);
		await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
		await page.waitForTimeout(500);
		await shot(page, info, '07-call-on-desktop', false);
		await page.goto(`/sales/people/${mine()[0].id}?queue=today`);
		await hydrated(page);
		await shot(page, info, '07-call-dock-desktop', false);
		await page.setViewportSize(PHONE);
		await page.waitForTimeout(500);
		await shot(page, info, '07-call-dock-phone', false);
	});
	finish(info);
});

test('look: the not-logged banner and the card', async ({ page }, info) => {
	await page.route('tel:*', (r) => r.abort());
	await signInAs(page, f.rep_a.email);
	await rich(page);
	for (const [vp, name] of [
		[DESK, 'desktop'],
		[PHONE, 'phone']
	] as const) {
		await step(`banner ${name}`, async () => {
			await page.setViewportSize(vp);
			await page.goto(`/sales/people/${mine()[5]?.id ?? mine()[1].id}`);
			await hydrated(page);
			if (!(await page.getByTestId('outcome-form').isVisible())) await page.getByTestId('call-main').click();
			await page.getByTestId('outcome-form').waitFor();
			await page.goto('/sales/people');
			await hydrated(page);
			await page.getByTestId('wrapup-banner').waitFor();
			await shot(page, info, `08-banner-card-${name}`, false);
			await page.getByTestId('needs-email-show').click();
			await shot(page, info, `08-banner-card-open-${name}`, false);
			await page.goto('/sales/today');
			await hydrated(page);
			await shot(page, info, `08-banner-today-${name}`, false);
		});
	}
	// The People list filtered to Needs email.
	for (const [vp, name] of [
		[DESK, 'desktop'],
		[PHONE, 'phone']
	] as const) {
		await step(`people filter ${name}`, async () => {
			await page.setViewportSize(vp);
			await page.goto('/sales/people?f=needs_email:yes');
			await hydrated(page);
			await page.waitForTimeout(800);
			await shot(page, info, `09-people-needs-email-${name}`, false);
		});
	}
	await step('filter menu', async () => {
		await page.setViewportSize(DESK);
		await page.goto('/sales/people');
		await hydrated(page);
		await page.getByTestId('filters-button').click();
		await shot(page, info, '09-people-filter-menu-desktop', false);
	});
	finish(info);
});

test('look: the outcome form with the email box', async ({ page }, info) => {
	await signInAs(page, f.rep_a.email);
	const p = mine()[0];
	await patch(page, p.id, { name: 'Venkataraghavan Subramaniam-Krishnamurthy' });
	for (const [vp, name] of [
		[DESK, 'desktop'],
		[PHONE, 'phone']
	] as const) {
		await step(`outcome ${name}`, async () => {
			await page.setViewportSize(vp);
			await page.goto(`/sales/people/${p.id}`);
			await hydrated(page);
			await page.getByTestId('log-outcome').click();
			const form = page.getByTestId('outcome-form');
			await pickOption(form.getByTestId('status-more'), 'Mail brochure');
			await form.getByTestId('chip-Tomorrow').click();
			await shot(page, info, `10-outcome-mb-${name}`, false);
			await shot(page, info, `10-outcome-mb-${name}-full`);
			await form.getByTestId('outcome-email-input').fill('client@');
			await shot(page, info, `10-outcome-mb-partial-${name}`, false);
			await form.getByTestId('wrapup-save').click({ force: true });
			await shot(page, info, `10-outcome-mb-pressed-${name}`, false);
			await form.getByTestId('status-MS').click();
			await shot(page, info, `11-outcome-ms-${name}`, false);
			await shot(page, info, `11-outcome-ms-${name}-full`);
		});
	}
	finish(info);
});

// ---- Booking: Google is the fake (as sales-email-meetings.spec.ts) ----

async function fakeConsent(page: Page, account: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({
			status: 302,
			headers: { location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}` }
		});
	});
}

async function dev(request: APIRequestContext, body: Record<string, unknown>) {
	const res = await request.post(`${API}/api/dev/sales/google`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
}

async function connect(page: Page, email: string, personId: string) {
	await fakeConsent(page, email);
	await page.goto(`/sales/people/${personId}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	await page.getByTestId('email-tab').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${personId}\\?tab=email&google=connected$`));
	await hydrated(page);
}

async function openBooking(page: Page) {
	await page.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: 'Book meeting' }).click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(dialog).toBeVisible();
	return dialog;
}

test('look: the booking dialog and the meeting line', async ({ page, request }, info) => {
	const p = mine()[0];
	await dev(request, { set_email: { person_id: p.id, email: 'venkataraghavan.subramaniam@brightleaf-appliances.example' } });
	await signInAs(page, f.rep_a.email);
	await connect(page, f.rep_a.email, p.id);
	await patch(page, p.id, { name: 'Venkataraghavan Subramaniam-Krishnamurthy' });
	await dev(request, { set_email: { person_id: p.id, email: '' } });
	for (const [vp, name] of [
		[DESK, 'desktop'],
		[PHONE, 'phone']
	] as const) {
		await step(`booking ${name}`, async () => {
			await page.setViewportSize(vp);
			await page.goto(`/sales/people/${p.id}`);
			await hydrated(page);
			const dialog = await openBooking(page);
			await page.waitForTimeout(600);
			await shot(page, info, `12-book-no-email-${name}`, false);
			await dialog.getByTestId('meeting-email').fill('not an address');
			await dialog.getByTestId('meeting-email').blur();
			await shot(page, info, `12-book-bad-email-${name}`, false);
			await dialog.getByTestId('meeting-email').fill('venkataraghavan.subramaniam@brightleaf-appliances.example');
			const colleague = dialog.locator('fieldset.team label').first();
			if (await colleague.count()) await colleague.getByRole('checkbox').check();
			await pickDate(dialog.getByTestId('meeting-date'), dayIn('Asia/Kolkata', 2));
			await pickOption(dialog.getByTestId('meeting-time'), '03:00');
			await dialog.getByTestId('meeting-book').click();
			await shot(page, info, `13-book-odd-hour-${name}`, false);
			await page.keyboard.press('Escape');
		});
	}
	await step('book and line', async () => {
		await page.setViewportSize(DESK);
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		const dialog = await openBooking(page);
		await dialog.getByTestId('meeting-email').fill('venkataraghavan.subramaniam@brightleaf-appliances.example');
		const colleague = dialog.locator('fieldset.team label').first();
		if (await colleague.count()) await colleague.getByRole('checkbox').check();
		await pickDate(dialog.getByTestId('meeting-date'), dayIn('Asia/Kolkata', 2));
		await pickOption(dialog.getByTestId('meeting-time'), '15:00');
		await dialog.getByTestId('meeting-book').click();
		const done = page.getByRole('dialog', { name: 'Meeting booked' });
		await done.waitFor();
		await shot(page, info, '14-booked-desktop', false);
		await done.getByRole('button', { name: 'Close' }).click();
		await page.getByTestId('meeting-line').waitFor();
		await shot(page, info, '15-meeting-line-desktop', false);
		await shot(page, info, '15-meeting-line-desktop-full');
		await page.setViewportSize(PHONE);
		await page.reload();
		await hydrated(page);
		await page.getByTestId('meeting-line').scrollIntoViewIfNeeded();
		await shot(page, info, '15-meeting-line-phone', false);
		await shot(page, info, '15-meeting-line-phone-full');
	});
	// Opted out.
	await step('opted out', async () => {
		const q = mine()[1];
		await dev(request, { set_email: { person_id: q.id, email: 'anita@brightleaf.example' } });
		await patch(page, q.id, { email_opt_out: true });
		for (const [vp, name] of [
			[DESK, 'desktop'],
			[PHONE, 'phone']
		] as const) {
			await page.setViewportSize(vp);
			await page.goto(`/sales/people/${q.id}`);
			await hydrated(page);
			await openBooking(page);
			await page.waitForTimeout(600);
			await shot(page, info, `16-book-opted-out-${name}`, false);
			await page.keyboard.press('Escape');
		}
	});
	finish(info);
});

test('look: the hidden numbers line and the import summary', async ({ page }, info) => {
	await signInAs(page, f.lead.email);
	const csv = [
		'KDM Name,Contact No,Corporate Ph no,Email Id',
		'Land Line,080 4123 4567,,land@un.example',
		'Toll Free,1800 123 4567,,toll@un.example',
		'Venkataraghavan Subramaniam-Krishnamurthy,98765 00302,+91 20 4000 1234,good@un.example'
	].join('\n');
	await step('import', async () => {
		await page.setViewportSize(DESK);
		await page.goto('/sales/imports');
		await hydrated(page);
		await page.getByTestId('import-file').setInputFiles({ name: 'look.csv', mimeType: 'text/csv', buffer: Buffer.from(csv) });
		await page.getByTestId('import-check').click();
		await page.getByTestId('import-check-step').waitFor();
		await page.getByLabel('India', { exact: true }).check();
		await shot(page, info, '17-import-check-desktop');
		await page.getByTestId('import-list-name').fill('Look');
		await page.getByTestId('import-start').click();
		await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
		await shot(page, info, '17-import-done-desktop');
	});
	await step('lead page', async () => {
		const r = await page.request.get('/api/sales/people?q=Venkataraghavan');
		const body = (await r.json()) as { items?: { id: string }[]; people?: { id: string }[]; rows?: { id: string }[] };
		const id = (body.items ?? body.people ?? body.rows ?? [])[0]?.id;
		if (!id) {
			await page.getByTestId('import-person').first().click();
		} else {
			await page.goto(`/sales/people/${id}`);
		}
		await hydrated(page);
		await page.getByTestId('hidden-numbers').first().waitFor();
		await shot(page, info, '18-hidden-numbers-desktop', false);
		await page.setViewportSize(PHONE);
		await page.reload();
		await hydrated(page);
		await shot(page, info, '18-hidden-numbers-phone', false);
		await shot(page, info, '18-hidden-numbers-phone-full');
	});
	finish(info);
});
