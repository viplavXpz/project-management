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
