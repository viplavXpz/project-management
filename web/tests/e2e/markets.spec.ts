/**
 * Markets: Indian and international sales kept apart (owner's plan of 22 Dec 2026), walked through
 * the screens. The API tests in `crates/api/tests/it/sales/markets.rs` check every rule; this walks
 * the main ones as the sales manager and the SDRs press them:
 *
 * - the sales manager makes Rina International (Settings › Sales team) and the Cold list
 *   International with its leads (Imports › lists); then each SDR's hand-out stays in their market;
 * - five tries with no answer and nobody else in India: the lead stays with Ravi, parked (COLD),
 *   never reshuffled to Rina;
 * - giving India leads to Rina in bulk asks first, with the server's question;
 * - a UK number on a lead page: Call with your phone, then Log the outcome;
 * - a lead whose own clock is outside 9:00-19:00: Today holds it back and Call asks first.
 *
 * Runs against the e2e stack (fakes only, `localOnly`). From web/:  npx playwright test markets
 */
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { call, hydrated, noDialler, person } from './sales-crawl-world';
import { signInAs as plainSignIn } from './review-helpers';
import { callingHours, localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 150_000 });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

/** Rina works International, from London (through the API, as the sales manager). */
async function rinaInternational(page: Page) {
	const r = await call(page, 'PUT', `/api/sales/reps/${f.rep_b.id}/day`, {
		day: { target: 50, working_days: [1, 2, 3, 4, 5, 6, 7], time_zone: 'Europe/London' },
		takes: {},
		away: [],
		market: 'international'
	});
	expect(r.status, r.text).toBe(200);
}

type TodayItem = { name: string; reason: string; calls_from?: string | null; person_id: string };
async function todayItems(page: Page): Promise<TodayItem[]> {
	const r = await call(page, 'GET', '/api/sales/today');
	const sections = (r.json?.sections ?? []) as { items: TodayItem[] }[];
	return sections.flatMap((s) => s.items);
}

const coldNames = () => new Set(f.people.filter((p) => p.list_id === f.lists.cold).map((p) => p.name));
const hotNames = () => new Set(f.people.filter((p) => p.list_id === f.lists.hot).map((p) => p.name));

test('the hand-out stays in the market after the sales manager sets an SDR and a list', async ({ page }) => {
	await signInAs(page, f.lead.email);
	// Settings › Sales team: Rina's day, Market International.
	await open(page, '/settings/sales/team');
	await page.getByTestId('team-settings').getByRole('button', { name: 'More for Rina Rep' }).click();
	await page.getByRole('menuitem', { name: 'Change their day…' }).click();
	const day = page.getByRole('dialog', { name: "Rina Rep's day" });
	await expect(day).toBeVisible();
	await day.getByRole('radio', { name: 'International', exact: true }).check();
	await day.getByTestId('rep-save').click();
	await expect(page.getByText(/Rina Rep's day saved/).first()).toBeVisible();
	await expect
		.poll(async () => {
			const reps = (await call(page, 'GET', '/api/sales/reps')).json?.reps as { user_id: string; market: string | null }[];
			return reps.find((r) => r.user_id === f.rep_b.id)?.market;
		})
		.toBe('international');

	// Imports › lists: the Cold list becomes International, its leads with it (ticked by default).
	await open(page, '/sales/imports');
	await page.getByRole('button', { name: 'More for Cold list' }).click();
	await page.getByRole('menuitem', { name: 'Change market…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Market of Cold list' });
	await expect(dialog).toBeVisible();
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	await expect(dialog.getByTestId('list-market-move')).toBeChecked();
	await expect(dialog).toContainText('Also move the');
	await dialog.getByTestId('list-market-save').click();
	await expect(page.getByText('Cold list is International now').first()).toBeVisible();

	// Each SDR asks for fresh leads (Today does it when opened): Rina gets only Cold list (now
	// International) leads, Ravi only Hot list (India) ones.
	for (const [who, own] of [
		[f.rep_b.email, coldNames()],
		[f.rep_a.email, hotNames()]
	] as const) {
		await plainSignIn(page, who);
		await call(page, 'POST', '/api/sales/today/top-up');
		await expect.poll(async () => (await todayItems(page)).length, { timeout: 30_000, message: who }).toBeGreaterThan(0);
		const names = (await todayItems(page)).map((i) => i.name);
		for (const n of names) expect(own.has(n), `${who} got ${n}`).toBe(true);
	}
});

test('a reshuffle never crosses to the other market: with nobody left in India the lead stays, COLD', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await plainSignIn(page, f.rep_a.email);
	for (let i = 0; i < 5; i++) {
		const r = await call(page, 'POST', `/api/sales/people/${lead.id}/wrap-up`, { source: 'phone', connected: false });
		expect(r.status, r.text).toBe(200);
	}
	await plainSignIn(page, f.lead.email);
	await expect.poll(async () => ((await call(page, 'GET', `/api/sales/people/${lead.id}`)).json?.parked as boolean) ?? false).toBe(true);
	// Give the reshuffle job time to run: it must leave the lead with Ravi.
	await page.waitForTimeout(3_000);
	expect((await person(page, lead.id)).owner_id).toBe(f.rep_a.id);
});

test('giving India leads to an International SDR in bulk asks first', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	await open(page, `/sales/people?owner_id=${f.rep_a.id}`);
	const names = page.locator('[data-col="name"][role="gridcell"] a');
	await expect(names.first()).toBeVisible();
	const ids = await names.evaluateAll((as) => as.slice(0, 2).map((a) => (a as HTMLAnchorElement).href.split('/').pop()!.split('?')[0]));
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await page.getByTestId('bulk-owner').click();
	await pickOption(page.getByLabel('New rep'), 'Rina Rep');
	await page.getByTestId('bulk-apply').click();
	const ask = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Change', exact: true }) });
	await expect(ask.getByTestId('other-market-question')).toHaveText('These 2 leads are India. Give them to Rina Rep (International)?');
	await ask.getByRole('button', { name: 'Change', exact: true }).click();
	await expect(ask).toHaveCount(0);
	for (const id of ids) await expect.poll(async () => (await person(page, id)).owner_id).toBe(f.rep_b.id);
});

