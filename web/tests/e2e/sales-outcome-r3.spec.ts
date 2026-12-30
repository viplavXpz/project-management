/**
 * Round 3 of the audit, area 1: the outcome form, the lead's brief and the WhatsApp template's
 * Undo, as a rep meets them.
 *
 * - B10 (owner, 25 Dec): the phone's outcome sheet opens with nothing ticked.
 * - B9: "Call back on…" after a miss on a lead nobody has reached says it stays at No response
 *   with that day (the server's rule is area 2's).
 * - 1.8: the No answer form's words; the contact rules' button is named by what it shows.
 * - 1.9: one main action for Meeting scheduled ("Save and book"); 1.11: Remarks says the client
 *   reads it.
 * - 1.10: an outcome logged by hand says when the lead is back on the list.
 * - 1.12: the dialled number grouped; the three other ways on in one row on a phone.
 * - 1.7: the template's Undo keeps its time while the rep is on it, and the focus is not lost.
 *
 * Round 4, area 3: closing Call back on… drops its day (3.1); the greyed WhatsApp saves nothing
 * (3.2); the no-answer line's words (3.4); a held template says "sent" (3.5); Save and book saves
 * once booked (3.10, tc #7); Help's No answer (3.9).
 *
 * Round 5, area 8: the no-answer line on a closed lead (8.2); the meeting remarks say who reads
 * them, and Book never sends the lead's stored ones (8.3); Save and book on a lead in India, and
 * the night-hour question on one far away (8.13, tc #17).
 *
 * Round 6, area 8: the lines are pinned by `data-line`, not by their sentences (tc #14); a closed
 * lead nobody reached says it reopens at No response; "attempt N" only on a miss that is a try
 * (8.4); "Didn't call" beside Save (8.5); the bulk Next action panel (8.3).
 *
 * Round 7, area 1: "Call back on…" names its chips, keeps its date box at the date width and
 * says the day is being picked (1.8); "attempt N" is pinned by the heading's `data-attempt`, and
 * the second-miss test runs on a browser clock in the half-day of the saved miss (1.9).
 *
 * Calls are "Call from my phone" (no dialler in a test browser); nothing leaves this machine.
 *
 * From web/:  npx playwright test sales-outcome-r3
 */
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { hydrated, istDay, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);
const form = (page: Page) => page.getByTestId('outcome-form');

async function lead(page: Page, id: string) {
	return (await (await page.request.get(`/api/sales/people/${id}`)).json()) as {
		status: string;
		follow_up_on: string | null;
		tries: number;
		updated_at: string;
	};
}

/** Every POST the page sends to `path` (a regular expression on the path), from now on. */
function posts(page: Page, path: RegExp) {
	const seen: Record<string, unknown>[] = [];
	page.on('request', (r) => {
		if (r.method() === 'POST' && path.test(new URL(r.url()).pathname)) seen.push((r.postDataJSON() ?? {}) as Record<string, unknown>);
	});
	return seen;
}

async function openLead(page: Page, id: string) {
	await page.goto(`/sales/people/${id}`);
	await hydrated(page);
	await expect(page.getByTestId('lead-page')).toBeVisible();
}

