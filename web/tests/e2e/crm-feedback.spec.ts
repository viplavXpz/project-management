/**
 * CRM feedback of 14 December (spec docs/superpowers/specs/2026-12-14-crm-feedback-design.md):
 * WhatsApp instead, Didn't call, the next action, edit and delete of your own entries, and the
 * one call card. A rep without browser calling: Call is "Call from my phone" (the `tel:` link is
 * stopped, the wrap-up opens as it would after the phone's dialler).
 */
import { expect, test, type Page } from '@playwright/test';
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

test('whatsapp instead saves the no-answer and shows the WhatsApp tab in view', async ({ page, request }) => {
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
	await expect(page.getByRole('tab', { name: 'WhatsApp' })).toHaveAttribute('aria-selected', 'true');
	await expect(tab.locator('textarea')).toBeFocused();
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
	await dialog.getByRole('button', { name: /Pick a date|Next action day/ }).first().click();
	await page.getByRole('gridcell').filter({ hasText: /^\d+$/ }).last().click();
	await dialog.getByTestId('next-do-email').click();
	await dialog.getByTestId('waiting-for').click();
	await page.getByRole('option', { name: 'A reply to my email' }).click();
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
	await dialog.getByRole('button', { name: /Pick a date|Next action day/ }).first().click();
	await page.getByRole('gridcell').filter({ hasText: /^\d+$/ }).last().click();
	await dialog.getByTestId('waiting-for').click();
	await page.getByRole('option', { name: 'Other…' }).click();
	const words = dialog.getByTestId('waiting-for-other');
	await expect(words).toHaveAttribute('maxlength', '200');
	await words.fill('PO from Ravi');
	await dialog.getByTestId('next-action-save').click();
	await expect(dialog).toContainText('Keep what we are waiting for under 200 characters.');
	await expect(words).toHaveValue('PO from Ravi');
});

test('an email action due today opens on the Email tab and never dials', async ({ page, request }) => {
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
	await expect(page.getByRole('tab', { name: 'Email' })).toHaveAttribute('aria-selected', 'true');
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	expect(page.url()).not.toContain('call=1');
});
