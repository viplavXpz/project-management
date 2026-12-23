/**
 * The client's email (owner's decisions, 23 Dec 2026): Mail brochure and Meeting scheduled need
 * one, so the outcome form asks for it and saves it with the outcome; and the card that follows
 * the rep with their leads that still need one (add it, "won't share", fold it away).
 */
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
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

function dayIn(zone: string, days = 0): string {
	const d = new Date(Date.now() + days * 86_400_000);
	return new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}

/** Rep A's leads in the fixture (none has an email). */
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

async function person(page: Page, id: string) {
	return (await (await page.request.get(`/api/sales/people/${id}`)).json()) as { status: string; email: string | null };
}

test('Mail brochure on a lead with no email asks for it, and one save keeps both', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	const save = form.getByTestId('wrapup-save');
	const box = form.getByTestId('outcome-email-input');

	// A call back needs no email: nothing extra shows.
	await form.getByTestId('status-CB').click();
	await expect(form.getByTestId('outcome-email')).toHaveCount(0);

	await pickOption(form.getByTestId('status-more'), 'Mail brochure');
	await expect(form.getByText("Client's email: needed for Mail brochure / Meeting scheduled")).toBeVisible();
	await form.getByTestId('chip-Tomorrow').click();
	await expect(save).toHaveAttribute('aria-disabled', 'true');
	await expect(form.locator('#wrapup-why')).toHaveText("Type the client's email first.");
	await box.fill('client@');
	await expect(form.locator('#wrapup-why')).toHaveText('Type a full email address, like name@company.com.');
	// Pressing the greyed Save says why, and saves nothing.
	await save.click();
	expect((await person(page, p.id)).status).toBe('UNKNOWN');

	await box.fill(' Client@Example.test ');
	await expect(save).not.toHaveAttribute('aria-disabled', 'true');
	await save.click();
	await expect(form).toHaveCount(0);
	const after = await person(page, p.id);
	expect([after.status, after.email]).toEqual(['MB', 'client@example.test']);

	// With the email on file, Meeting scheduled asks nothing more.
	await page.getByTestId('log-outcome').click();
	await form.getByTestId('status-MS').click();
	await expect(form.getByTestId('outcome-email')).toHaveCount(0);
});

test('the card of leads that need an email: add one, "won\'t share", fold it @integration', async ({ page }) => {
	const [a, b, c] = mine();
	await signInAs(page, f.rep_a.email);
	// Three open leads with no email: two call-backs and a discovery call done.
	for (const [p, body] of [
		[a, { code: 'CB', follow_up_on: dayIn('Asia/Kolkata', 2) }],
		[b, { code: 'CB', follow_up_on: dayIn('Asia/Kolkata', 3) }],
		[c, { code: 'DC' }]
	] as const) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: body });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	await page.goto('/sales/people');
	await hydrated(page);
	const card = page.getByRole('region', { name: '3 leads need an email' });
	await expect(card).toBeVisible();
	// One line until asked: no names on the page twice.
	await expect(card.getByTestId('needs-email-row')).toHaveCount(0);
	await card.getByTestId('needs-email-show').click();
	await expect(card.getByTestId('needs-email-show')).toHaveAttribute('aria-expanded', 'true');
	const rows = card.getByTestId('needs-email-row');
	await expect(rows).toHaveCount(3);
	await expect(card.getByRole('link', { name: a.name })).toHaveAttribute('href', `/sales/people/${a.id}`);

	// An email added from the card: the lead leaves it.
	const rowA = card.locator(`[data-person="${a.id}"]`);
	await rowA.getByLabel(`Email for ${a.name}`).fill('nope');
	await rowA.getByTestId('needs-email-save').click();
	await expect(rowA.getByRole('alert')).toHaveText('Type a full email address, like name@company.com.');
	await rowA.getByLabel(`Email for ${a.name}`).fill('first@example.test');
	await rowA.getByLabel(`Email for ${a.name}`).press('Enter');
	await expect(rows).toHaveCount(2);
	await expect(page.getByRole('region', { name: '2 leads need an email' })).toBeVisible();
	expect((await person(page, a.id)).email).toBe('first@example.test');

	// "Won't share": the lead leaves it, and its history says so.
	const rowB = card.locator(`[data-person="${b.id}"]`);
	await rowB.getByTestId('needs-email-wont-share').click();
	await expect(rows).toHaveCount(1);
	const tl = (await (await page.request.get(`/api/sales/people/${b.id}/timeline`)).json()) as { items: { summary: string }[] };
	expect(tl.items.map((i) => i.summary)).toContain("Client won't share an email");

	// Folded: a pill, kept on the next page in this session.
	const left = page.getByTestId('needs-email');
	await left.getByTestId('needs-email-hide').click();
	await expect(left.getByTestId('needs-email-pill')).toHaveText(/1 needs an email/);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('needs-email-pill')).toBeVisible();
	await page.getByTestId('needs-email-pill').click();
	await expect(page.getByRole('region', { name: '1 lead needs an email' })).toBeVisible();
	await expect(page.getByTestId('needs-email-show')).toBeFocused();

	// Out of the way while an outcome is being logged.
	await page.goto(`/sales/people/${c.id}`);
	await hydrated(page);
	await expect(page.getByTestId('needs-email')).toBeVisible();
	await page.getByTestId('log-outcome').click();
	await expect(page.getByTestId('needs-email')).toBeHidden();
});

test('the card fits a phone, over the bottom bar, with no sideways scroll @integration', async ({ page }) => {
	const p = mine()[0];
	await signInAs(page, f.rep_a.email);
	const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'DC' } });
	expect(res.ok(), await res.text()).toBeTruthy();
	await page.setViewportSize({ width: 375, height: 812 });
	await page.goto('/sales/today');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await expect(card).toBeVisible();
	await card.getByTestId('needs-email-show').click();
	await expect(card.getByTestId('needs-email-row')).toHaveCount(1);
	const box = (await card.boundingBox())!;
	expect(box.x).toBeGreaterThanOrEqual(0);
	expect(box.x + box.width).toBeLessThanOrEqual(375);
	const bar = await page.getByTestId('bottom-bar').boundingBox();
	if (bar) expect(box.y + box.height).toBeLessThanOrEqual(bar.y + 1);
	const sideways = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
	expect(sideways).toBe(false);
});