test('the phone sheet opens with nothing ticked; Call back on… keeps a new lead at No response with the day', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.setViewportSize({ width: 390, height: 844 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	const sheet = form(page);
	await expect(sheet).toBeVisible();
	// B10: neither is picked, and Save waits for the rep to say.
	await expect(sheet.getByTestId('toggle-no-answer')).toHaveAttribute('aria-pressed', 'false');
	await expect(sheet.getByTestId('toggle-connected')).toHaveAttribute('aria-pressed', 'false');
	await expect(sheet.getByText('When the call ends, say how it went.')).toBeVisible();
	await expect(sheet.getByTestId('wrapup-save')).toHaveAttribute('aria-disabled', 'true');

	await sheet.getByTestId('toggle-no-answer').click();
	await expect(sheet.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'untouched-retry');
	await expect(sheet.getByTestId('no-answer-line')).toContainText('Set to No response');
	// The three other ways on share one row (ui #74).
	const tops = await Promise.all(['call-again', 'whatsapp-instead', 'call-back-on'].map(async (id) => Math.round((await sheet.getByTestId(id).boundingBox())!.y)));
	expect(new Set(tops).size, `one row: ${tops}`).toBe(1);

	// B9: Call back on… a day says what the save does (the server's rule is area 2's, tested in
	// sales-wrap-up); the day is kept and the try counted.
	await sheet.getByTestId('call-back-on').click();
	// Round 7, 1.8: the chips are named, and the line speaks of the day being picked at once.
	await expect(sheet.getByRole('group', { name: 'Call back on' })).toBeVisible();
	await expect(sheet.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'untouched-day');
	await expect(sheet.getByTestId('no-answer-line')).toContainText('you call back on the day you pick');
	await sheet.getByTestId('callback').getByTestId('chip-Tomorrow').click();
	// Round 4, 3.4: the last try still moves the lead on (B9), so the line no longer promises the day.
	// Round 5, 8.2: a new lead is set to No response (not "stays"), and the last try parks it or
	// moves it on the first time.
	await expect(sheet.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'untouched-day');
	await expect(sheet.getByTestId('no-answer-line')).toContainText('Set to No response');
	await sheet.getByTestId('wrapup-save').click();
	await expect(sheet).toHaveCount(0);
	const after = await lead(page, p.id);
	// NR, not CB (tc #8: before B9 a CB kept the day and the try too).
	expect([after.status, after.follow_up_on, after.tries]).toEqual(['NR', istDay(1), 1]);
});

test('closing Call back on… drops the day picked in it: Save saves the plain miss (round 4, 3.1)', async ({ page }) => {
	const p = mine()[6];
	await signInAs(page, f.rep_a.email);
	await page.setViewportSize({ width: 1366, height: 768 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	const card = form(page);
	await card.getByTestId('toggle-no-answer').click();
	await card.getByTestId('call-back-on').click();
	// Round 7, 1.8: the date box keeps the kit's date width (it stretched to about 930 px).
	expect((await card.getByTestId('callback-date').boundingBox())!.width).toBeLessThanOrEqual(200.5);
	await card.getByTestId('callback').getByTestId('chip-Tomorrow').click();
	await expect(card.getByTestId('call-back-on')).toHaveAttribute('aria-pressed', 'true');
	// Closed again: the day goes with it, and the line says the plain miss.
	await card.getByTestId('call-back-on').click();
	await expect(card.getByTestId('callback')).toHaveCount(0);
	await expect(card.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'untouched-retry');
	// Opened again, nothing is picked.
	await card.getByTestId('call-back-on').click();
	await expect(card.getByTestId('callback').getByTestId('chip-Tomorrow')).toHaveAttribute('aria-pressed', 'false');
	await card.getByTestId('call-back-on').click();
	const sent = posts(page, /\/wrap-up$/);
	await card.getByTestId('wrapup-save').click();
	await expect(card).toHaveCount(0);
	expect(sent).toHaveLength(1);
	expect(sent[0]).toMatchObject({ connected: false });
	expect(sent[0].status ?? null, 'no Call back and no day').toBeNull();
	const after = await lead(page, p.id);
	expect([after.status, after.follow_up_on, after.tries]).toEqual(['NR', null, 1]);
});

test('the greyed WhatsApp saves nothing and says why (round 4, 3.2)', async ({ page }) => {
	const p = mine()[7];
	await signInAs(page, f.rep_a.email);
	const before = await lead(page, p.id);
	const off = await page.request.patch(`/api/sales/people/${p.id}`, { data: { updated_at: before.updated_at, whatsapp_opt_out: true } });
	expect(off.ok(), await off.text()).toBeTruthy();
	await page.setViewportSize({ width: 1366, height: 768 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	const card = form(page);
	await card.getByTestId('toggle-no-answer').click();
	const wa = card.getByTestId('whatsapp-instead');
	await expect(wa).toHaveAttribute('aria-disabled', 'true');
	await expect(wa).toHaveAccessibleDescription("Can't use WhatsApp here. Opted out of WhatsApp.");
	const sent = posts(page, /\/wrap-up$/);
	// Greyed with aria-disabled (it can still be pressed, and says why): Playwright's own check
	// counts it as not enabled.
	await wa.click({ force: true });
	// Nothing saved: the form stays, with the reason, and the try is not counted.
	await expect(card.getByRole('alert').filter({ hasText: "Can't use WhatsApp here. Opted out of WhatsApp." })).toBeVisible();
	await expect(card).toBeVisible();
	expect(sent).toHaveLength(0);
	expect((await lead(page, p.id)).tries).toBe(0);
	// The three other ways on stay on one row under Save in the desktop card (round 4, 3.8).
	const tops = await Promise.all(['call-again', 'whatsapp-instead', 'call-back-on'].map(async (id) => Math.round((await card.getByTestId(id).boundingBox())!.y)));
	expect(new Set(tops).size, `one row: ${tops}`).toBe(1);
});

test('on a qualified lead a miss counts no try, and the laptop shows the dialled number grouped', async ({ page }) => {
	const p = mine()[1];
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'DC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.setViewportSize({ width: 1366, height: 768 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	await expect(form(page)).toBeVisible();
	// Grouped to read (ui #72): "+91 98765 01234", not "+919876501234".
	await expect(form(page).getByTestId('dialled-number')).toHaveText(/^\+\d{1,3}( \d{2,6})+$/);
	await form(page).getByTestId('toggle-no-answer').click();
	await expect(form(page).getByTestId('no-answer-line')).toHaveAttribute('data-line', 'qualified-stays');
	// No try is counted, so the heading names no attempt (round 6, 8.4).
	await expect(form(page).getByRole('heading', { level: 2 }).first()).toHaveAttribute('data-attempt', '');
	await form(page).getByTestId('call-back-on').click();
	await form(page).getByTestId('callback').getByTestId('chip-Tomorrow').click();
	// Round 4, 3.4 (with area 1's 1.2): a miss never changes a qualified lead's status.
	await expect(form(page).getByTestId('no-answer-line')).toHaveAttribute('data-line', 'qualified-day');
	await expect(form(page).getByTestId('no-answer-line')).toContainText('Discovery call done');
	// Saved (tc #8): no try, and the day is the lead's next action. The status the server keeps is
	// area 1's rule, tested in the API's own tests.
	await form(page).getByTestId('wrapup-save').click();
	await expect(form(page)).toHaveCount(0);
	const after = await lead(page, p.id);
	expect([after.follow_up_on, after.tries]).toEqual([istDay(1), 0]);
});

test('an outcome logged by hand says when the lead is back on the list', async ({ page }) => {
	const p = mine()[2];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	await page.getByTestId('log-outcome').click();
	await form(page).getByTestId('status-CB').click();
	await form(page).getByTestId('chip-Tomorrow').click();
	await form(page).getByTestId('wrapup-save').click();
	const day = new Date(`${istDay(1)}T12:00:00Z`).toLocaleDateString('en-GB', { weekday: 'long', timeZone: 'UTC' });
	await expect(page.getByTestId('toast').filter({ hasText: `Back on your list ${day}` })).toBeVisible();
});

test('Meeting scheduled has one main action, and Remarks says the client reads it', async ({ page }) => {
	const p = mine()[3];
	await signInAs(page, f.rep_a.email);
	// The rep's calendar is connected (only its answer is played here: nothing is booked).
	await page.route('**/api/sales/google', (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ state: 'connected', email: 'rep@example.test' }) }));
	await openLead(page, p.id);
	await page.getByTestId('log-outcome').click();
	const card = form(page);
	await card.getByTestId('status-MS').click();
	await expect(card.getByTestId('meeting-remarks')).toHaveAccessibleName("Remarks · goes on the client's invitation");
	// The invitation takes 1,000 characters, and so does the box (round 5, 8.3).
	await expect(card.getByTestId('meeting-remarks')).toHaveAttribute('maxlength', '1000');
	await card.getByTestId('outcome-email-input').fill('client@example.test');
	await pickDate(card.getByTestId('status-detail').getByRole('button', { name: /^Meeting day/ }).first(), istDay(3));
	await pickOption(card.getByTestId('meeting-time'), '15:00');
	const save = card.getByTestId('wrapup-save');
	await expect(save).toContainText('Save and book');
	// It books first: the booking window opens; closed, nothing is saved.
	await save.click();
	const book = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(book).toBeVisible();
	await book.getByRole('button', { name: 'Cancel' }).click();
	await expect(book).toHaveCount(0);
	await expect(card).toBeVisible();
	expect((await lead(page, p.id)).status).not.toBe('MS');
	// Saved without a booking, remarks typed stay on the lead and are not sent: the button says so.
	await card.getByTestId('meeting-remarks').fill('Agenda');
	await expect(card.getByTestId('save-unbooked')).toHaveAccessibleDescription(/Saved without booking, the remarks stay on the lead and are not sent\./);
	// Saved without a booking when the rep says so.
	await card.getByTestId('save-unbooked').click();
	await expect(card.getByTestId('unbooked-ask')).toContainText('Save without booking? No invite or reminders go to the client.');
	await card.getByTestId('unbooked-save').click();
	await expect(card).toHaveCount(0);
	expect((await lead(page, p.id)).status).toBe('MS');
});

test('Save and book saves the outcome once the meeting is booked, and only once (tc #7)', async ({ page }) => {
	const p = mine()[3];
	await signInAs(page, f.rep_a.email);
	// The lead has an email (the booking's own saving of it is played here, not run).
	const before = await lead(page, p.id);
	// In India, as the rep: 15:00 is an ordinary hour for both, so Book never asks about the hour
	// (round 5, 8.13 / tc #17: it depended on the lead's zone and the day).
	const mail = await page.request.patch(`/api/sales/people/${p.id}`, { data: { updated_at: before.updated_at, email: 'client@example.test', time_zone: 'Asia/Kolkata' } });
	expect(mail.ok(), await mail.text()).toBeTruthy();
	// The rep's calendar is connected and Google books the meeting: only their answers are played.
	await page.route('**/api/sales/google', (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ state: 'connected', email: 'rep@example.test' }) }));
	await page.route('**/api/sales/meetings', (r) => {
		if (r.request().method() !== 'POST') return r.continue();
		const sent = r.request().postDataJSON() as { at: string; minutes: number };
		return r.fulfill({
			status: 201,
			contentType: 'application/json',
			body: JSON.stringify({
				id: '00000000-0000-4000-8000-000000000001',
				at: sent.at,
				minutes: sent.minutes,
				state: 'booked',
				confirmed_at: new Date().toISOString(),
				meet_url: 'https://meet.example.test/abc',
				copy_text: 'Meeting with the studio',
				guests: [{ name: 'The client', email: 'client@example.test', role: 'client' }],
				attendees: ['client@example.test']
			})
		});
	});
	await openLead(page, p.id);
	await page.getByTestId('log-outcome').click();
	const card = form(page);
	await card.getByTestId('status-MS').click();
	await pickDate(card.getByTestId('status-detail').getByRole('button', { name: /^Meeting day/ }).first(), istDay(3));
	await pickOption(card.getByTestId('meeting-time'), '15:00');
	const saves = posts(page, /\/api\/sales\/people\/[^/]+\/status$/);
	await card.getByTestId('wrapup-save').click();
	const book = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(book).toBeVisible();
	const go = book.getByTestId('meeting-book');
	await expect(go).not.toHaveAttribute('aria-disabled', 'true');
	await go.click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done).toBeVisible();
	// Nothing is saved while the booked window is open; closed, the outcome saves by itself.
	expect(saves).toHaveLength(0);
	await done.getByRole('button', { name: 'Close' }).click();
	await expect(card).toHaveCount(0);
	await expect.poll(async () => (await lead(page, p.id)).status).toBe('MS');
	expect(saves).toHaveLength(1);
	expect(saves[0]).toMatchObject({ code: 'MS' });
});

