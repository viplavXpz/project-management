/**
 * The calling layout (UI redesign Part 4, Task F3): a lead opened from Today (`?queue=today`)
 * shows Today's queue as a 280 px column at its left; Save and next goes to the queue's next lead;
 * the column follows Today's live hints; on a phone a line under the header; the phone offline
 * says so with Reconnect and Call from my phone; a call is never cut by moving from lead to lead;
 * the sidebar folds by itself under 1,500 px while the column is open. Plan Review Focus 4: the
 * next lead moved away, the last lead, the queue opened from anywhere else.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page, type Request } from '@playwright/test';
import { callingOn, fakeSoftphone } from './calls';
import { pickOption } from './controls';
import { bottomBar, goTo, itemName, mainNav } from './nav';
import { reachable } from './reach';
import { localContext, localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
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

/** The phone dialler is not there in a test browser: stop the `tel:` navigation. */
async function noDialler(page: Page) {
	await page.route('tel:*', (r) => r.abort());
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			const a = (e.target as HTMLElement).closest('a[href^="tel:"]');
			if (a) e.preventDefault();
		});
	});
}

const column = (page: Page) => page.getByTestId('queue-column');
const rows = (page: Page) => column(page).getByTestId('queue-row');
const rowOf = (page: Page, id: string) => column(page).locator(`[data-testid="queue-row"][data-id="${id}"]`);
const leadId = (page: Page) => new URL(page.url()).pathname.split('/').pop()!;

/** Every request that starts a browser call. */
function dialled(page: Page): Request[] {
	const seen: Request[] = [];
	page.on('request', (r) => {
		if (r.method() === 'POST' && new URL(r.url()).pathname === '/api/sales/calls') seen.push(r);
	});
	return seen;
}

/** The people on rep A's Today, in Today's order, as the API gives them. */
async function todayIds(page: Page): Promise<string[]> {
	const res = await page.request.get('/api/sales/today');
	expect(res.ok()).toBeTruthy();
	const t = (await res.json()) as { sections: { items: { person_id: string }[] }[] };
	return t.sections.flatMap((s) => s.items.map((i) => i.person_id));
}

async function sidebarFolded(page: Page): Promise<boolean> {
	return (await page.locator('html').getAttribute('data-sidebar')) === 'folded';
}

