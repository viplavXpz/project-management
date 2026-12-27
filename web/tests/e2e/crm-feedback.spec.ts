/**
 * CRM feedback of 14 December (spec docs/superpowers/specs/2026-12-14-crm-feedback-design.md):
 * WhatsApp instead, Didn't call, the next action, edit and delete of your own entries, and the
 * one call card. A rep without browser calling: Call is "Call from my phone" (the `tel:` link is
 * stopped, the wrap-up opens as it would after the phone's dialler).
 */
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

function anitaOf(f: SalesFixture) {
	const p = f.people.find((x) => x.owner_id === f.rep_a.id);
	if (!p) throw new Error('rep A has people');
	return p;
}

/** Rep A on Anita's page, with "Call from my phone" ready to press. */
async function onLead(page: Page, f: SalesFixture) {
	const anita = anitaOf(f);
	await page.route('tel:*', (r) => r.abort());
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	return anita;
}

test('whatsapp instead saves the no-answer and shows the WhatsApp box in Activity, in view', async ({ page, request }) => {
	const f = await salesFixture(request);
	await onLead(page, f);
	let loads = 0;
	page.on('load', () => loads++);
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await expect(card).toBeVisible();
	await card.getByTestId('toggle-no-answer').click();
	await card.getByTestId('whatsapp-instead').click();
	const tab = page.getByTestId('wa-tab');
	await expect(tab).toBeVisible();
	await expect(tab).toBeInViewport();
	await expect(page.getByTestId('compose-whatsapp')).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByTestId('activity-composer')).toHaveAttribute('data-mode', 'whatsapp');
	// The box is drawn only while WhatsApp lets the rep write freely (the fixture's lead has not
	// written in, so only templates are offered): when it is there, it has the focus.
	if (await tab.locator('textarea').count()) await expect(tab.locator('textarea')).toBeFocused();
	expect(loads).toBe(0);
});

test("didn't call closes the form and logs nothing", async ({ page, request }) => {
	const f = await salesFixture(request);
	await onLead(page, f);
	const entries = page.locator('[data-testid="timeline"] > li');
	const before = await entries.count();
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await expect(card).toBeVisible();
	await card.getByTestId('didnt-call').click();
	await expect(card).toHaveCount(0);
	await expect(entries).toHaveCount(before);
	await expect(page.getByTestId('call-main')).not.toHaveAttribute('aria-disabled', 'true');
});

test('set next action on a lead and see it in Next step', async ({ page, request }) => {
	const f = await salesFixture(request);
	await onLead(page, f);
	await page.getByTestId('set-next-action-open').click();
	const dialog = page.getByTestId('set-next-action');
	await expect(dialog).toBeVisible();
	await pickDate(dialog.getByLabel('Next action day').first(), '2030-03-29');
	await dialog.getByTestId('next-do-email').click();
	await pickOption(dialog.getByTestId('waiting-for'), 'A reply to my email');
	await dialog.getByTestId('next-action-save').click();
	await expect(dialog).toHaveCount(0);
	await expect(page.getByTestId('next-step')).toContainText(/Email on .* · waiting for a reply to my email/);
});

test('a refused next action keeps what was typed', async ({ page, request }) => {
	// Review focus 5: the server says no, the dialog stays with the sentence and the words.
	const f = await salesFixture(request);
	await onLead(page, f);
	await page.route('**/api/sales/people/*', (route) =>
		route.request().method() === 'PATCH'
			? route.fulfill({ status: 422, contentType: 'application/json', body: JSON.stringify({ error: 'waiting_for_too_long', code: 'waiting_for_too_long' }) })
			: route.continue()
	);
	await page.getByTestId('set-next-action-open').click();
	const dialog = page.getByTestId('set-next-action');
	await pickDate(dialog.getByLabel('Next action day').first(), '2030-03-29');
	await pickOption(dialog.getByTestId('waiting-for'), 'Other…');
	const words = dialog.getByTestId('waiting-for-other');
	await expect(words).toHaveAttribute('maxlength', '200');
	await words.fill('PO from Ravi');
	await dialog.getByTestId('next-action-save').click();
	await expect(dialog).toContainText('Keep what we are waiting for under 200 characters.');
	await expect(words).toHaveValue('PO from Ravi');
});