test("the contact rules' button is named by what it shows", async ({ page }) => {
	const p = mine()[4];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	// The fixture lead has no email: the button shows "No email yet", and says it (ux #8).
	await page.getByTestId('brief-person-fold').click();
	const rules = page.getByTestId('contact-rules').first();
	await expect(rules).toContainText('No email yet');
	await expect(rules).toHaveAccessibleName('Call, WhatsApp, No email yet. Change the contact rules');
});

test("a WhatsApp template's Undo keeps its time while the rep is on it, and the focus is not lost", async ({ page }) => {
	const p = mine()[5];
	// The page's clock is the test's (tc #9): the hold is proven over 30 s, not a 1.5 s margin.
	await page.clock.install();
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	await page.getByTestId('compose-whatsapp').click();
	const list = page.getByTestId('wa-templates');
	await expect(list).toBeVisible();
	const said = page.getByTestId('wa-template-said');
	await list.getByRole('button', { name: 'Send the Intro template' }).click();
	const held = page.getByTestId('wa-template-held');
	await expect(held).toContainText('Intro');
	await expect(page.getByTestId('wa-template-undo')).toBeFocused();
	await expect(said).toHaveText('Sending “Intro” in 5 seconds. Undo stops it.');
	// The rep moves on to "Send now" inside the line: its time stands still (ux #3).
	await page.keyboard.press('Tab');
	await page.clock.runFor(30_000);
	await expect(held).toBeVisible();
	// Undo still works then.
	await page.keyboard.press('Shift+Tab');
	await page.keyboard.press('Enter');
	await expect(held).toHaveCount(0);
	await expect(said).toHaveText('“Intro” not sent.');
	// The focus went on to the template list, not lost with the line.
	expect(await page.evaluate(() => !!document.activeElement?.closest('[data-testid="wa-templates"]'))).toBe(true);

	// Left alone with the focus where the hold put it, it goes after its 5 seconds, and the line
	// says "sent" once the page's send has answered (round 4, 3.5: it stopped at "Sending").
	await list.getByRole('button', { name: 'Send the Intro template' }).click();
	await expect(held).toBeVisible();
	await page.clock.runFor(6_000);
	await expect(held).toHaveCount(0, { timeout: 15_000 });
	await expect(said).toHaveText('“Intro” sent.');
	expect(await page.evaluate(() => !!document.activeElement?.closest('[data-testid="wa-templates"]'))).toBe(true);
});