test("from Today: Call on the second row opens the calling layout; Save and next follows the queue; a moved lead leaves it; the phone's line", async ({
	page,
	browser
}) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await noDialler(page);
	// Opening Today asks for fresh leads when the day is short; they would land in the list while
	// the test counts it. Today's own tests cover the top-up.
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	// Today is a table: a row each (the section headings are group rows, not rows).
	const todayRows = page.getByTestId('table-row');
	await expect(todayRows.nth(3)).toBeVisible();
	await todayRows.nth(1).getByTestId('row-call').click();

	// The lead opens with ?queue=today (the ?call=1 is dropped once the call is made) and the column
	// lists Today's rows, row 2 the current one.
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?queue=today$/);
	await hydrated(page);
	await expect(column(page)).toBeVisible();
	const second = leadId(page);
	const ids = await rows(page).evaluateAll((els) => els.map((e) => e.getAttribute('data-id') ?? ''));
	expect(ids.length).toBeGreaterThanOrEqual(4);
	expect(ids[1]).toBe(second);
	await expect(rows(page).nth(1)).toHaveAttribute('aria-current', 'true');
	await expect(page.locator('[aria-current="true"][data-testid="queue-row"]')).toHaveCount(1);
	await expect(column(page).getByTestId('queue-count')).toHaveText(`2 of ${ids.length}`);
	await expect(page.getByTestId('back-link')).toHaveText(/Back to Today/);
	// R45: the calling layout is under Today in the menu, not People.
	await expect(mainNav(page).getByRole('link', { name: itemName('Today') })).toHaveAttribute('aria-current', 'page');
	await expect(mainNav(page).getByRole('link', { name: itemName('People') })).not.toHaveAttribute('aria-current', 'page');
	// 280 px at the left of the lead's page.
	const box = (await column(page).boundingBox())!;
	expect(Math.round(box.width)).toBe(280);
	const h1 = (await page.getByRole('heading', { level: 1 }).boundingBox())!;
	expect(box.x + box.width).toBeLessThan(h1.x);

	// The call from my phone (calling is not on for this rep): the outcome; Save and next (no
	// answer) opens row 3, row 2 ticked, "3 of N".
	const form = page.getByTestId('outcome-form');
	await expect(form).toBeVisible();
	await page.getByTestId('toggle-no-answer').click();
	await form.getByTestId('wrapup-save').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[2]}\\?queue=today$`));
	await expect(rows(page).nth(2)).toHaveAttribute('aria-current', 'true');
	await expect(rowOf(page, second)).toHaveAttribute('data-done', 'true');
	await expect(rowOf(page, second)).toHaveAccessibleName(/, called$/);
	await expect(column(page).getByTestId('queue-count')).toHaveText(new RegExp(`^3 of ${ids.length}$`));

	// The sales lead moves row 4 to another rep in another browser: within the live refresh the
	// column no longer lists it. (A sales lead cannot park a lead by hand: tries running out
	// park it. Moving it away is the lead's own act; both leave Today the same way.)
	// Row 4, or the first row after it at another company than row 3's (a company moves whole).
	const companyOf = new Map(f.people.map((p) => [p.id, p.company_id]));
	const fourth = ids.slice(3).find((id) => companyOf.get(id) !== companyOf.get(ids[2]))!;
	expect(fourth).toBeTruthy();
	const ctx = await localContext(browser);
	const lead = await ctx.newPage();
	await signInAs(lead, f.lead.email);
	await lead.goto(`/sales/people/${fourth}`);
	await hydrated(lead);
	await lead.getByRole('button', { name: /^More for / }).click();
	await lead.getByRole('menuitem', { name: 'Move to…' }).click();
	await pickOption(lead.getByTestId('move-to'), 'Rina Rep');
	await lead.getByTestId('move-save').click();
	await expect(lead.getByRole('dialog')).toHaveCount(0);
	await ctx.close();
	await expect(rowOf(page, fourth)).toHaveCount(0, { timeout: 15_000 });
	const after = await rows(page).count();
	await expect(column(page).getByTestId('queue-count')).toHaveText(`3 of ${after}`);

	// At 390 px: no column; the line "3 of N · Next: …" under the header.
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(column(page)).toHaveCount(0);
	await expect(bottomBar(page).getByRole('link', { name: itemName('Today') })).toHaveAttribute('aria-current', 'page');
	const line = page.getByTestId('queue-line');
	await expect(line).toHaveText(new RegExp(`^3 of ${after} · Next: .+`));
	const title = (await page.getByRole('heading', { level: 1 }).boundingBox())!;
	const lineBox = (await line.boundingBox())!;
	expect(lineBox.y).toBeGreaterThan(title.y + title.height - 1);
});

test('opened from People (no ?queue): no column and no line', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people');
	await hydrated(page);
	const mine = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await page.getByRole('link', { name: mine.name, exact: true }).first().click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${mine.id}$`));
	await hydrated(page);
	await expect(page.getByRole('heading', { name: mine.name, level: 1 })).toBeVisible();
	await expect(column(page)).toHaveCount(0);
	await expect(page.getByTestId('queue-rail')).toHaveCount(0);
	await expect(page.getByTestId('queue-line')).toHaveCount(0);
	expect(await sidebarFolded(page)).toBe(false);
});

