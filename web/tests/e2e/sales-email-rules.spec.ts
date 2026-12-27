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

	// "Won't share": the lead leaves it, with Undo on its toast (UI round 2, no. 10). Undo puts it
	// back and sends nothing.
	const rowB = card.locator(`[data-person="${b.id}"]`);
	const timeline = async () =>
		((await (await page.request.get(`/api/sales/people/${b.id}/timeline`)).json()) as { items: { summary: string }[] }).items.map((i) => i.summary);
	await rowB.getByTestId('needs-email-wont-share').click();
	await expect(rows).toHaveCount(1);
	// "Won't share" moves the focus on the same way.
	await expect(card.getByLabel(`Email for ${c.name}`)).toBeFocused();
	const noted = page.getByTestId('toast').filter({ hasText: `Noted: ${b.name} won't share an email` });
	// The toast steps aside of the open card (UI round 2, no. 10: it lay over its right edge).
	await expect
		.poll(async () => {
			const nb = (await noted.boundingBox())!;
			const cb = (await card.boundingBox())!;
			return nb.x >= cb.x + cb.width || nb.y + nb.height <= cb.y || nb.y >= cb.y + cb.height;
		}, { message: 'the toast is clear of the card' })
		.toBe(true);
	await noted.getByRole('button', { name: 'Undo' }).click();
	await expect(rows).toHaveCount(2);
	await expect(card.locator(`[data-person="${b.id}"]`)).toBeVisible();
	expect(await timeline()).not.toContain("Client won't share an email");
	// Again, left alone: it is sent once its Undo has gone, and the history says so.
	await rowB.getByTestId('needs-email-wont-share').click();
	await expect(rows).toHaveCount(1);
	await expect.poll(timeline, { timeout: 20_000 }).toContain("Client won't share an email");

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

/** The summaries on a lead's history. */
async function summaries(page: Page, id: string): Promise<string[]> {
	return ((await (await page.request.get(`/api/sales/people/${id}/timeline`)).json()) as { items: { summary: string }[] }).items.map((i) => i.summary);
}

const WONT = "Client won't share an email";

test('"won\'t share" goes when its toast goes: held while the focus is on it, sent at once on a reload @integration', async ({ page }) => {
	const [b, c] = mine();
	await signInAs(page, f.rep_a.email);
	for (const p of [b, c]) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'DC' } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	// The page's clock is the test's (tc #9, round 4: a fixed 9.5 s sleep proved little and cost
	// the time).
	await page.clock.install();
	await page.goto('/sales/people');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await card.getByTestId('needs-email-show').click();
	await card.locator(`[data-person="${b.id}"]`).getByTestId('needs-email-wont-share').click();
	const noted = page.getByTestId('toast').filter({ hasText: `Noted: ${b.name} won't share an email` });
	// The focus on its Undo stops its clock, and the send waits with it (round 3, ux #2: the send
	// had its own 8 s, so an Undo still on screen no longer worked). Well past 8 s.
	await noted.getByRole('button', { name: 'Undo' }).focus();
	await page.clock.runFor(30_000);
	await expect(noted).toBeVisible();
	expect(await summaries(page, b.id)).not.toContain(WONT);
	// The focus leaves: the clock runs on, the toast goes and the "won't share" with it.
	await card.getByLabel(`Email for ${c.name}`).focus();
	await page.clock.runFor(10_000);
	await expect(noted).toHaveCount(0);
	await expect.poll(() => summaries(page, b.id), { timeout: 10_000 }).toContain(WONT);

	// A reload within a second sends a held one at once (the keepalive path, tc #15).
	await card.locator(`[data-person="${c.id}"]`).getByTestId('needs-email-wont-share').click();
	await expect(page.getByTestId('toast').filter({ hasText: `Noted: ${c.name} won't share an email` })).toBeVisible();
	await page.reload();
	await hydrated(page);
	await expect.poll(() => summaries(page, c.id), { timeout: 10_000 }).toContain(WONT);
});

test('a "won\'t share" pushed out by other toasts still waits its 8 seconds (round 5, 8.13) @integration', async ({ page }) => {
	const [b, c, d] = mine();
	await signInAs(page, f.rep_a.email);
	for (const p of [b, c, d]) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'DC' } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	await page.clock.install();
	await page.goto('/sales/people');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await card.getByTestId('needs-email-show').click();
	await card.locator(`[data-person="${b.id}"]`).getByTestId('needs-email-wont-share').click();
	const noted = page.getByTestId('toast').filter({ hasText: `Noted: ${b.name} won't share an email` });
	await expect(noted).toBeVisible();
	// Two seconds on, two more toasts take the two places (round 4, ux #6: the Noted one went, and
	// the "won't share" went with it, 6 seconds early).
	await page.clock.runFor(2_000);
	for (const p of [c, d]) {
		const box = card.getByLabel(`Email for ${p.name}`);
		await box.fill(`${p.id.slice(0, 8)}@example.test`);
		await box.press('Enter');
		await expect(page.getByTestId('toast').filter({ hasText: `Email added for ${p.name}` })).toBeVisible();
	}
	await expect(noted).toHaveCount(0);
	// Six seconds after it was noted: still held.
	await page.clock.runFor(4_000);
	expect(await summaries(page, b.id)).not.toContain(WONT);
	// Its 8 seconds are up: sent, and the history says so.
	await page.clock.runFor(3_000);
	await expect.poll(() => summaries(page, b.id), { timeout: 10_000 }).toContain(WONT);
});