test('an email action due today opens Activity on Email and never dials', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await page.route('tel:*', (r) => r.abort());
	await signInAs(page, f.rep_a.email);
	// Anita's next action: an email, due today.
	const detail = await (await page.request.get(`/api/sales/people/${anita.id}`)).json();
	const today = new Date().toLocaleDateString('en-CA', { timeZone: 'Asia/Kolkata' });
	const res = await page.request.patch(`/api/sales/people/${anita.id}`, {
		data: { updated_at: detail.updated_at, follow_up_on: today, follow_up_action: 'email', waiting_for: 'A reply to my email' }
	});
	expect(res.ok(), await res.text()).toBeTruthy();
	await page.goto('/sales/today');
	await hydrated(page);
	const button = page.getByRole('link', { name: `Email ${anita.name}` }).first();
	await expect(button).toBeVisible();
	await button.click();
	await hydrated(page);
	await expect(page.getByTestId('compose-email')).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByTestId('activity-composer')).toHaveAttribute('data-mode', 'email');
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	expect(page.url()).not.toContain('call=1');
});

test('edit and delete your own note', async ({ page, request }) => {
	const f = await salesFixture(request);
	await onLead(page, f);
	await page.getByTestId('note-text').fill('Called, busy');
	await page.getByTestId('note-add').click();
	const entry = page.getByTestId('timeline-entry').filter({ hasText: 'Called, busy' });
	await expect(entry).toBeVisible();
	await entry.getByTestId('entry-more').click();
	await entry.getByTestId('entry-edit').click();
	// While it is edited the words are in a box, not in the entry's text.
	await page.getByTestId('entry-edit-text').fill('Called, in a meeting');
	await page.getByTestId('entry-edit-save').click();
	const edited = page.getByTestId('timeline-entry').filter({ hasText: 'Called, in a meeting' });
	await expect(edited).toContainText('(edited)');
	await edited.getByTestId('entry-more').click();
	await edited.getByTestId('entry-delete').click();
	await expect(edited).toContainText('Delete this note?');
	await edited.getByTestId('entry-delete-yes').click();
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'Called, in a meeting' })).toHaveCount(0);
});

test('delete your latest outcome and the lead goes back', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = await onLead(page, f);
	// The brief's own facts (not its whole text: the person's local time ticks).
	const facts = async () => [await page.getByTestId('tries').textContent(), await page.getByTestId('last-call').textContent(), await page.getByTestId('next-step').textContent()];
	const before = await facts();
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await card.getByTestId('toggle-no-answer').click();
	// The save's own answer, not a quiet network (round 5, 8.1): live hints and the needs-email
	// card keep reading after a save, so "network idle" is not a sign that it is done.
	const saved = page.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith(`/api/sales/people/${anita.id}/wrap-up`));
	await card.getByTestId('wrapup-save').click();
	expect((await saved).ok()).toBeTruthy();
	await expect(card).toHaveCount(0);
	// Save and next may open another lead: back to Anita.
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	const outcome = page.getByTestId('timeline-entry').filter({ hasText: /No answer/ }).first();
	await outcome.getByTestId('entry-more').click();
	await outcome.getByTestId('entry-delete').click();
	await expect(outcome).toContainText('Delete this outcome? The lead goes back to how it was before it.');
	await outcome.getByTestId('entry-delete-yes').click();
	await expect(page.getByTestId('timeline-entry').filter({ hasText: /No answer/ })).toHaveCount(0);
	await expect.poll(facts).toEqual(before);
});

test('the call card stands above the list (at the top of Activity, or above the brief in one column); the note box folds away', async ({ page, request }) => {
	const f = await salesFixture(request);
	await onLead(page, f);
	await page.getByTestId('call-main').click();
	// At 1280 x 720 the lead is one column, so the card stands above the brief (round 7, 6.1);
	// beside the brief it is at the top of Activity. Either way it is above the list.
	const card = page.getByTestId('lead-page').getByTestId('outcome-form');
	await expect(card).toBeVisible();
	for (const id of ['toggle-connected', 'toggle-no-answer', 'didnt-call']) await expect(card.getByTestId(id)).toBeVisible();
	await card.getByTestId('toggle-no-answer').click();
	await expect(card.getByLabel('Note')).toBeVisible();
	await card.getByTestId('toggle-connected').click();
	await expect(card.getByLabel('Note')).toBeVisible();
	// The card is above the list. The note box folds away while it is open, so it never peeks out
	// under the card's foot (round 5, 8.9; the card has its own Note).
	const top = (await card.boundingBox())!.y;
	await expect(page.getByTestId('note-text')).toBeHidden();
	// Only the box folds: the Note · WhatsApp · Email switch stays (round 6, 4.5).
	for (const id of ['compose-note', 'compose-whatsapp', 'compose-email']) await expect(page.getByTestId(id)).toBeVisible();
	const list = page.getByTestId('timeline').or(page.getByTestId('timeline-empty'));
	expect(top).toBeLessThan((await list.first().boundingBox())!.y);
	await card.getByTestId('didnt-call').click();
	await expect(page.getByTestId('note-text')).toBeVisible();
});