test('a phone server that cannot be reached: Phone offline with its reason, and no page error', async ({ page, request }) => {
	await callingOn(request, f.rep_a.id);
	// The SDK's SIP.js transport rejects a promise nobody holds when the websocket cannot open.
	await page.addInitScript(() => {
		const w = window as unknown as Record<string, unknown>;
		class ExotelWebClient {
			initWebrtc() {
				setTimeout(() => void Promise.reject(new Error('WebSocket closed wss://fake-voip.invalid:443/wss (code: 0)')), 50);
				return true;
			}
			DoRegister() {
				return true;
			}
			UnRegister() {}
			getCall() {
				return null;
			}
		}
		w.exotelSDK = { ExotelWebClient };
	});
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await signInAs(page, f.rep_a.email);
	const [first] = await todayIds(page);
	await page.goto(`/sales/people/${first}?queue=today`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Phone offline');
	// The reason is in the phone row's detail: pressing the row opens it.
	await page.getByTestId('phone-dock').click();
	await expect(page.getByTestId('phone-problem-text')).toContainText('Phone connection lost');
	await page.waitForTimeout(1500);
	expect(errors).toEqual([]);
});

test('the phone offline: Call says so with Reconnect and Call from my phone; nothing is dialled', async ({ page, request }) => {
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page, { offline: true });
	await noDialler(page);
	const calls = dialled(page);
	await signInAs(page, f.rep_a.email);
	const [first] = await todayIds(page);
	// Opened from Today's Call (?call=1): the page waits for the phone, then the rep acts by hand.
	await page.goto(`/sales/people/${first}?call=1&queue=today`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Phone offline');
	const call = page.getByTestId('call-main');
	// Not greyed: pressing it says what to do.
	await expect(call).not.toHaveAttribute('aria-disabled', 'true');
	await call.click();
	const offline = page.getByTestId('phone-offline');
	await expect(offline).toHaveText(/The phone is offline\. Reconnect, or call from your own phone\./);
	await expect(offline.getByRole('button', { name: 'Reconnect', exact: true })).toBeVisible();
	await expect(offline.getByRole('button', { name: 'Call from my phone', exact: true })).toBeVisible();
	await expect(page.getByTestId('call-card')).toHaveCount(0);
	// R44: drawn at the queue column's foot, the column's width…
	await expect(column(page)).toBeVisible();
	const col = (await column(page).boundingBox())!;
	const drawn = (await offline.boundingBox())!;
	expect(drawn.x).toBeGreaterThanOrEqual(col.x - 1);
	expect(drawn.x + drawn.width).toBeLessThanOrEqual(col.x + col.width + 1);
	expect(drawn.y + drawn.height).toBeLessThanOrEqual(col.y + col.height + 1);
	// …but in the page right after the header: from Call, Tab reaches Reconnect before anything
	// else on the page, and never passes through the queue column.
	await call.focus();
	let reached = false;
	for (let i = 0; i < 8 && !reached; i++) {
		await page.keyboard.press('Tab');
		const at = await page.evaluate(() => {
			const el = document.activeElement as HTMLElement | null;
			return { id: el?.dataset.testid ?? '', inQueue: !!el?.closest('[data-testid="queue-column"]') };
		});
		expect(at.inQueue, `Tab ${i + 1} (${at.id})`).toBe(false);
		reached = at.id === 'phone-reconnect';
	}
	expect(reached).toBe(true);
	await page.keyboard.press('Tab');
	await expect(offline.getByRole('button', { name: 'Call from my phone', exact: true })).toBeFocused();

	// R46: Reconnect reloads the page, and says so (beside it, its description).
	await expect(offline.getByTestId('phone-reconnect')).toHaveAccessibleDescription(/Reloads this page to reconnect the phone\./);
	await expect(offline.getByTestId('phone-reconnect-how')).toBeVisible();

	// Call from my phone: the phone's dialler and the outcome; the browser dialled nothing.
	await offline.getByRole('button', { name: 'Call from my phone', exact: true }).click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	await expect(offline).toHaveCount(0);
	// The page will not dial this lead by itself any more (a reload of this address included).
	await expect(page).toHaveURL(new RegExp(`/sales/people/${first}\\?queue=today$`));

	// With that outcome waiting, Reconnect (a reload) is not offered; the choice says why.
	await call.click();
	await expect(offline).toBeVisible();
	await expect(offline.getByTestId('phone-reconnect')).toHaveCount(0);
	await expect(offline.getByTestId('phone-reconnect-held')).toHaveText('Reconnect after the outcome is saved.');
	await page.getByTestId('toggle-no-answer').click();
	await page.getByTestId('outcome-form').getByTestId('wrapup-save').click();
	await expect(page).not.toHaveURL(new RegExp(`/sales/people/${first}`));
	await hydrated(page);

	// Saved: Reconnect reloads the page; the phone comes back Ready; nothing is dialled.
	await call.click();
	await expect(offline.getByTestId('phone-reconnect')).toBeVisible();
	await page.evaluate(() => sessionStorage.setItem('xp-test-phone-online', 'true'));
	const reloaded = page.waitForEvent('load');
	await offline.getByTestId('phone-reconnect').click();
	await reloaded;
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
	await expect(offline).toHaveCount(0);
	await page.waitForTimeout(1500);
	await expect(page.getByTestId('call-card')).toHaveCount(0);
	expect(calls).toHaveLength(0);
});

test('a call survives a click in the column and Save and next; the call card announces states, not seconds (A11Y-4)', async ({
	page,
	request
}) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	// Call on Today's first row: the lead opens and dials in the browser by itself.
	await page.goto(`/sales/people/${ids[0]}?call=1&queue=today`);
	await hydrated(page);
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[0]}\\?queue=today$`));
	// The queue was read before the call: the lead keeps its place (once called it leaves Today's
	// sections; a read after the call would list it last, under "Done today").
	await expect(rows(page).first()).toHaveAttribute('data-id', ids[0]);
	await expect(rows(page).first()).toHaveAttribute('aria-current', 'true');
	const name = (await card.locator('.who').textContent())!.trim();
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(card).toContainText('On call');

	// A11Y-4: the timer stands outside any live region; the live region says the state once.
	const timer = card.getByTestId('call-timer');
	await expect(timer).toHaveText(/^ · \d\d:\d\d$/);
	expect(await timer.evaluate((el) => el.closest('[aria-live], [role="status"], [role="alert"], [role="log"]') === null)).toBe(true);
	const state = card.getByTestId('call-state');
	await expect(state).toHaveAttribute('aria-live', 'polite');
	await expect(state).toHaveText('On call');
	const changes = await state.evaluate(
		(el) =>
			new Promise<number>((resolve) => {
				let n = 0;
				const seen = new MutationObserver((m) => (n += m.length));
				seen.observe(el, { subtree: true, childList: true, characterData: true });
				setTimeout(() => {
					seen.disconnect();
					resolve(n);
				}, 2500);
			})
	);
	expect(changes).toBe(0);
	const t1 = await timer.textContent();
	await expect(timer).not.toHaveText(t1!);

	// A click on another lead in the column: the card stays, on the same call.
	await rowOf(page, ids[1]).click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[1]}\\?queue=today$`));
	await expect(card).toContainText('On call');
	await expect(card).toContainText(name);
	// Always back to Today in the calling layout, not to the lead before.
	await expect(page.getByTestId('back-link')).toHaveText(/Back to Today/);
	await expect(page.getByTestId('back-link')).toHaveAttribute('href', '/sales/today');
	// Another call cannot start meanwhile: the greyed Call says why, beside it (A11Y-5).
	await expectGreyedWithReason(page, 'You are on a call');

	// Save and next (an outcome logged by hand on this lead): the next lead opens, the call stays.
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-save').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[2]}\\?queue=today$`));
	await expect(card).toContainText('On call');
	await expect(card).toContainText(name);
	await expect(rowOf(page, ids[1])).toHaveAttribute('data-done', 'true');

	await page.getByTestId('call-hang-up').click();
	await expect(card).toContainText(/Checking result|Call ended/);
});

