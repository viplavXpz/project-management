/**
 * The client's email (owner's decisions, 23 Dec 2026): Mail brochure and Meeting scheduled need
 * one, so the outcome form asks for it and saves it with the outcome; and the card that follows
 * the rep with their leads that still need one (add it, "won't share", fold it away).
 */
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

// The reps' browsers are on India's clock, as their day is: on a UTC browser after 18:30 UTC the
// browser's day and the rep's differ until the rep's zone is read, and the card's choice, kept
// by day, was read on the wrong one.
test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });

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
	await expect(form.getByText("Client's email, needed for Mail brochure")).toBeVisible();
	await form.getByTestId('chip-Tomorrow').click();
	await expect(save).toHaveAttribute('aria-disabled', 'true');
	await expect(form.locator('#wrapup-why')).toHaveText("Type the client's email first.");
	await box.fill('client@');
	await expect(form.locator('#wrapup-why')).toHaveText('Type a full email address, like name@company.com.');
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
	// The region is named by its heading, which counts down as leads leave it.
	await expect(page.getByRole('region', { name: '3 leads need an email' })).toBeVisible();
	const card = page.getByTestId('needs-email');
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
	// The focus goes on to the next lead's email box.
	await expect(card.getByLabel(`Email for ${b.name}`)).toBeFocused();
	await expect(page.getByRole('region', { name: '2 leads need an email' })).toBeVisible();
	expect((await person(page, a.id)).email).toBe('first@example.test');

	// "Won't share": the lead leaves it, and its history says so.
	const rowB = card.locator(`[data-person="${b.id}"]`);
	await rowB.getByTestId('needs-email-wont-share').click();
	await expect(rows).toHaveCount(1);
	const tl = (await (await page.request.get(`/api/sales/people/${b.id}/timeline`)).json()) as { items: { summary: string }[] };
	expect(tl.items.map((i) => i.summary)).toContain("Client won't share an email");

	// "Won't share" moves the focus on the same way.
	await expect(card.getByLabel(`Email for ${c.name}`)).toBeFocused();

	// The next page shows the one line again: an open list stood over the lead page's work (UI
	// review, 23 Dec). A reload of the same page keeps it open.
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('needs-email-list')).toBeVisible();
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('needs-email-list')).toHaveCount(0);
	await expect(page.getByTestId('needs-email-show')).toHaveAttribute('aria-expanded', 'false');

	// Folded: a pill on this page only. The card "comes back on the next page or day".
	await page.getByTestId('needs-email-hide').click();
	await expect(page.getByTestId('needs-email-pill')).toHaveText(/1 needs an email/);
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('needs-email-pill')).toBeVisible();
	// A page change inside the app (the layout, and the card, stay mounted).
	await page.locator('a[href="/sales/people"]').first().click();
	await expect(page).toHaveURL(/\/sales\/people$/);
	await expect(page.getByRole('region', { name: '1 lead needs an email' })).toBeVisible();
	await expect(page.getByTestId('needs-email-pill')).toHaveCount(0);
	await expect(page.getByTestId('needs-email-show')).toBeVisible();
	// Back on the page it was folded on: the fold is gone too.
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('needs-email-show')).toBeVisible();
	await page.getByTestId('needs-email-hide').click();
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
	const [p, q] = mine();
	await signInAs(page, f.rep_a.email);
	for (const one of [p, q]) {
		const res = await page.request.post(`/api/sales/people/${one.id}/status`, { data: { code: 'DC' } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	await page.setViewportSize({ width: 375, height: 812 });
	await page.goto('/sales/today');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await expect(card).toBeVisible();
	// A phone starts with the pill (UI audit, 23 Dec: the one-line card lay over a row's Call).
	await card.getByTestId('needs-email-pill').click();
	await card.getByTestId('needs-email-show').click();
	await expect(card.getByTestId('needs-email-row')).toHaveCount(2);
	const box = (await card.boundingBox())!;
	expect(box.x).toBeGreaterThanOrEqual(0);
	expect(box.x + box.width).toBeLessThanOrEqual(375);
	await expect(page.getByTestId('bottom-bar')).toBeVisible();
	const bar = await page.getByTestId('bottom-bar').boundingBox();
	expect(bar, 'the phone has its bottom bar').not.toBeNull();
	expect(box.y + box.height).toBeLessThanOrEqual(bar!.y + 1);
	// The page keeps the card's room at its foot: the last row's Call scrolls clear of the card.
	// Rep A's other leads are still new leads on Today, each with its Call.
	const call = page.getByTestId('row-call').last();
	expect(await page.getByTestId('row-call').count()).toBeGreaterThan(0);
	await call.evaluate((el) => {
		// Scroll every scroller round the last row to its very end.
		for (let n: Element | null = el; n; n = n.parentElement) n.scrollTop = n.scrollHeight;
		document.scrollingElement?.scrollTo(0, document.scrollingElement.scrollHeight);
	});
	await expect
		.poll(async () => {
			const c = (await call.boundingBox())!;
			const now = (await card.boundingBox())!;
			return c.y + c.height <= now.y + 1;
		}, { message: "the last row's Call is above the card" })
		.toBe(true);
	// A toast keeps its one place on the bottom bar (UI audit, 23 Dec: lifted over the card it stood
	// mid-page, over the list's View and Filters).
	const first = card.getByTestId('needs-email-row').first();
	await first.getByTestId('needs-email-input').fill('phone@example.test');
	await first.getByTestId('needs-email-save').click();
	await expect(card.getByTestId('needs-email-row')).toHaveCount(1);
	const t = page.getByTestId('toast').first();
	await expect(t).toBeVisible();
	await expect
		.poll(async () => {
			const tb = (await t.boundingBox())!;
			return tb.y + tb.height <= bar!.y + 1 && tb.y + tb.height >= bar!.y - 80;
		}, { message: 'the toast stands on the bottom bar' })
		.toBe(true);
	const sideways = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
	expect(sideways).toBe(false);
});
