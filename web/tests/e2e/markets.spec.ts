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
 * - a lead whose own clock is outside 9:00-19:00: Today holds it back and every way of calling
 *   asks first (the row's Call on Today, also at 390 px, Call, Alt+C, the number's menu, the
 *   "Call with your phone" panel); "Not now" calls nobody;
 * - the lead's and the list's "Change market…", Cancel and the "Also move" box included;
 * - Move to an SDR of the other market: "Give it anyway"; the Owner cell asks once and Cancel is
 *   quiet;
 * - Numbers by SDR in a section per market, the team report's text, and the Team board's groups.
 *
 * Runs against the e2e stack (fakes only, `localOnly`). From web/:  npx playwright test markets
 */
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { call, catchCopies, hydrated, noDialler, person } from './sales-crawl-world';
import { callingHoursOn, nightZone, setLeadZone } from './markets-helpers';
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

/**
 * The signed-in SDR's fifth unanswered try on `lead`, which parks it (the retry limit, 5). The
 * owner's rule of 23 Dec counts at most one try per lead per half-day, so the test route sets 4
 * tries (and no last try) and this makes the fifth miss itself.
 */
async function lastMiss(page: Page, request: APIRequestContext, lead: { id: string; phone: string }) {
	const set = await request.post(`${API}/api/dev/sales/tries`, { data: { person_id: lead.id, tries: 4 } });
	expect(set.ok(), await set.text()).toBeTruthy();
	const r = await call(page, 'POST', `/api/sales/people/${lead.id}/wrap-up`, { source: 'phone', connected: false, number_e164: lead.phone });
	expect(r.status, r.text).toBe(200);
}

type TodayItem = { name: string; reason: string; calls_from?: string | null; person_id: string };
async function todayItems(page: Page): Promise<TodayItem[]> {
	const r = await call(page, 'GET', '/api/sales/today');
	const sections = (r.json?.sections ?? []) as { items: TodayItem[] }[];
	return sections.flatMap((s) => s.items);
}

type OwnLead = { id: string; name: string; market?: string | null };
/** The signed-in SDR's own leads (an SDR sees only theirs), with their market. */
async function ownLeads(page: Page): Promise<OwnLead[]> {
	const r = await call(page, 'GET', '/api/sales/people?limit=100');
	expect(r.status, r.text).toBe(200);
	return (r.json?.items ?? []) as OwnLead[];
}

/**
 * Let the page finish what the last click set off. Svelte runs its effects before the next frame,
 * so two frames later a second question the click caused would be on screen. It waits for the
 * page, not for a guessed time (round 6, 9.4).
 */
async function settled(page: Page) {
	await page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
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

	// Both SDRs work every day of the week, so the top-up below also runs on a weekend.
	await rinaInternational(page);
	const ravi = await call(page, 'PUT', `/api/sales/reps/${f.rep_a.id}/day`, {
		day: { target: 50, working_days: [1, 2, 3, 4, 5, 6, 7], time_zone: 'Asia/Kolkata' },
		takes: {},
		away: [],
		market: 'india'
	});
	expect(ravi.status, ravi.text).toBe(200);

	// Each SDR asks for fresh leads (Today does it when opened): Rina gets only Cold list (now
	// International) leads, Ravi only Hot list (India) ones. Round 5 (9.10): the leads handed out
	// are counted before and after, and each one is checked for the SDR's market, not only what
	// Today shows. Handed out = one of the fixture's unassigned leads that the SDR now owns.
	const unassigned = new Set(f.people.filter((p) => !p.owner_id).map((p) => p.id));
	for (const [who, market, own] of [
		[f.rep_b.email, 'international', coldNames()],
		[f.rep_a.email, 'india', hotNames()]
	] as const) {
		await plainSignIn(page, who);
		const handedOut = async () => (await ownLeads(page)).filter((l) => unassigned.has(l.id));
		const before = new Set((await handedOut()).map((l) => l.id));
		await call(page, 'POST', '/api/sales/today/top-up');
		await expect
			.poll(async () => (await handedOut()).length, { timeout: 30_000, message: `${who}: leads handed out after the top-up` })
			.toBeGreaterThan(0);
		const after = await handedOut();
		expect(after.length, `${who} got leads`).toBeGreaterThan(0);
		for (const id of before) expect(after.some((l) => l.id === id), `${who} kept ${id}`).toBe(true);
		for (const l of after) expect(l.market, `${who} got ${l.name} (${l.market})`).toBe(market);
		const names = (await todayItems(page)).map((i) => i.name);
		for (const n of names) expect(own.has(n), `${who} got ${n}`).toBe(true);
	}
});