/** The greyed Call: its reason is visible text, tied to it by aria-describedby (not a title), and
 *  its words are readable (A11Y-5: at least 4.5:1). */
async function expectGreyedWithReason(page: Page, reason: string) {
	const call = page.getByTestId('call-main');
	await expect(call).toHaveAttribute('aria-disabled', 'true');
	await expect(call).not.toHaveAttribute('title', /.+/);
	const shown = page.getByTestId('call-reason');
	await expect(shown).toBeVisible();
	await expect(shown).toHaveText(reason);
	await expect(call).toHaveAttribute('aria-describedby', (await shown.getAttribute('id'))!);
	await expect(call).toHaveAccessibleDescription(reason);
	expect(await contrast(call)).toBeGreaterThanOrEqual(4.5);
	expect(await contrast(shown)).toBeGreaterThanOrEqual(4.5);
}

/** The contrast of an element's text on what is drawn behind it (opacity counted). */
async function contrast(l: Locator): Promise<number> {
	return l.evaluate((el) => {
		const rgb = (c: string) => (c.match(/[\d.]+/g) ?? []).map(Number);
		const lum = ([r, g, b]: number[]) => {
			const f = (v: number) => {
				const s = v / 255;
				return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
			};
			return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
		};
		let back: number[] | null = null;
		let opacity = 1;
		for (let e: Element | null = el; e; e = e.parentElement) {
			const cs = getComputedStyle(e);
			opacity *= Number(cs.opacity);
			const bg = rgb(cs.backgroundColor);
			if (!back && bg.length >= 3 && (bg[3] ?? 1) > 0) back = bg.slice(0, 3);
		}
		back ??= rgb(getComputedStyle(document.body).backgroundColor).slice(0, 3);
		const page = rgb(getComputedStyle(document.body).backgroundColor).slice(0, 3);
		const mix = (a: number[], b: number[], k: number) => a.map((v, i) => v * k + b[i] * (1 - k));
		const fg = mix(rgb(getComputedStyle(el).color).slice(0, 3), back, 1);
		const [a, b] = [lum(mix(fg, page, opacity)), lum(mix(back, page, opacity))];
		return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
	});
}