test('Help says when a miss is a try (round 4, 3.9)', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/help/logging-a-call');
	await hydrated(page);
	await expect(page.getByTestId('help-logging')).toContainText(
		'No answer: on a new lead the try counts and the next try is set for you; on a lead someone has reached, the status stays and no try is counted.'
	);
});

test("Today at 1366: the reason under a name wraps to a second line before it is cut, one line on a short window (round 4, 3.7)", async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: istDay(0) } });
	expect(set.ok(), await set.text()).toBeTruthy();
	// "Today" alone is not said under Priority (29 Dec): the lead waits for something.
	const detail = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { updated_at: string };
	const patched = await page.request.patch(`/api/sales/people/${p.id}`, {
		data: { updated_at: detail.updated_at, follow_up_on: istDay(0), waiting_for: 'A reply to my email' }
	});
	expect(patched.ok(), await patched.text()).toBeTruthy();
	const row = page.locator('[data-testid="table-row"]', { has: page.locator(`a[href*="${p.id}"]`) });
	const reason = row.getByTestId('row-reason');
	const look = async () => {
		await expect(reason).toBeVisible();
		const style = await reason.evaluate((el) => {
			const s = getComputedStyle(el);
			return { clamp: s.getPropertyValue('-webkit-line-clamp'), space: s.whiteSpace };
		});
		const box = (await row.boundingBox())!;
		const line = (await reason.boundingBox())!;
		// The reason stays inside its row.
		expect(line.y + line.height).toBeLessThanOrEqual(box.y + box.height + 0.5);
		return { ...style, height: box.height };
	};
	// A tall window (900 px): two lines in one 56 px row.
	await page.setViewportSize({ width: 1366, height: 900 });
	await page.goto('/sales/today');
	await hydrated(page);
	const tall = await look();
	expect({ clamp: tall.clamp, space: tall.space }).toEqual({ clamp: '2', space: 'normal' });
	expect(tall.height).toBeLessThanOrEqual(56.5);
	// A short window (1366×768, compact mode, 29 Dec): one line in a 44 px row, the rest cut.
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.reload();
	await hydrated(page);
	const short = await look();
	expect({ clamp: short.clamp, space: short.space }).toEqual({ clamp: '1', space: 'normal' });
	expect(short.height).toBeLessThanOrEqual(44.5);
});

