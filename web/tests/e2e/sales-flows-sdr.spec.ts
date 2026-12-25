/**
 * An SDR's multi-step paths on the lead page that no other spec walks to the end (the sales crawl,
 * `sales-crawl.spec.ts`, presses every control but cannot get these right):
 *
 * - after a call, each of the six quick outcomes, each followed by Save and next from Today;
 * - after a call, every other status (the "More…" list), each saved;
 * - Log outcome by hand with Later today, then set the next action and change it;
 * - Change an outcome from Activity;
 * - Book a meeting at an odd hour ("Book anyway"), move it (an odd hour asks first), cancel it;
 * - a WhatsApp template that is not undone goes, and shows in Activity;
 * - the keys: Alt+O, 1 to 6, Escape, Alt+C then "Didn't call"; Alt+C and Alt+H on a browser call.
 *
 * Already walked elsewhere, so not here: a call with No answer, CB tomorrow and Later today after a
 * call (sales-wrap-up), delete an outcome (crm-feedback), an email from a template, with a link and
 * with an empty merge field (sales-email-meetings), WhatsApp free text after the lead writes
 * (sales-lead-activity), DC to the closer and Booked by me (rep-day), Ctrl+Enter in the note box
 * (rep-day).
 *
 * Google is the API's fake (`SALES_GOOGLE_FAKE=1`), WhatsApp the fake sender, calls the scripted fake
 * provider; nothing leaves this machine (`localOnly`).
 *
 * From web/:  npx playwright test sales-flows-sdr
 */
import { expect, test, type Page } from '@playwright/test';
import { callingOn, fake, fakeSoftphone } from './calls';
import { pickDate, pickOption } from './controls';
import { call, connectGoogle, hydrated, istDay, istInstant, noDialler, noTopUp, person } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 180_000 });

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

/** Rep A's people (eight in the fixture; twenty after `everyoneToRepA`). */
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

/** The sales manager gives every lead to rep A (for the tests that need more than eight). */
async function everyoneToRepA(page: Page) {
	await signInAs(page, f.lead.email);
	const others = f.people.filter((p) => p.owner_id !== f.rep_a.id).map((p) => p.id);
	const r = await call(page, 'POST', '/api/sales/assign', { person_ids: others, company_ids: [], to: f.rep_a.id });
	expect(r.ok, r.text).toBeTruthy();
	return f.people.map((p) => p.id);
}

async function openLead(page: Page, id: string, query = '') {
	await page.goto(`/sales/people/${id}${query}`);
	await hydrated(page);
	await expect(page.getByTestId('lead-page')).toBeVisible();
}

const form = (page: Page) => page.getByTestId('outcome-form');

/** Call from my phone, then Answered. */
async function callAnswered(page: Page) {
	await page.getByTestId('call-main').click();
	await expect(form(page)).toBeVisible();
	await form(page).getByTestId('toggle-connected').click();
}

/** What a chosen status still needs: a day for the next action, the meeting's day and time, or
 *  the client's email (Mail brochure and Meeting scheduled on a lead with none, 23 Dec). */
async function fillDetails(page: Page) {
	const f0 = form(page);
	const email = f0.getByTestId('outcome-email-input');
	if (await email.isVisible()) await email.fill('client@example.test');
	const tomorrow = f0.getByTestId('chip-Tomorrow');
	if (await tomorrow.isVisible()) await tomorrow.click();
	const time = f0.getByTestId('meeting-time');
	if (await time.isVisible()) {
		await pickDate(f0.getByRole('button', { name: /^Meeting day,/ }), istDay(1));
		await pickOption(time, '11:00');
	}
}

/** Save is ready (else the reason it says is the failure). */
async function expectReady(page: Page) {
	const save = form(page).getByTestId('wrapup-save');
	const why = form(page).locator('#wrapup-why');
	if ((await save.getAttribute('aria-disabled')) === 'true') {
		throw new Error(`Save is greyed: ${(await why.textContent().catch(() => '')) ?? ''}`);
	}
	return save;
}

const leadId = (page: Page) => /\/sales\/people\/([0-9a-f-]{36})/.exec(page.url())?.[1] ?? '';

// ---------------------------------------------------------------------------------------------

