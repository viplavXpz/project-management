/**
 * The client's email (owner's decisions, 23 Dec 2026): Mail brochure and Meeting scheduled need
 * one, so the outcome form asks for it and saves it with the outcome; and the pill that follows
 * the rep, with the list of their leads that still need one (add it, "won't share").
 */
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

// The reps' browsers are on India's clock, as their day is: on a UTC browser after 18:30 UTC the
// browser's day and the rep's differ until the rep's zone is read.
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

/** Calls back and a discovery call done, with no email, for each of `leads`. */
async function needingEmail(page: Page, leads: { id: string }[]) {
	for (const p of leads) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'DC' } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
}

/** The summaries on a lead's history. */
async function summaries(page: Page, id: string): Promise<string[]> {
	return ((await (await page.request.get(`/api/sales/people/${id}/timeline`)).json()) as { items: { summary: string }[] }).items.map((i) => i.summary);
}

const WONT = "Client won't share an email";

test('the leads that need an email: a pill that opens the list, add one, "won\'t share" with Undo @integration', async ({ page }) => {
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
	await page.clock.install();
	await page.goto('/sales/people');
	await hydrated(page);
	// Nothing floats: the sidebar has the pill, and no list until it is pressed.
	const pill = page.getByTestId('needs-email-pill');
	await expect(pill).toHaveAccessibleName('3 need an email');
	await expect(page.locator('aside[data-sidebar]').getByTestId('needs-email-pill')).toHaveCount(1);
	await expect(page.getByTestId('needs-email-row')).toHaveCount(0);
	await pill.click();
	// Named by its heading, which counts down as leads leave it.
	await expect(page.getByRole('dialog', { name: '3 leads need an email' })).toBeVisible();
	const sheet = page.getByRole('dialog');
	const rows = sheet.getByTestId('needs-email-row');
	await expect(rows).toHaveCount(3);
	await expect(sheet.getByRole('link', { name: a.name })).toHaveAttribute('href', `/sales/people/${a.id}`);

	// An email added from the list: the lead leaves it.
	const rowA = sheet.locator(`[data-person="${a.id}"]`);
	await rowA.getByLabel(`Email for ${a.name}`).fill('nope');
	await rowA.getByTestId('needs-email-save').click();
	await expect(rowA.getByRole('alert')).toHaveText('Type a full email address, like name@company.com.');
	await rowA.getByLabel(`Email for ${a.name}`).fill('first@example.test');
	await rowA.getByLabel(`Email for ${a.name}`).press('Enter');
	await expect(rows).toHaveCount(2);
	// The focus goes on to the next lead's email box.
	await expect(sheet.getByLabel(`Email for ${b.name}`)).toBeFocused();
	await expect(page.getByRole('dialog', { name: '2 leads need an email' })).toBeVisible();
	expect((await person(page, a.id)).email).toBe('first@example.test');

	// "Won't share": the row says Noted, with its own Undo. Undo puts it back and sends nothing.
	const rowB = sheet.locator(`[data-person="${b.id}"]`);
	await rowB.getByTestId('needs-email-wont-share').click();
	await expect(rowB.getByTestId('needs-email-noted')).toHaveText(new RegExp(`Noted: ${b.name} won't share an email`));
	await expect(rowB.getByTestId('needs-email-noted-undo')).toBeFocused();
	await expect(sheet.getByTestId('needs-email-said')).toHaveText(`Noted: ${b.name} won't share an email. Undo is beside it.`);
	await expect(page.getByTestId('toast').filter({ hasText: `Noted: ${b.name}` })).toHaveCount(0);
	await rowB.getByTestId('needs-email-noted-undo').click();
	await expect(rowB.getByTestId('needs-email-input')).toBeFocused();
	expect(await summaries(page, b.id)).not.toContain(WONT);

	// Again. The focus on its Undo holds the clock, well past 8 seconds.
	await rowB.getByTestId('needs-email-wont-share').click();
	await expect(rowB.getByTestId('needs-email-noted-undo')).toBeFocused();
	await page.clock.runFor(30_000);
	expect(await summaries(page, b.id)).not.toContain(WONT);
	// The focus moves on: the rest of its time runs out, the row goes, and the history says so.
	await sheet.getByLabel(`Email for ${c.name}`).focus();
	await page.clock.runFor(10_000);
	await expect.poll(() => summaries(page, b.id), { timeout: 10_000 }).toContain(WONT);
	await expect(rowB).toHaveCount(0);

	// Close, and the focus goes back to the pill.
	await sheet.getByTestId('needs-email-close').click();
	await expect(sheet).toHaveCount(0);
	await expect(pill).toBeFocused();
	await expect(pill).toHaveAccessibleName('1 needs an email');
	// On Today the header has the pill, and the sidebar does not.
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('needs-email-pill')).toHaveCount(1);
	await expect(page.locator('aside[data-sidebar]').getByTestId('needs-email-pill')).toHaveCount(0);
	await expect(page.getByTestId('needs-email-pill')).toHaveText(/1 needs an email/);
});