test('on a closed lead a miss counts no try, and Call back on… says it reopens the lead (round 5, 8.2)', async ({ page }) => {
	const p = mine()[1];
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'LO' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	// The page's clock at noon in India today (tc #15): "Tomorrow" is istDay(1) even when the run
	// is near midnight.
	await page.clock.install({ time: new Date(`${istDay(0)}T12:00:00+05:30`) });
	await page.setViewportSize({ width: 1366, height: 768 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	const card = form(page);
	await card.getByTestId('toggle-no-answer').click();
	await expect(card.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'closed-stays');
	await expect(card.getByRole('heading', { level: 2 }).first()).toHaveAttribute('data-attempt', '');
	await card.getByTestId('call-back-on').click();
	await card.getByTestId('callback').getByTestId('chip-Tomorrow').click();
	// The server reopens a closed lead as Call back on that day (its rule, kept): the line says so,
	// not "Stays at Left org".
	await expect(card.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'closed-to-cb');
	await card.getByTestId('wrapup-save').click();
	await expect(card).toHaveCount(0);
	const after = await lead(page, p.id);
	expect([after.status, after.follow_up_on, after.tries]).toEqual(['CB', istDay(1), 0]);
});

/** The rep's calendar connected, and every booking Google would make played here: the bodies sent. */
async function fakeBookings(page: Page) {
	await page.route('**/api/sales/google', (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ state: 'connected', email: 'rep@example.test' }) }));
	const sent: Record<string, unknown>[] = [];
	await page.route('**/api/sales/meetings', (r) => {
		if (r.request().method() !== 'POST') return r.continue();
		const body = r.request().postDataJSON() as { at: string; minutes: number };
		sent.push(body);
		return r.fulfill({
			status: 201,
			contentType: 'application/json',
			body: JSON.stringify({
				id: '00000000-0000-4000-8000-000000000002',
				at: body.at,
				minutes: body.minutes,
				state: 'booked',
				confirmed_at: new Date().toISOString(),
				meet_url: 'https://meet.example.test/xyz',
				copy_text: 'Meeting with the studio',
				guests: [{ name: 'The client', email: 'client@example.test', role: 'client' }],
				attendees: ['client@example.test']
			})
		});
	});
	return sent;
}