test('a reshuffle never crosses to the other market: with nobody left in India the lead stays, COLD', async ({ page, request }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	// Round 6, 9.4: a control lead whose reshuffle DOES move, parked after the lead above, so its
	// job is queued after the lead's (jobs are taken in the order they fall due). An International
	// lead nobody had, given to Ravi on purpose: its reshuffle goes to Rina, who works International.
	// Once it has moved, the lead's own reshuffle has run too; no fixed wait.
	const control = f.people.find((p) => p.list_id === f.lists.cold && !p.owner_id && p.id !== lead.id)!;
	const market = await call(page, 'POST', `/api/sales/people/${control.id}/market`, { market: 'international' });
	expect(market.status, market.text).toBe(200);
	const given = await call(page, 'POST', '/api/sales/people/bulk', { ids: [control.id], change: { kind: 'owner', user_id: f.rep_a.id, other_market_ok: true } });
	expect(given.status, given.text).toBe(200);
	await plainSignIn(page, f.rep_a.email);
	await lastMiss(page, request, lead);
	await lastMiss(page, request, control);
	await plainSignIn(page, f.lead.email);
	await expect.poll(async () => ((await call(page, 'GET', `/api/sales/people/${lead.id}`)).json?.parked as boolean) ?? false).toBe(true);
	await expect
		.poll(async () => (await person(page, control.id)).owner_id, { timeout: 30_000, message: 'the reshuffle job ran: the later International lead moved to Rina' })
		.toBe(f.rep_b.id);
	// The lead's reshuffle ran before it and found nobody in India: it stays with Ravi, parked.
	expect((await person(page, lead.id)).owner_id).toBe(f.rep_a.id);
	expect(((await call(page, 'GET', `/api/sales/people/${lead.id}`)).json?.parked as boolean) ?? false).toBe(true);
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
	// The market question's button says "Give it", not "Change".
	const ask = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Give it', exact: true }) });
	await expect(ask.getByTestId('other-market-question')).toHaveText('These 2 leads are India. Give them to Rina Rep (International)?');
	await expect(ask.getByRole('button', { name: 'Change', exact: true })).toHaveCount(0);
	await ask.getByRole('button', { name: 'Give it', exact: true }).click();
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

test('a lead outside calling hours is held back on Today, and Call asks first', async ({ page, request }) => {
	// The fixture switches calling hours off for every other test; this one is about them.
	await callingHours(request, true);
	await plainSignIn(page, f.rep_a.email);
	await callingHoursOn(page);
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

// ---- Calling hours: every way of calling asks (review, 23 Dec) ----------------------------------

/** "It is 04:30 for <name>. Call anyway?" is up; "Not now" closes it and nothing was dialled. */
async function notNow(page: Page, name: string) {
	await expect(page.getByTestId('call-anyway')).toBeVisible();
	await expect(page.getByRole('dialog')).toContainText(new RegExp(`It is \\d\\d:\\d\\d for ${name}\\. Call anyway\\?`));
	await page.getByRole('button', { name: 'Not now' }).click();
	await expect(page.getByTestId('call-anyway')).toHaveCount(0);
	// Nothing was dialled: no wrap-up waits for an outcome.
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
}

/** Rep A's first lead, its clock at night; Rep A signed in without the "Call anyway" helper. */
async function nightLead(page: Page) {
	await noDialler(page);
	await plainSignIn(page, f.rep_a.email);
	await callingHoursOn(page);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await setLeadZone(page, lead.id, nightZone());
	return lead;
}

for (const width of [1280, 390]) {
	test(`the row's Call on Today asks first for a held lead, and Not now calls nobody (${width} px)`, async ({ page }) => {
		await page.setViewportSize({ width, height: width === 390 ? 844 : 800 });
		const lead = await nightLead(page);
		const item = (await todayItems(page)).find((i) => i.person_id === lead.id);
		expect(item?.calls_from, 'the server holds the lead back').toBeTruthy();
		await page.route('**/api/sales/today/top-up', (r) =>
			r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ queued: false }) })
		);
		await open(page, '/sales/today');
		await expect(page.locator('[data-held="true"]').filter({ hasText: lead.name }).first()).toBeVisible();
		// The row's own Call (the round one on a phone): it opens the lead to dial at once, and asks.
		await page.getByRole('link', { name: `Call ${lead.name}`, exact: true }).filter({ visible: true }).first().click();
		await expect(page).toHaveURL(new RegExp(`/sales/people/${lead.id}`));
		await hydrated(page);
		await notNow(page, lead.name);
		// The page does not ask again by itself: the auto-call is over (its ?call=1 is gone, and the
		// page's effects have run since Not now).
		await expect.poll(() => new URL(page.url()).searchParams.get('call')).toBeNull();
		await settled(page);
		await expect(page.getByTestId('call-anyway')).toHaveCount(0);
	});
}