test('after a call, each quick outcome saves and Save and next opens the next lead', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await page.getByTestId('start-calling').click();
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]{36}\?queue=today/);
	await hydrated(page);

	await callAnswered(page);
	const codes = await form(page)
		.locator('[data-status]')
		.evaluateAll((es) => es.map((e) => e.getAttribute('data-status') ?? ''));
	expect(codes.length, 'six quick buttons at most').toBeGreaterThan(0);
	expect(codes.length).toBeLessThanOrEqual(6);
	expect(codes.length, 'enough leads for every quick outcome').toBeLessThanOrEqual(mine().length - 1);

	const seen = new Set<string>();
	for (const [i, code] of codes.entries()) {
		const id = leadId(page);
		expect(seen.has(id), 'Save and next never comes back to a lead already done').toBe(false);
		seen.add(id);
		if (i > 0) await callAnswered(page);
		await form(page).getByTestId(`status-${code}`).click();
		await expect(form(page).getByTestId(`status-${code}`)).toHaveAttribute('aria-pressed', 'true');
		await fillDetails(page);
		const save = await expectReady(page);
		await expect(save).toContainText('Save and next');
		await save.click();
		await expect(page).not.toHaveURL(new RegExp(`/sales/people/${id}\\b`));
		await hydrated(page);
		await expect.poll(async () => (await person(page, id)).status, { message: `the lead saved with ${code}` }).toBe(code);
	}
});

test('after a call, every status of the More list saves', async ({ page }) => {
	const ids = await everyoneToRepA(page);
	await signInAs(page, f.rep_a.email);
	const all = ((await call(page, 'GET', '/api/sales/statuses')).json as { statuses: { code: string; label: string }[] }).statuses;

	await openLead(page, ids[0]);
	await callAnswered(page);
	const more = form(page).getByTestId('status-more');
	await expect(more).toBeVisible();
	await more.click();
	const labels = (await page.getByRole('option').allInnerTexts()).map((t) => t.split('\n')[0].trim()).filter(Boolean);
	await page.keyboard.press('Escape');
	// Company onboarded opens onboarding instead (sales-team.spec.ts walks it).
	const todo = labels.filter((l) => l !== 'Company onboarded');
	expect(todo.length, 'the More list has statuses').toBeGreaterThan(0);
	expect(todo.length, 'enough leads for every status').toBeLessThanOrEqual(ids.length);

	for (const [i, label] of todo.entries()) {
		const id = ids[i];
		const code = all.find((s) => s.label === label)?.code;
		expect(code, `"${label}" is a status the API knows`).toBeTruthy();
		if (i > 0) {
			await openLead(page, id);
			await callAnswered(page);
		}
		await pickOption(form(page).getByTestId('status-more'), label);
		await fillDetails(page);
		const save = await expectReady(page);
		await save.click();
		await expect(form(page), `"${label}" saved and the form closed`).toHaveCount(0);
		await expect.poll(async () => (await person(page, id)).status, { message: `the lead saved with ${label}` }).toBe(code);
	}
});

/** The wall clock in India at `ms`: its day and its time to the minute. */
function istWall(ms: number): { day: string; time: string } {
	const parts = new Intl.DateTimeFormat('en-GB', {
		timeZone: 'Asia/Kolkata',
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		hourCycle: 'h23'
	}).formatToParts(new Date(ms));
	const part = (t: string) => parts.find((x) => x.type === t)?.value ?? '';
	return { day: `${part('year')}-${part('month')}-${part('day')}`, time: `${part('hour')}:${part('minute')}` };
}