/** The lead at Meeting scheduled for 15:00 India time in three days, with remarks kept for the studio. */
async function meetingLead(page: Page, id: string, zone: string) {
	const before = await lead(page, id);
	const mail = await page.request.patch(`/api/sales/people/${id}`, { data: { updated_at: before.updated_at, email: 'client@example.test', time_zone: zone } });
	expect(mail.ok(), await mail.text()).toBeTruthy();
	const at = new Date(`${istDay(3)}T15:00:00+05:30`).toISOString();
	const set = await page.request.post(`/api/sales/people/${id}/status`, { data: { code: 'MS', meeting_at: at, meeting_remarks: 'internal only' } });
	expect(set.ok(), await set.text()).toBeTruthy();
}

async function openBook(page: Page) {
	await page.getByTestId('person-more').first().click();
	await page.getByRole('menuitem', { name: 'Book meeting' }).click();
	const book = page.getByRole('dialog', { name: 'Book a meeting' });
	await expect(book).toBeVisible();
	await expect(book.getByTestId('meeting-book')).not.toHaveAttribute('aria-disabled', 'true');
	return book;
}

test("Book meeting never sends the lead's stored remarks; what is typed for the invitation goes (round 5, 8.3)", async ({ page }) => {
	const p = mine()[4];
	await signInAs(page, f.rep_a.email);
	await meetingLead(page, p.id, 'Asia/Kolkata');
	const sent = await fakeBookings(page);
	await openLead(page, p.id);

	// The stored "internal only" never fills the invitation's box, and nothing is sent for it.
	let book = await openBook(page);
	await expect(book.getByTestId('meeting-note')).toHaveValue('');
	await book.getByTestId('meeting-book').click();
	let done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done).toBeVisible();
	expect(sent).toHaveLength(1);
	expect(sent[0]).not.toHaveProperty('remarks');
	await done.getByRole('button', { name: 'Close' }).click();
	await expect(done).toHaveCount(0);

	// Typed for the invitation, it goes.
	book = await openBook(page);
	await book.getByTestId('meeting-note').fill('Agenda');
	await book.getByTestId('meeting-book').click();
	done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done).toBeVisible();
	expect(sent).toHaveLength(2);
	expect(sent[1]).toMatchObject({ remarks: 'Agenda' });
});