test('Call, Alt+C and the number\'s menu each ask first outside calling hours', async ({ page }) => {
	const lead = await nightLead(page);
	await open(page, `/sales/people/${lead.id}`);
	await page.getByTestId('call-main').first().click();
	await notNow(page, lead.name);
	await page.keyboard.press('Alt+KeyC');
	await notNow(page, lead.name);
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).first().click();
	await page.getByRole('menuitem', { name: /^Call/ }).first().click();
	await notNow(page, lead.name);
});

test('"Call with your phone" asks first, then opens the dialler and the wrap-up', async ({ page }) => {
	const lead = await nightLead(page);
	const added = await call(page, 'POST', `/api/sales/people/${lead.id}/phones`, { raw: '+44 7400 123456', is_main: true });
	expect(added.status, added.text).toBeLessThan(300);
	await open(page, `/sales/people/${lead.id}`);
	const panel = page.getByTestId('call-with-phone');
	await expect(panel).toBeVisible();
	// One name for one action: the header's button and the panel say the same.
	await expect(page.getByTestId('call-main').first()).toContainText('Call with your phone');
	const link = panel.getByTestId('call-with-phone-link');
	await expect(link).toHaveAttribute('href', 'tel:+447400123456');
	await link.click();
	await notNow(page, lead.name);
	await link.click();
	await page.getByTestId('call-anyway').click();
	// The call is logged like any call from the rep's phone: the wrap-up opens.
	await expect(page.getByTestId('outcome-form')).toBeVisible();
});

// ---- Changing markets by hand -------------------------------------------------------------------

test("a lead's Change market: what happens is said, Cancel changes nothing, a worked lead asks who takes it", async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	const fresh = f.people.find((p) => p.owner_id === null) ?? f.people.find((p) => p.list_id === f.lists.cold)!;
	await open(page, `/sales/people/${fresh.id}`);
	await page.getByRole('button', { name: /^More for / }).first().click();
	await page.getByRole('menuitem', { name: 'Change market…' }).click();
	let dialog = page.getByRole('dialog', { name: `Market of ${fresh.name}` });
	await expect(dialog.getByRole('radio', { name: 'India (now)' })).toBeChecked();
	// The same market: nothing to change, and Save says so.
	await dialog.getByTestId('market-save').click();
	await expect(dialog).toContainText('Choose the other market: this lead is India now.');
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	await expect(dialog.getByTestId('market-outcome')).toHaveText(/goes back to the International fresh pool|stays with its SDR|choose who in International/);
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	await expect(dialog).toHaveCount(0);
	expect(((await call(page, 'GET', `/api/sales/people/${fresh.id}`)).json as { market?: string }).market).toBe('india');

	// A lead Ravi (India) has worked: who in International takes it is asked.
	const worked = f.people.find((p) => p.owner_id === f.rep_a.id && p.id !== fresh.id)!;
	await plainSignIn(page, f.rep_a.email);
	const wrap = await call(page, 'POST', `/api/sales/people/${worked.id}/wrap-up`, { source: 'phone', connected: false });
	expect(wrap.status, wrap.text).toBe(200);
	await signInAs(page, f.lead.email);
	await open(page, `/sales/people/${worked.id}`);
	await page.getByRole('button', { name: /^More for / }).first().click();
	await page.getByRole('menuitem', { name: 'Change market…' }).click();
	dialog = page.getByRole('dialog', { name: `Market of ${worked.name}` });
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	await expect(dialog.getByTestId('market-outcome')).toHaveText('Worked by an SDR of India: choose who in International takes it.');
	await dialog.getByTestId('market-save').click();
	await expect(dialog).toContainText('Choose who takes this lead.');
	await pickOption(dialog.getByTestId('market-to'), /Rina Rep/);
	await dialog.getByTestId('market-save').click();
	await expect(page.getByText('Given to Rina Rep').first()).toBeVisible();
	await expect.poll(async () => (await person(page, worked.id)).owner_id).toBe(f.rep_b.id);
});