test('an unsaved outcome is not lost by a click in the column: the lead keeps it waiting, the next Call says why', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	await page.goto(`/sales/people/${ids[0]}?queue=today`);
	await hydrated(page);
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	// The rep moves on in the column without saving.
	await rowOf(page, ids[1]).click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[1]}\\?queue=today$`));
	await expect(rowOf(page, ids[0])).toContainText('No outcome yet');
	await expectGreyedWithReason(page, 'Wrap up the last call first');
	// An outcome logged by hand on this lead (Save and next) leaves the other lead's waiting.
	await page.getByTestId('log-outcome').click();
	const byHand = page.getByTestId('outcome-form');
	await byHand.getByTestId('status-CB').click();
	await byHand.getByTestId('chip-3 days').click();
	await byHand.getByTestId('wrapup-save').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[2]}\\?queue=today$`));
	await expect(rowOf(page, ids[0])).toContainText('No outcome yet');
	await expect(rowOf(page, ids[1])).toHaveAttribute('data-done', 'true');
	// Back to it: the outcome is still waiting there.
	await rowOf(page, ids[0]).click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[0]}\\?queue=today$`));
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	await expect(page.getByTestId('outcome-form')).toContainText('No answer');
	// And across a reload (a "Call from my phone" outcome is kept in this browser).
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('outcome-form')).toContainText('No answer');
});

test('Save and next on the last lead: "That was the last one for today." and the way back to Today', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	// Every lead but the last called today from the rep's phone, unanswered.
	const people = new Map(f.people.map((p) => [p.id, p]));
	for (const id of ids.slice(0, -1)) {
		const res = await page.request.post(`/api/sales/people/${id}/wrap-up`, {
			data: { source: 'phone', connected: false, number_e164: people.get(id)!.phone }
		});
		expect(res.status(), await res.text()).toBe(200);
	}
	const last = ids.at(-1)!;
	await page.goto(`/sales/people/${last}?queue=today`);
	await hydrated(page);
	await expect(rowOf(page, last)).toHaveAttribute('aria-current', 'true');
	await expect(column(page).locator('[data-done="false"]')).toHaveCount(1);
	await expect(column(page).getByTestId('queue-last')).toHaveCount(0);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-save').click();
	await expect(form).toHaveCount(0);
	// The page stays on the last lead; the column says so and leads back to Today.
	await expect(page).toHaveURL(new RegExp(`/sales/people/${last}\\?queue=today$`));
	await expect(rowOf(page, last)).toHaveAttribute('data-done', 'true');
	const done = column(page).getByTestId('queue-last');
	await expect(done).toContainText('That was the last one for today.');
	await done.getByRole('link', { name: 'Back to Today' }).click();
	await expect(page).toHaveURL(/\/sales\/today$/);
});

test('the open lead no longer in the list: the column says so and Save and next goes to the first lead not done', async ({ page, browser }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	await page.goto(`/sales/people/${ids[1]}?queue=today`);
	await hydrated(page);
	await expect(rowOf(page, ids[1])).toHaveAttribute('aria-current', 'true');
	// The same rep in another tab sets a call-back in a week: the lead leaves Today meanwhile.
	const ctx = await localContext(browser);
	const other = await ctx.newPage();
	await signInAs(other, f.rep_a.email);
	const week = new Date(Date.now() + 7 * 86_400_000).toISOString().slice(0, 10);
	const set = await other.request.post(`/api/sales/people/${ids[1]}/status`, { data: { code: 'CB', follow_up_on: week } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await ctx.close();
	await expect(column(page).getByTestId('queue-gone')).toHaveText("This lead is no longer in today's list.", { timeout: 15_000 });
	await expect(rowOf(page, ids[1])).toHaveCount(0);
	await expect(column(page).getByTestId('queue-count')).toHaveCount(0);
	// Save and next: the first lead not done.
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-save').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[0]}\\?queue=today$`));
	await expect(rowOf(page, ids[0])).toHaveAttribute('aria-current', 'true');
});