test('a "won\'t share" still waits when the list is closed, and goes at once on a reload @integration', async ({ page }) => {
	const [b, c] = mine();
	await signInAs(page, f.rep_a.email);
	await needingEmail(page, [b, c]);
	await page.clock.install();
	await page.goto('/sales/people');
	await hydrated(page);
	const pill = page.getByTestId('needs-email-pill');
	const sheet = page.getByRole('dialog');
	await pill.click();
	await sheet.locator(`[data-person="${b.id}"]`).getByTestId('needs-email-wont-share').click();
	await sheet.getByTestId('needs-email-close').click();
	// Noted is not counted, and not yet sent.
	await expect(pill).toHaveAccessibleName('1 needs an email');
	await page.clock.runFor(4_000);
	expect(await summaries(page, b.id)).not.toContain(WONT);
	await page.clock.runFor(6_000);
	await expect.poll(() => summaries(page, b.id), { timeout: 10_000 }).toContain(WONT);

	// A reload within a second sends a held one at once (the keepalive path, tc #15).
	await pill.click();
	await sheet.locator(`[data-person="${c.id}"]`).getByTestId('needs-email-wont-share').click();
	await expect(sheet.getByTestId('needs-email-noted')).toHaveCount(1);
	await page.reload();
	await hydrated(page);
	await expect.poll(() => summaries(page, c.id), { timeout: 10_000 }).toContain(WONT);
});

test('on a phone: the Today header has the pill, elsewhere it is at the foot, clear of the list @integration', async ({ page }) => {
	const [p, q] = mine();
	await signInAs(page, f.rep_a.email);
	await needingEmail(page, [p, q]);
	await page.setViewportSize({ width: 375, height: 812 });
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('needs-email-pill')).toHaveCount(1);
	await expect(page.getByTestId('needs-email')).toHaveCount(0);

	await page.goto('/sales/people');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await expect(card).toBeVisible();
	await expect(page.getByTestId('bottom-bar')).toBeVisible();
	const pill = card.getByTestId('needs-email-pill');
	// The page keeps the pill's room: its last row scrolls clear of it.
	const last = page.getByTestId('phone-rows').locator('li').last();
	await last.evaluate((el) => {
		for (let n: Element | null = el; n; n = n.parentElement) n.scrollTop = n.scrollHeight;
		document.scrollingElement?.scrollTo(0, document.scrollingElement.scrollHeight);
	});
	await expect
		.poll(async () => {
			const r = (await last.boundingBox())!;
			const now = (await pill.boundingBox())!;
			return r.y + r.height <= now.y + 1;
		}, { message: 'the last row is above the pill' })
		.toBe(true);

	// The list is a real modal sheet (UX round 2, no. 2): the kit's dialog, inside the screen, over
	// the bottom bar; Escape closes it and the focus goes back to the pill.
	await pill.click();
	await expect(page.getByRole('dialog', { name: '2 leads need an email' })).toBeVisible();
	const sheet = page.getByRole('dialog');
	await expect(sheet.getByTestId('needs-email-row')).toHaveCount(2);
	const box = (await sheet.boundingBox())!;
	expect(box.x).toBeGreaterThanOrEqual(0);
	expect(box.x + box.width).toBeLessThanOrEqual(375);
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(pill).toBeFocused();

	// A toast never lies over the sheet's next Save (test coverage round 2, no. 16): with the sheet
	// open it goes to the top of the screen.
	await pill.click();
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
	expect(await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth)).toBe(false);
});