test('a night hour for the lead asks once more before Book (round 5, 8.13)', async ({ page }) => {
	const p = mine()[5];
	await signInAs(page, f.rep_a.email);
	// 15:00 in India is 01:30 or 02:30 at night in Los Angeles, whatever the day.
	await meetingLead(page, p.id, 'America/Los_Angeles');
	const sent = await fakeBookings(page);
	await openLead(page, p.id);
	const book = await openBook(page);
	await book.getByTestId('meeting-book').click();
	await expect(book.getByTestId('meeting-odd-hour')).toHaveText(/^\d{1,2}:30 am for the lead\b.*: is that right\?$/);
	await expect(book.getByTestId('meeting-book')).toHaveText('Book anyway');
	expect(sent).toHaveLength(0);
	await book.getByRole('button', { name: 'Cancel' }).click();
	await expect(book).toHaveCount(0);
	expect(sent).toHaveLength(0);
});

test('a closed lead nobody reached reopens at No response with the day, and no attempt is named (round 6, 8.4)', async ({ page }) => {
	const p = mine()[2];
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'NC' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.clock.install({ time: new Date(`${istDay(0)}T12:00:00+05:30`) });
	await page.setViewportSize({ width: 1366, height: 768 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	const card = form(page);
	await card.getByTestId('toggle-no-answer').click();
	await expect(card.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'closed-stays');
	await expect(card.getByRole('heading', { level: 2 }).first()).toHaveAttribute('data-attempt', '');
	await card.getByTestId('call-back-on').click();
	await card.getByTestId('callback').getByTestId('chip-Tomorrow').click();
	// Area 1's 1.1 (B9 for a lead nobody reached): No response with the day, not Call back. The
	// server's half is tested in the API's own tests.
	await expect(card.getByTestId('no-answer-line')).toHaveAttribute('data-line', 'closed-to-nr');
	await expect(card.getByTestId('no-answer-line')).toContainText('No response');
	// "Didn't call" sits beside Save, not alone under the three other ways on (8.5).
	const save = (await card.getByTestId('wrapup-save').boundingBox())!;
	const didnt = (await card.getByTestId('didnt-call').boundingBox())!;
	expect(Math.abs(save.y + save.height / 2 - (didnt.y + didnt.height / 2))).toBeLessThan(2);
	// "Call back on…" is one run of words: no flex gaps inside it (8.5).
	await expect(card.getByTestId('call-back-on')).toHaveText('Call back on…');
});

test('a second miss in the same half-day names no attempt; the first names attempt 1 (round 6, 8.4)', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.setViewportSize({ width: 1366, height: 768 });
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	const card = form(page);
	await card.getByTestId('toggle-no-answer').click();
	await expect(card.getByRole('heading', { level: 2 }).first()).toHaveAttribute('data-attempt', '1');
	await expect(card.getByRole('heading', { level: 2 }).first()).toContainText('attempt 1');
	await card.getByTestId('wrapup-save').click();
	await expect(card).toHaveCount(0);
	const saved = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { tries: number; last_call: { at: string } | null };
	expect(saved.tries).toBe(1);
	// Round 7, 1.9 (tc #9): the page's clock is the saved miss's own instant, so the second look is
	// in the same morning or afternoon whenever the run is (it failed near 13:00 and midnight).
	expect(saved.last_call, 'the miss is the last call').not.toBeNull();
	await page.clock.install({ time: new Date(saved.last_call!.at) });
	// Rung again at once: the miss would not count (D11), so the heading names no attempt 2.
	await openLead(page, p.id);
	await page.getByTestId('call-main').click();
	await form(page).getByTestId('toggle-no-answer').click();
	await expect(form(page).getByTestId('no-answer-line')).toHaveAttribute('data-line', 'untouched-retry');
	await expect(form(page).getByRole('heading', { level: 2 }).first()).toHaveAttribute('data-attempt', '');
});