// The browser runs on UTC with its clock pinned: "Later today" logged by hand is the server's own
// rule (round 3, 2.6: the studio's gap, its hours and the rep's days; the browser no longer works
// the time out, on its own zone before Today arrives).
test.describe('a browser on UTC', () => {
	test.use({ timezoneId: 'UTC' });

test('Log outcome by hand with Later today, then set the next action and change it', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);

	// By hand: no call. Call back, Later today.
	await page.getByTestId('log-outcome').click();
	await expect(form(page)).toBeVisible();
	await expect(form(page).getByRole('heading', { name: 'Log an outcome' })).toBeVisible();
	await form(page).getByTestId('status-CB').click();
	await form(page).getByTestId('chip-Later today').click();
	await expect(form(page).getByTestId('chip-Later today')).toHaveAttribute('aria-pressed', 'true');
	await page.clock.setFixedTime(new Date());
	const before = Date.now();
	const sent = page.waitForRequest((r) => r.method() === 'POST' && /\/api\/sales\/people\/[^/]+\/status$/.test(r.url()));
	await (await expectReady(page)).click();
	// The browser asks for Later today and says no time of its own.
	const body = (await sent).postDataJSON() as Record<string, unknown>;
	expect(body).toMatchObject({ code: 'CB', later_today: true });
	expect(body.follow_up_on ?? null).toBeNull();
	expect(body.follow_up_time ?? null).toBeNull();
	await expect(form(page)).toHaveCount(0);
	await expect.poll(async () => (await person(page, p.id)).status).toBe('CB');
	const after = Date.now();
	// The studio's default: 3 hours on, inside 09:00 to 18:00 in India (the rep's zone); past
	// that, or on a day off, 09:00 on the next working day.
	const later = await person(page, p.id);
	const got = `${later.follow_up_on} ${later.follow_up_time?.slice(0, 5)}`;
	const sameDay = new Set<string>();
	for (let t = before - 60_000; t <= after + 60_000; t += 10_000) {
		const today = istWall(t).day;
		const back = istWall(t + 3 * 3_600_000);
		if (back.day === today && back.time < '18:00') sameDay.add(`${today} ${back.time < '09:00' ? '09:00' : back.time}`);
	}
	if (later.follow_up_on === istDay(0) && sameDay.size > 0) expect([...sameDay], 'three hours on, by the server').toContain(got);
	else {
		expect(later.follow_up_on! > istDay(0), `the next working morning: ${got}`).toBe(true);
		expect(later.follow_up_time?.slice(0, 5)).toBe('09:00');
	}

	// Set the next action: a WhatsApp in three days at 15:00.
	await page.reload();
	await hydrated(page);
	await page.getByTestId('set-next-action-open').click();
	let dialog = page.getByTestId('set-next-action');
	await expect(dialog).toBeVisible();
	await pickDate(dialog.getByLabel('Next action day').first(), istDay(3));
	await dialog.getByTestId('next-do-whatsapp').click();
	await pickOption(dialog.getByTestId('next-time'), '15:00');
	await dialog.getByTestId('next-action-save').click();
	await expect(dialog).toHaveCount(0);
	await expect.poll(async () => (await person(page, p.id)).follow_up_on).toBe(istDay(3));
	let now = await person(page, p.id);
	expect(now.follow_up_action).toBe('whatsapp');
	expect(now.follow_up_time?.slice(0, 5)).toBe('15:00');
	await expect(page.getByTestId('next-step')).toContainText(/WhatsApp/);

	// Change it: a call in five days.
	await page.getByTestId('set-next-action-open').click();
	dialog = page.getByTestId('set-next-action');
	await pickDate(dialog.getByLabel('Next action day').first(), istDay(5));
	await dialog.getByTestId('next-do-call').click();
	await dialog.getByTestId('next-action-save').click();
	await expect(dialog).toHaveCount(0);
	await expect.poll(async () => (await person(page, p.id)).follow_up_on).toBe(istDay(5));
	now = await person(page, p.id);
	expect(now.follow_up_action).toBe('call');
});
});

test('Change an outcome from Activity: the form opens with it and saves the new status', async ({ page }) => {
	const p = mine()[1];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	await page.getByTestId('log-outcome').click();
	await form(page).getByTestId('status-CB').click();
	await form(page).getByTestId('chip-Tomorrow').click();
	await (await expectReady(page)).click();
	await expect(form(page)).toHaveCount(0);
	await expect.poll(async () => (await person(page, p.id)).status).toBe('CB');

	// The outcome's own entry (a remark by hand would be a note of its own, with no Change).
	const entry = page.getByTestId('timeline-entry').filter({ hasText: 'Call back' }).filter({ has: page.getByTestId('entry-more') }).first();
	await expect(entry).toBeVisible();
	await entry.getByTestId('entry-more').click();
	await entry.getByTestId('entry-change').click({ timeout: 10_000 });
	await expect(form(page)).toBeVisible();
	await expect(form(page).getByRole('heading', { name: 'Change this outcome' })).toBeVisible();
	const answered = form(page).getByTestId('toggle-connected');
	if ((await answered.isVisible()) && (await answered.getAttribute('aria-pressed')) !== 'true') await answered.click();
	await form(page).getByTestId('status-FP').click();
	await fillDetails(page);
	const save = await expectReady(page);
	await expect(save).toContainText('Save change');
	await save.click();
	await expect(form(page)).toHaveCount(0);
	await expect.poll(async () => (await person(page, p.id)).status).toBe('FP');
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'Future prospect' }).first()).toBeVisible();
});