test('in the phone sheet "won\'t share" says Noted in its row, with an Undo that can be reached @integration', async ({ page }) => {
	const [p, q] = mine();
	await signInAs(page, f.rep_a.email);
	for (const one of [p, q]) {
		const res = await page.request.post(`/api/sales/people/${one.id}/status`, { data: { code: 'DC' } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	await page.setViewportSize({ width: 375, height: 812 });
	await page.clock.install();
	await page.goto('/sales/today');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await card.getByTestId('needs-email-pill').click();
	await card.getByTestId('needs-email-show').click();
	await expect(page.getByRole('dialog', { name: '2 leads need an email' })).toBeVisible();
	const sheet = page.getByRole('dialog');
	const row = sheet.locator(`[data-person="${p.id}"]`);
	await row.getByTestId('needs-email-wont-share').click();
	// In the row's own place, inside the sheet (round 3, ux #2: the toast outside a modal cannot
	// be reached), with the focus on its Undo and the sheet's own line saying so (round 4, ux #5).
	await expect(row.getByTestId('needs-email-noted')).toHaveText(new RegExp(`Noted: ${p.name} won't share an email`));
	await expect(row.getByTestId('needs-email-noted-undo')).toBeFocused();
	await expect(sheet.getByTestId('needs-email-said')).toHaveText(`Noted: ${p.name} won't share an email. Undo is beside it.`);
	// Said once, in the row: no toast repeats it with a second Undo (round 5, 8.8). (So no toast
	// can be pushed out from under the row's Undo either: its focus alone holds the clock, below.)
	await expect(page.getByTestId('toast').filter({ hasText: `Noted: ${p.name}` })).toHaveCount(0);
	await row.getByTestId('needs-email-noted-undo').click();
	await expect(row.getByTestId('needs-email-input')).toBeVisible();
	await expect(row.getByTestId('needs-email-input')).toBeFocused();
	await expect(page.getByTestId('toast').filter({ hasText: `Noted: ${p.name}` })).toHaveCount(0);
	expect(await summaries(page, p.id)).not.toContain(WONT);
	// Again. The focus on its Undo holds the clock, as the toast's does.
	await row.getByTestId('needs-email-wont-share').click();
	await expect(sheet.getByTestId('needs-email-noted')).toHaveCount(1);
	await expect(row.getByTestId('needs-email-noted-undo')).toBeFocused();
	await page.clock.runFor(30_000);
	expect(await summaries(page, p.id)).not.toContain(WONT);
	// The focus moves on: the rest of its time runs out, the row goes, and the history says so.
	await sheet.getByLabel(`Email for ${q.name}`).focus();
	await page.clock.runFor(10_000);
	await expect.poll(() => summaries(page, p.id), { timeout: 10_000 }).toContain(WONT);
	await expect(sheet.locator(`[data-person="${p.id}"]`)).toHaveCount(0);
	await expect(sheet.getByTestId('needs-email-row')).toHaveCount(1);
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
	await expect(page.getByTestId('bottom-bar')).toBeVisible();
	const bar = await page.getByTestId('bottom-bar').boundingBox();
	expect(bar, 'the phone has its bottom bar').not.toBeNull();
	// A phone starts with the pill (UI audit, 23 Dec: the one-line card lay over a row's Call), and
	// the page keeps the pill's room under its last row (UI round 2, no. 1): the last row's Call
	// scrolls clear of it. Rep A's other leads are still new leads on Today, each with its Call.
	const pill = card.getByTestId('needs-email-pill');
	await expect(pill).toBeVisible();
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
			const now = (await pill.boundingBox())!;
			return c.y + c.height <= now.y + 1;
		}, { message: "the last row's Call is above the pill" })
		.toBe(true);

	// The open list is a real modal sheet (UX round 2, no. 2): the kit's dialog, inside the screen,
	// over the bottom bar; Escape closes it and the focus goes back to Show.
	await pill.click();
	await card.getByTestId('needs-email-show').click();
	// Named by its heading, which counts down as leads leave it.
	await expect(page.getByRole('dialog', { name: '2 leads need an email' })).toBeVisible();
	const sheet = page.getByRole('dialog');
	await expect(sheet.getByTestId('needs-email-row')).toHaveCount(2);
	const box = (await sheet.boundingBox())!;
	expect(box.x).toBeGreaterThanOrEqual(0);
	expect(box.x + box.width).toBeLessThanOrEqual(375);
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(card.getByTestId('needs-email-show')).toBeFocused();

	// A toast never lies over the sheet's next Save (test coverage round 2, no. 16): with the sheet
	// open it goes to the top of the screen.
	await card.getByTestId('needs-email-show').click();
	const first = sheet.getByTestId('needs-email-row').first();
	await first.getByTestId('needs-email-input').fill('phone@example.test');
	await first.getByTestId('needs-email-save').click();
	await expect(sheet.getByTestId('needs-email-row')).toHaveCount(1);
	const t = page.getByTestId('toast').first();
	await expect(t).toBeVisible();
	const save = sheet.getByTestId('needs-email-save').first();
	await expect
		.poll(async () => {
			const tb = (await t.boundingBox())!;
			const sb = (await save.boundingBox())!;
			return tb.y + tb.height <= sb.y || tb.y >= sb.y + sb.height;
		}, { message: "the toast is clear of the row's Save" })
		.toBe(true);
	const sideways = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
	expect(sideways).toBe(false);

	// Closed again: a toast stands over the card, not on it (data-toast-above on a phone).
	await sheet.getByTestId('needs-email-close').click();
	await expect(sheet).toHaveCount(0);
	await page.evaluate(() => window.dispatchEvent(new Event('resize')));
	const c2 = (await card.boundingBox())!;
	const t2 = page.getByTestId('toast').first();
	await expect
		.poll(async () => {
			if (!(await t2.isVisible())) return true;
			const tb = (await t2.boundingBox())!;
			return tb.y + tb.height <= c2.y + 1;
		}, { message: 'the toast stands above the card' })
		.toBe(true);
});