test('the sidebar folds by itself under 1,500 px while the column is open, and comes back', async ({ page }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	await page.goto('/sales/today');
	await hydrated(page);
	expect(await sidebarFolded(page)).toBe(false);
	await page.goto(`/sales/people/${ids[0]}?queue=today`);
	await hydrated(page);
	await expect(column(page)).toBeVisible();
	await expect.poll(() => sidebarFolded(page)).toBe(true);
	// The column folded (for the session): the sidebar opens again; opened, it folds again.
	await column(page).getByTestId('queue-fold').click();
	await expect(column(page)).toHaveCount(0);
	await expect(page.getByTestId('queue-rail')).toBeVisible();
	await expect(page.getByTestId('queue-open')).toBeFocused();
	await expect.poll(() => sidebarFolded(page)).toBe(false);
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('queue-rail')).toBeVisible();
	await page.getByTestId('queue-open').click();
	await expect(column(page)).toBeVisible();
	await expect(column(page).getByTestId('queue-fold')).toBeFocused();
	await expect.poll(() => sidebarFolded(page)).toBe(true);
	// Leaving the calling layout: the sidebar comes back; the person's own fold was never touched.
	await goTo(page, 'Today');
	await expect.poll(() => sidebarFolded(page)).toBe(false);
	expect(await page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).not.toBe('true');
	// 1,500 px and wider: the column and the open sidebar side by side.
	await page.setViewportSize({ width: 1600, height: 900 });
	await page.goto(`/sales/people/${ids[0]}?queue=today`);
	await hydrated(page);
	await expect(column(page)).toBeVisible();
	expect(await sidebarFolded(page)).toBe(false);
});

for (const width of [1366, 390]) {
	test(`the calling layout has no accessibility violations at ${width} px`, async ({ page }) => {
		await page.setViewportSize({ width, height: width > 400 ? 768 : 844 });
		await signInAs(page, f.rep_a.email);
		const ids = await todayIds(page);
		await page.goto(`/sales/people/${ids[1]}?queue=today`);
		await hydrated(page);
		await expect(width > 400 ? column(page) : page.getByTestId('queue-line')).toBeVisible();
		const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
	});
}