test("a list's Change market: its market is shown, Cancel and an unticked box move no lead", async ({ page }) => {
	await signInAs(page, f.lead.email);
	const listMarket = async () =>
		(((await call(page, 'GET', '/api/sales/lists')).json?.items ?? []) as { id: string; market: string }[]).find((l) => l.id === f.lists.cold)?.market;
	const openDialog = async () => {
		await page.getByRole('button', { name: 'More for Cold list' }).click();
		await page.getByRole('menuitem', { name: 'Change market…' }).click();
		const d = page.getByRole('dialog', { name: 'Market of Cold list' });
		await expect(d).toBeVisible();
		return d;
	};
	await open(page, '/sales/imports');
	let dialog = await openDialog();
	await expect(dialog.getByRole('radio', { name: 'India (now)' })).toBeChecked();
	await dialog.getByTestId('list-market-save').click();
	await expect(dialog).toContainText('Choose the other market: this list is India now.');
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	const move = dialog.getByTestId('list-market-move');
	await expect(move).toBeChecked();
	await move.uncheck();
	// A new choice ticks it again.
	await dialog.getByRole('radio', { name: 'India (now)' }).check();
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	await expect(move).toBeChecked();
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	await expect(dialog).toHaveCount(0);
	expect(await listMarket()).toBe('india');

	// International, leads left where they are.
	dialog = await openDialog();
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	await dialog.getByTestId('list-market-move').uncheck();
	await expect(dialog.getByTestId('list-market-pool')).toHaveCount(0);
	await dialog.getByTestId('list-market-save').click();
	await expect(page.getByText('Cold list is International now').first()).toBeVisible();
	await expect.poll(listMarket).toBe('international');
	const one = f.people.find((p) => p.list_id === f.lists.cold)!;
	expect(((await call(page, 'GET', `/api/sales/people/${one.id}`)).json as { market?: string }).market).toBe('india');
});

test('Move to an SDR of the other market: "Give it anyway" takes the focus and gives it', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await open(page, `/sales/people/${lead.id}`);
	await page.getByRole('button', { name: /^More for / }).first().click();
	await page.getByRole('menuitem', { name: 'Move to…' }).click();
	await pickOption(page.getByTestId('move-to'), /Rina Rep/);
	await page.getByTestId('move-save').click();
	const anyway = page.getByTestId('move-other-market');
	await expect(anyway).toBeVisible();
	await expect(anyway).toBeFocused();
	await expect(page.getByRole('dialog')).toContainText('Give it to Rina Rep');
	await anyway.click();
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect.poll(async () => (await person(page, lead.id)).owner_id).toBe(f.rep_b.id);
});