test('Book a meeting at an odd hour (Book anyway), move it, and cancel it', async ({ page, request }) => {
	const p = mine()[2];
	// The lead is invited by email: it needs an address (else Book asks for one first).
	const addr = await request.post(`${API}/api/dev/sales/google`, { data: { set_email: { person_id: p.id, email: 'priya.nair@brightleaf.example' } } });
	expect(addr.status(), await addr.text()).toBe(200);
	await signInAs(page, f.rep_a.email);
	expect(await connectGoogle(page, f.rep_a.email), 'Google connects through the fake').toBeNull();
	await openLead(page, p.id);
	const meetings = async () =>
		(((await call(page, 'GET', `/api/sales/meetings?person_id=${p.id}`)).json as { meetings: { id: string; at: string; state: string }[] }).meetings ?? []).filter(
			(m) => m.state === 'booked'
		);

	// Book at 22:00 their time: the form asks first, then books.
	await page.getByTestId('person-more').first().click();
	await page.getByRole('menuitem', { name: 'Book meeting' }).click();
	const book = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(book).toBeVisible();
	await pickDate(book.getByTestId('meeting-date'), istDay(1));
	await pickOption(book.getByTestId('meeting-time'), '22:00');
	await book.getByTestId('meeting-book').click();
	await expect(book.getByTestId('meeting-odd-hour')).toBeVisible();
	await expect(book.getByTestId('meeting-book')).toHaveText('Book anyway');
	expect(await meetings(), 'nothing is booked before Book anyway').toHaveLength(0);
	await book.getByTestId('meeting-book').click();
	const booked = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(booked.getByTestId('meet-link')).toHaveAttribute('href', /^https:\/\/meet\.google\.com\//);
	await booked.getByRole('button', { name: 'Close' }).click();
	await expect.poll(async () => (await meetings()).map((m) => new Date(m.at).toISOString())).toEqual([istInstant(istDay(1), '22:00')]);

	// Move: an odd hour asks first ("Change the time" keeps it), then 11:00 moves it.
	await page.reload();
	await hydrated(page);
	const line = page.getByTestId('meeting-line');
	await expect(line).toBeVisible();
	await line.getByTestId('meeting-move').click();
	await pickOption(page.getByTestId('meeting-move-time'), '06:00');
	await line.getByRole('button', { name: 'Move', exact: true }).click();
	const ask = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move anyway' }) });
	await expect(ask).toBeVisible();
	await ask.getByRole('button', { name: 'Change the time' }).click();
	await expect(ask).toHaveCount(0);
	expect((await meetings()).map((m) => new Date(m.at).toISOString())).toEqual([istInstant(istDay(1), '22:00')]);
	await pickOption(page.getByTestId('meeting-move-time'), '11:00');
	await line.getByRole('button', { name: 'Move', exact: true }).click();
	await expect(page.getByText('Meeting moved. Google sent the new time to everyone invited')).toBeVisible();
	await expect.poll(async () => (await meetings()).map((m) => new Date(m.at).toISOString())).toEqual([istInstant(istDay(1), '11:00')]);

	// Cancel: a confirm, then nothing booked.
	await line.getByTestId('meeting-cancel').click();
	const confirm = page.getByRole('dialog', { name: 'Cancel this meeting?' });
	await expect(confirm).toBeVisible();
	await confirm.getByRole('button', { name: 'Cancel meeting' }).click();
	// Exact: the activity list may already show "Meeting cancelled (Thu 24 Dec …)" too.
	await expect(page.getByText('Meeting cancelled', { exact: true })).toBeVisible();
	await expect.poll(async () => (await meetings()).length).toBe(0);
});

test('a WhatsApp template that is not undone goes, and shows in Activity', async ({ page }) => {
	const p = mine()[3];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	await page.getByTestId('compose-whatsapp').click();
	const list = page.getByTestId('wa-templates');
	await expect(list).toBeVisible();
	await list.getByRole('button', { name: 'Send the Intro template' }).click();
	await expect(page.getByTestId('wa-template-held')).toContainText('Intro');
	// Held five seconds for Undo, then it goes.
	await expect(page.getByTestId('wa-template-held')).toHaveCount(0, { timeout: 20_000 });
	await expect
		.poll(
			async () => {
				await page.reload();
				await hydrated(page);
				return page.getByTestId('activity').getByTestId('wa-message').count();
			},
			{ timeout: 30_000, message: 'the template shows in Activity' }
		)
		.toBeGreaterThan(0);
});

test('the keys: Alt+O, 1 to 6, Escape, and Alt+C then "Didn\'t call" logs nothing', async ({ page }) => {
	const p = mine()[4];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	const entries = async () => page.getByTestId('timeline-entry').count();
	const before = await entries();
	const statusBefore = (await person(page, p.id)).status;

	// Alt+O opens Log an outcome; 1 to 6 choose a quick status each; the last one stays chosen.
	await page.keyboard.press('Alt+O');
	await expect(form(page)).toBeVisible();
	const quick = await form(page).locator('[data-status]').evaluateAll((es) => es.map((e) => e.getAttribute('data-status') ?? ''));
	for (const [i, code] of quick.entries()) {
		await page.keyboard.press(String(i + 1));
		await expect(form(page).getByTestId(`status-${code}`)).toHaveAttribute('aria-pressed', 'true');
		await expect(form(page).locator('[data-status][aria-pressed="true"]')).toHaveCount(1);
	}
	// Something chosen: Escape is ignored, and Close asks first (audit 23 Dec).
	await page.keyboard.press('Escape');
	await expect(form(page)).toBeVisible();
	await form(page).getByTestId('outcome-close').first().click();
	const ask = page.getByRole('dialog', { name: 'Close without saving?' });
	await ask.getByRole('button', { name: 'Close without saving' }).click();
	await expect(form(page)).toHaveCount(0);

	// Opened and left empty: Escape closes it.
	await page.keyboard.press('Alt+O');
	await expect(form(page)).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(form(page)).toHaveCount(0);

	// Alt+C: Call from my phone; "Didn't call" closes the form and logs nothing.
	await page.keyboard.press('Alt+C');
	await expect(form(page)).toBeVisible();
	await expect(form(page).getByRole('heading', { name: `Calling ${p.name}…` })).toBeVisible();
	await form(page).getByTestId('didnt-call').click();
	await expect(form(page)).toHaveCount(0);
	await page.reload();
	await hydrated(page);
	expect(await entries(), 'nothing was logged').toBe(before);
	expect((await person(page, p.id)).status, 'the status is as it was').toBe(statusBefore);
	expect(errors).toEqual([]);
});

test('Alt+C calls in the browser and Alt+H hangs up; the outcome form follows', async ({ page, request }) => {
	const p = mine()[5];
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
	await page.keyboard.press('Alt+C');
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	await expect(card).toContainText(p.name);
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(card).toContainText('On call');
	let callId: string | undefined;
	await expect
		.poll(async () => {
			const r = await call(page, 'GET', `/api/sales/people/${p.id}/calls`);
			callId = (r.json as { calls?: { id: string }[] } | null)?.calls?.[0]?.id;
			return callId;
		})
		.toBeTruthy();
	await fake(request, { action: 'details', call_id: callId, status: 'no-answer', talk_s: 0, duration_s: 20 });
	await page.keyboard.press('Alt+H');
	// The result is already in, so the card can go straight to the outcome form and vanish;
	// the hang-up is proven by the form and by no card still saying "On call".
	await expect(form(page)).toBeVisible({ timeout: 15_000 });
	await expect(card.filter({ hasText: 'On call' })).toHaveCount(0);
});