// R44 (as moved by screen review 07, ruling 2): the call card stands in the lead's header beside
// Call, queue open or folded. Never over an outcome choice or Save.
for (const size of [
	{ width: 1366, height: 768 },
	{ width: 1280, height: 720 },
	{ width: 1920, height: 1080 }
]) {
	test(`R44: at ${size.width}x${size.height} the call card is never over an outcome choice or Save, queue open and folded`, async ({ page, request }) => {
		await page.setViewportSize(size);
		await callingOn(request, f.rep_a.id);
		await fakeSoftphone(page);
		await signInAs(page, f.rep_a.email);
		const ids = await todayIds(page);
		await page.goto(`/sales/people/${ids[0]}?call=1&queue=today`);
		await hydrated(page);
		const card = page.getByTestId('call-card');
		await expect(card).toBeVisible();
		await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
		await expect(card).toContainText('On call');
		await page.getByTestId('log-outcome').click();
		const form = page.getByTestId('outcome-form');
		await expect(form).toBeVisible();

		const check = async (state: string) => {
			await page.evaluate(() => window.scrollTo(0, 0));
			await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
			// The first screen shows the quick choices (1 to 6) uncovered, without scrolling.
			const choices = form.getByTestId('status-picker').getByRole('button');
			await expect(choices.nth(5), state).toBeVisible(); // the statuses are read when the form opens
			const n = Math.min(6, await choices.count());
			expect(n, state).toBeGreaterThanOrEqual(6);
			for (let i = 0; i < n; i++) expect(await reachable(choices.nth(i)), `${state}: choice ${i + 1}`).toBe(true);
			// Save, scrolled to, is not under the card.
			const save = form.getByTestId('wrapup-save');
			await save.scrollIntoViewIfNeeded();
			await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
			expect(await reachable(save), `${state}: Save`).toBe(true);
			// The card's own buttons can be pressed.
			expect(await reachable(card.getByTestId('call-hang-up')), `${state}: Hang up`).toBe(true);
		};

		// Screen review 07 (ruling 2): the card stands in the lead's header, beside Call, not at the
		// queue column's foot. The outcome panel pins below it, so it is never over a choice or Save.
		const inHead = async (state: string) => {
			const c = (await card.boundingBox())!;
			const callBtn = (await page.getByTestId('call-main').boundingBox())!;
			// The outcome card stands at the top of History (CRM feedback, 14 Dec).
			const aside = (await page.getByTestId('outcome-form').boundingBox())!;
			expect(c.y, `${state}: in the header, above the outcome panel's choices`).toBeLessThan(aside.y + 1);
			expect(c.y + c.height, `${state}: clear of the outcome panel`).toBeLessThanOrEqual(aside.y + 1);
			expect(Math.abs(c.y - callBtn.y), `${state}: beside Call`).toBeLessThan(callBtn.height * 3);
			// Mute, Keypad and Hang up are in one row.
			const ys = await Promise.all(['Mute', 'Keypad', 'Hang up'].map(async (n) => (await card.getByRole('button', { name: n }).boundingBox())!.y));
			expect(Math.max(...ys) - Math.min(...ys), `${state}: one row`).toBeLessThan(2);
		};
		// Queue open: the card is not in the column.
		await expect(column(page)).toBeVisible();
		expect(await card.evaluate((e) => !!e.closest('[data-testid="queue-column"]'))).toBe(false);
		await inHead('queue open');
		// The list scrolls: the last row can be brought into reach.
		const last = rows(page).last();
		await last.scrollIntoViewIfNeeded();
		expect(await reachable(last), 'last queue row').toBe(true);
		await check('queue open');

		// Queue folded: the card keeps its place in the header.
		await page.evaluate(() => window.scrollTo(0, 0));
		await page.getByTestId('queue-fold').click();
		await expect(page.getByTestId('queue-rail')).toBeVisible();
		await inHead('queue folded');
		await check('queue folded');
		await page.getByTestId('call-hang-up').click();
	});
}