test('the Owner cell asks once for an SDR of the other market, and Cancel is quiet', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await open(page, `/sales/people?q=${encodeURIComponent(lead.name)}`);
	const owner = page.locator('[data-col="owner"][role="gridcell"]').first();
	await expect(owner).toContainText('Ravi Rep');
	await owner.dblclick();
	const box = page.getByRole('combobox', { name: 'Rep, edit' });
	// A key opens the list (typing by `fill` does not).
	await box.focus();
	await box.press('ArrowDown');
	// Each SDR with their market.
	await expect(page.getByRole('option', { name: /Rina Rep · International/ })).toBeVisible();
	await box.pressSequentially('Rina');
	await page.getByRole('option', { name: /Rina Rep · International/ }).click();
	const ask = page.getByRole('dialog');
	await expect(ask.getByTestId('other-market-question')).toContainText('Give it to Rina Rep (International)?');
	await expect(ask.getByRole('button', { name: 'Give it', exact: true })).toBeVisible();
	// Round 6, 9.4: what Cancel sends is watched, instead of waiting a second for an error.
	const writes: string[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && new URL(r.url()).pathname.startsWith('/api/sales/')) writes.push(`${r.method()} ${new URL(r.url()).pathname}`);
	});
	await ask.getByRole('button', { name: 'Cancel' }).click();
	await expect(ask).toHaveCount(0);
	// One question only, and no error after Cancel: nothing was sent, so no answer can bring one.
	await settled(page);
	expect(writes, 'Cancel sends nothing').toEqual([]);
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(page.getByText(/was not changed/)).toHaveCount(0);
	await expect(owner).toContainText('Ravi Rep');
	expect((await person(page, lead.id)).owner_id).toBe(f.rep_a.id);
});

// ---- Seeing the markets -------------------------------------------------------------------------

test('Numbers by SDR come in a section per market, and the team report says them', async ({ page }) => {
	await catchCopies(page);
	// Each SDR calls one of their own leads first: once Rina works International, her India leads
	// not called yet go back to the India pool (and are no longer hers to call).
	for (const rep of [f.rep_a, f.rep_b]) {
		await plainSignIn(page, rep.email);
		const own = f.people.find((p) => p.owner_id === rep.id)!;
		const r = await call(page, 'POST', `/api/sales/people/${own.id}/wrap-up`, { source: 'phone', connected: false });
		expect(r.status, r.text).toBe(200);
	}
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	// The numbers go by the lead's market: Rina's lead becomes International (worked, and Rina
	// works International, so it stays with her).
	const rinas = f.people.find((p) => p.owner_id === f.rep_b.id)!;
	const moved = await call(page, 'POST', `/api/sales/people/${rinas.id}/market`, { market: 'international' });
	expect(moved.status, moved.text).toBe(200);
	expect((moved.json as { outcome?: string }).outcome).toBe('stays');
	await open(page, '/sales/numbers?by=rep');
	const sections = page.getByTestId('numbers-section');
	await expect(sections.filter({ hasText: /^India$/ })).toHaveCount(1);
	await expect(sections.filter({ hasText: /^International$/ })).toHaveCount(1);
	await expect(page.getByTestId('numbers-section-total').filter({ hasText: 'India total' })).toHaveCount(1);
	await expect(page.getByTestId('numbers-section-total').filter({ hasText: 'International total' })).toHaveCount(1);
	await page.getByTestId('team-report-copy').click();
	await expect(page.getByText('Report copied').first()).toBeVisible();
	const text = (await page.evaluate(() => (window as unknown as { __copied?: string }).__copied)) ?? '';
	const lines = text.split('\n');
	expect(lines[0]).toMatch(/Team report:$/);
	// A section per market: its heading, its SDRs, its total; then the total of all.
	const india = lines.indexOf('India');
	const abroad = lines.indexOf('International');
	expect(india).toBeGreaterThan(0);
	expect(abroad).toBeGreaterThan(india);
	expect(lines.slice(india, abroad)).toContain('Ravi Rep: 1 call, 0 answered, 0 meetings');
	expect(lines.slice(india, abroad).some((l) => l.startsWith('India total: 1 call,'))).toBe(true);
	expect(lines.slice(abroad)).toContain('Rina Rep: 1 call, 0 answered, 0 meetings');
	expect(lines.slice(abroad).some((l) => l.startsWith('International total: 1 call,'))).toBe(true);
	expect(lines.at(-1)).toBe('Total: 2 calls, 0 answered, 0 meetings');

	// Every team view is split by market, by week too, and its report can be copied.
	await open(page, '/sales/numbers?by=week');
	await expect(sections.filter({ hasText: /^India$/ })).toHaveCount(1);
	await expect(sections.filter({ hasText: /^International$/ })).toHaveCount(1);
	await expect(page.getByTestId('team-report-copy')).toBeVisible();
});

