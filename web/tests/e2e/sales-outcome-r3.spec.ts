/**
 * Round 3 of the audit, area 1: the outcome form, the lead's brief and the WhatsApp template's
 * Undo, as a rep meets them.
 *
 * - B10 (owner, 25 Dec): the phone's outcome sheet opens with nothing ticked.
 * - B9: "Call back on…" after a miss on a lead nobody has reached keeps it at No response with
 *   that day.
 * - 1.8: the No answer form's words; the contact rules' button is named by what it shows.
 * - 1.9: one main action for Meeting scheduled ("Save and book"); 1.11: Remarks says the client
 *   reads it.
 * - 1.10: an outcome logged by hand says when the lead is back on the list.
 * - 1.12: the dialled number grouped; the three other ways on in one row on a phone.
 * - 1.7: the template's Undo keeps its time while the rep is on it, and the focus is not lost.
 *
 * Calls are "Call from my phone" (no dialler in a test browser); nothing leaves this machine.
 *
 * From web/:  npx playwright test sales-outcome-r3
 */
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { hydrated, incomingWhatsApp, istDay, noDialler, noTopUp } from './sales-crawl-world';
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
	};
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
	await expect(sheet.getByTestId('no-answer-line')).toHaveText('Set to No response. The try is counted and the next try is set for you.');
	// The three other ways on share one row (ui #74).
	const tops = await Promise.all(['call-again', 'whatsapp-instead', 'call-back-on'].map(async (id) => Math.round((await sheet.getByTestId(id).boundingBox())!.y)));
	expect(new Set(tops).size, `one row: ${tops}`).toBe(1);

	// B9: Call back on… a day: still No response, with the day; the try counts, no retry.
	await sheet.getByTestId('call-back-on').click();
	await sheet.getByTestId('callback').getByRole('button', { name: 'Tomorrow' }).click();
	await expect(sheet.getByTestId('no-answer-line')).toHaveText('Stays at No response. The try is counted, and the lead comes back on that day.');
	await sheet.getByTestId('wrapup-save').click();
	await expect(sheet).toHaveCount(0);
	const after = await lead(page, p.id);
	expect([after.status, after.follow_up_on, after.tries]).toEqual(['NR', istDay(1), 1]);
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
	await expect(form(page).getByTestId('no-answer-line')).toHaveText('The status stays as it is. No try is counted.');
	await form(page).getByTestId('call-back-on').click();
	await form(page).getByTestId('callback').getByRole('button', { name: 'Tomorrow' }).click();
	await expect(form(page).getByTestId('no-answer-line')).toHaveText('Set to Call back on that day. No try is counted.');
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
	await expect(card.getByLabel("Remarks · goes on the client's invitation")).toBeVisible();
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
	// Saved without a booking when the rep says so.
	await card.getByTestId('save-unbooked').click();
	await expect(card).toHaveCount(0);
	expect((await lead(page, p.id)).status).toBe('MS');
});

test("the contact rules' button is named by what it shows", async ({ page }) => {
	const p = mine()[4];
	await signInAs(page, f.rep_a.email);
	await openLead(page, p.id);
	// The fixture lead has no email: the button shows "No email yet", and says it (ux #8).
	const rules = page.getByTestId('contact-rules').first();
	await expect(rules).toContainText('No email yet');
	await expect(rules).toHaveAccessibleName('Call, WhatsApp, No email yet. Change the contact rules');
});

test("a WhatsApp template's Undo keeps its time while the rep is on it, and the focus is not lost", async ({ page }) => {
	const p = mine()[5];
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
	await page.waitForTimeout(6_500);
	await expect(held).toBeVisible();
	// Undo still works then.
	await page.keyboard.press('Shift+Tab');
	await page.keyboard.press('Enter');
	await expect(held).toHaveCount(0);
	await expect(said).toHaveText('“Intro” not sent.');
	// The focus went on to the template list, not lost with the line.
	expect(await page.evaluate(() => !!document.activeElement?.closest('[data-testid="wa-templates"]'))).toBe(true);

	// Left alone with the focus where the hold put it, it goes after its 5 seconds, and the line
	// says "Sending", never "sent" before the send.
	await list.getByRole('button', { name: 'Send the Intro template' }).click();
	await expect(held).toHaveCount(0, { timeout: 15_000 });
	await expect(said).toHaveText('Sending “Intro”…');
	expect(await page.evaluate(() => !!document.activeElement?.closest('[data-testid="wa-templates"]'))).toBe(true);
});

test('an answered outcome logged by hand, the same status with a new date, answers the waiting reply (B11)', async ({ page, request }) => {
	const p = mine()[6];
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'MB', follow_up_on: istDay(2), email: 'client@example.test' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await incomingWhatsApp(request, p.phone, 'Got the brochure, call me Friday.');
	const waiting = async () => ((await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { replied_at: string | null }).replied_at;
	await expect.poll(waiting).not.toBeNull();
	await openLead(page, p.id);
	await page.getByTestId('log-outcome').click();
	await pickOption(form(page).getByTestId('status-more'), 'Mail brochure');
	await form(page).getByTestId('chip-3 days').click();
	await form(page).getByTestId('wrapup-save').click();
	await expect(form(page)).toHaveCount(0);
	await expect.poll(waiting).toBeNull();
});