test('a UK number: Call with your phone, then log the outcome', async ({ page }) => {
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	const added = await call(page, 'POST', `/api/sales/people/${lead.id}/phones`, { raw: '+44 7400 123456', is_main: true });
	expect(added.status, added.text).toBeLessThan(300);
	await open(page, `/sales/people/${lead.id}`);
	const panel = page.getByTestId('call-with-phone');
	await expect(panel).toBeVisible();
	await expect(panel).toContainText('Call with your phone');
	await expect(panel.getByTestId('call-with-phone-link')).toHaveAttribute('href', 'tel:+447400123456');
	await panel.getByTestId('call-with-phone-log').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
});

/** A zone where it is about 02:00 right now (so well outside 9:00-19:00 for the whole test):
 *  a whole-hour `Etc/GMT` zone, worked out from the clock when the test runs. */
function nightZone(): string {
	const utcHour = new Date().getUTCHours();
	// The offset that makes it 02:00 there, in the range zones have (UTC-12 to UTC+14).
	let offset = (((2 - utcHour) % 24) + 24) % 24;
	if (offset > 14) offset -= 24;
	// Etc/GMT signs are the other way round: Etc/GMT-5 is UTC+5.
	if (offset === 0) return 'Etc/GMT';
	return offset > 0 ? `Etc/GMT-${offset}` : `Etc/GMT+${-offset}`;
}

test('a lead outside calling hours is held back on Today, and Call asks first', async ({ page, request }) => {
	// The fixture switches calling hours off for every other test; this one is about them.
	await callingHours(request, true);
	await plainSignIn(page, f.rep_a.email);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	const before = await person(page, lead.id);
	const zone = nightZone();
	const patched = await call(page, 'PATCH', `/api/sales/people/${lead.id}`, { updated_at: before.updated_at, time_zone: zone });
	expect(patched.status, patched.text).toBe(200);

	const item = (await todayItems(page)).find((i) => i.person_id === lead.id);
	expect(item, `${lead.name} is on Today`).toBeTruthy();
	expect(item!.calls_from, zone).toBeTruthy();
	expect(item!.reason).toMatch(/calls from \d\d:\d\d( tomorrow)? your time/);

	await page.route('**/api/sales/today/top-up', (r) =>
		r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ queued: false }) })
	);
	await open(page, '/sales/today');
	await expect(page.locator(`[data-held="true"]`).filter({ hasText: lead.name }).first()).toBeVisible();

	await open(page, `/sales/people/${lead.id}`);
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('call-anyway')).toBeVisible();
	await expect(page.getByRole('dialog')).toContainText(`for ${lead.name}. Call anyway?`);
	await page.getByRole('button', { name: 'Not now' }).click();
	await expect(page.getByTestId('call-anyway')).toHaveCount(0);
});