test('the Team board groups the SDRs by market', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	await open(page, '/sales/team');
	const groups = page.getByTestId('board-market');
	await expect(groups.filter({ hasText: /^India$/ })).toHaveCount(1);
	await expect(groups.filter({ hasText: /^International$/ })).toHaveCount(1);
	// India comes first, each SDR under their market's heading.
	const heads = await groups.allInnerTexts();
	expect(heads.indexOf('India')).toBeLessThan(heads.indexOf('International'));
	const text = await page.getByTestId('team-board').innerText();
	const at = (s: string) => text.indexOf(s);
	expect(at('Ravi Rep')).toBeGreaterThan(at('India'));
	expect(at('Ravi Rep')).toBeLessThan(at('International'));
	expect(at('Rina Rep')).toBeGreaterThan(at('International'));
	// Each market's fresh pool, as the hand-out draws on it.
	await expect(page.getByTestId('fresh-pools').locator('li[data-market="india"]')).toHaveText(/^India: \d+ fresh leads?/);
});

// ---- Hand changes that cross markets ask first, and hand-overs go by market (review, 23 Dec) ----

test('Parked: bringing a lead back to an SDR of the other market asks first', async ({ page, request }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	const lead = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await plainSignIn(page, f.rep_a.email);
	await lastMiss(page, request, lead);
	await signInAs(page, f.lead.email);
	await expect.poll(async () => ((await call(page, 'GET', `/api/sales/people/${lead.id}`)).json?.parked as boolean) ?? false).toBe(true);
	await open(page, '/sales/parked');
	await page.getByTestId('parked-all').check();
	await pickOption(page.getByTestId('parked-to'), /Rina Rep · International/);
	await page.getByTestId('parked-bring-back').click();
	await expect(page.getByRole('dialog')).toContainText(/Give (it|them) to Rina Rep \(International\)\?/);
	await page.getByTestId('other-market-give').click();
	await expect(page.getByText(/back on Rina Rep's list tomorrow/).first()).toBeVisible();
	await expect.poll(async () => (await person(page, lead.id)).owner_id).toBe(f.rep_b.id);
});

test('Add lead: giving the new lead to an SDR of the other market asks first; No adds nothing', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	await open(page, '/sales/people');
	await page.getByTestId('add-person').click();
	const dialog = page.getByRole('dialog', { name: 'Add a lead' });
	await dialog.getByTestId('new-name').fill('Kavya Iyer');
	await pickOption(dialog.getByTestId('new-rep'), /Rina Rep · International/);
	await dialog.getByTestId('new-save').click();
	// A lead with no list, country or number is India: Rina is asked about.
	const ask = page.getByRole('dialog').filter({ has: page.getByTestId('other-market-give') });
	await expect(ask).toContainText('Give it to Rina Rep (International)?');
	await ask.getByRole('button', { name: 'Cancel' }).click();
	await expect(dialog).toBeVisible();
	const none = (await call(page, 'GET', `/api/sales/people?q=${encodeURIComponent('Kavya Iyer')}`)).json as { items?: unknown[] };
	expect(none.items ?? []).toHaveLength(0);
	await dialog.getByTestId('new-save').click();
	await ask.getByTestId('other-market-give').click();
	await expect(page.getByRole('heading', { name: 'Kavya Iyer', level: 1 })).toBeVisible();
	const id = new URL(page.url()).pathname.split('/').pop()!;
	expect((await person(page, id)).owner_id).toBe(f.rep_b.id);
});

test("Move their leads: each market's leads go only to that market's takers, and what stays is said", async ({ page }) => {
	await signInAs(page, f.lead.email);
	await rinaInternational(page);
	// The Cold list becomes International with its leads, then two of them are given to Ravi
	// (India) on purpose: Ravi now holds leads of both markets.
	const listed = await call(page, 'POST', `/api/sales/lists/${f.lists.cold}/market`, { market: 'international', move_leads: true });
	expect(listed.status, listed.text).toBe(200);
	const cold = f.people.filter((p) => p.list_id === f.lists.cold).slice(0, 2);
	const given = await call(page, 'POST', '/api/sales/people/bulk', { ids: cold.map((p) => p.id), change: { kind: 'owner', user_id: f.rep_a.id, other_market_ok: true } });
	expect(given.status, given.text).toBe(200);
	// And at least one India lead.
	const hot = f.people.find((p) => p.list_id === f.lists.hot)!;
	const mine = await call(page, 'POST', '/api/sales/people/bulk', { ids: [hot.id], change: { kind: 'owner', user_id: f.rep_a.id } });
	expect(mine.status, mine.text).toBe(200);

	await open(page, '/sales/team');
	await page.getByRole('button', { name: 'More for Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Move their leads to…' }).click();
	const dialog = page.getByRole('dialog', { name: "Move Ravi Rep's leads" });
	const india = dialog.locator('[data-testid="hand-over-market"][data-market="india"]');
	const abroad = dialog.locator('[data-testid="hand-over-market"][data-market="international"]');
	await expect(india).toBeVisible();
	await expect(abroad).toContainText('International · 2 leads to');
	// Rina works International: she is offered for those leads only.
	await expect(india.getByRole('checkbox', { name: 'Rina Rep' })).toHaveCount(0);
	await abroad.getByRole('checkbox', { name: 'Rina Rep' }).check();
	await expect(dialog.getByTestId('hand-over-split')).toContainText('International: Rina Rep gets all 2.');
	await expect(dialog.getByTestId('hand-over-split')).toContainText(/India: nobody chosen, so the (lead stays|\d+ leads stay) with Ravi Rep\./);
	await dialog.getByTestId('hand-over-confirm').click();
	await expect(dialog).toHaveCount(0);
	await expect(page.getByText(/Ravi Rep's 2 leads moved\. \d+ India leads? stayed: nobody chosen works India\./).first()).toBeVisible();
	for (const p of cold) await expect.poll(async () => (await person(page, p.id)).owner_id).toBe(f.rep_b.id);
});

test('a change of market takes the old market\'s Lead preferences out, and says so', async ({ page }) => {
	await signInAs(page, f.lead.email);
	const r = await call(page, 'PUT', `/api/sales/reps/${f.rep_a.id}/day`, {
		day: { target: 50, working_days: [1, 2, 3, 4, 5], time_zone: 'Asia/Kolkata' },
		takes: { countries: ['IN'] },
		away: [],
		market: 'india'
	});
	expect(r.status, r.text).toBe(200);

	await open(page, '/settings/sales/team');
	await page.getByTestId('team-settings').getByRole('button', { name: 'More for Ravi Rep' }).click();
	await page.getByRole('menuitem', { name: 'Change their day…' }).click();
	const dialog = page.getByRole('dialog', { name: "Ravi Rep's day" });
	await expect(dialog.getByRole('button', { name: /^India\b.*remove$/ })).toBeVisible();
	// Ravi moves to International: India is unticked, and the dialog says so.
	await dialog.getByRole('radio', { name: 'International', exact: true }).check();
	await expect(dialog.getByTestId('prefs-outside')).toHaveText('Taken out of Lead preferences, outside International: India.');
	await expect(dialog.getByRole('button', { name: /^India\b.*remove$/ })).toHaveCount(0);
	await dialog.getByTestId('rep-save').click();
	await expect(page.getByText(/Ravi Rep's day saved/).first()).toBeVisible();
	await expect
		.poll(async () => {
			const reps = (await call(page, 'GET', '/api/sales/reps')).json?.reps as { user_id: string; takes: { countries: string[] } }[];
			return reps.find((x) => x.user_id === f.rep_a.id)?.takes.countries;
		})
		.toEqual([]);
});
