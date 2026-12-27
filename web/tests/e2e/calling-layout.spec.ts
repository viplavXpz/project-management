/**
 * The calling layout (UI redesign Part 4, Task F3; the queue became a bar on 16 Dec 2026): a lead
 * opened from Today (`?queue=today`) shows Today's queue as a bar across the top ("Lead 3 of 14",
 * Next, Skip, the whole list on demand under "All 14"); Save and next goes to the queue's next lead;
 * the list follows Today's live hints; on a phone a short bar ("3 of 14 · Next: Arjun") and the
 * lead's own action bar instead of the app's menu; the phone offline says so with Reconnect and
 * Call from my phone; a call is never cut by moving from lead to lead; the sidebar no longer folds
 * by itself. Plan Review Focus 4: the next lead moved away, the last lead, the queue opened from
 * anywhere else.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page, type Request } from '@playwright/test';
import { callingOn, fakeSoftphone } from './calls';
import { pickOption } from './controls';
import { goTo, itemName, mainNav } from './nav';
import { coveredBy, reachable } from './reach';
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

const bar = (page: Page) => page.getByTestId('queue-bar');
/** The whole list: a panel the bar's "All N" opens (and a row's click, Escape or a click away closes). */
const column = (page: Page) => page.getByTestId('queue-column');
const rows = (page: Page) => column(page).getByTestId('queue-row');
/** A row of the list; open the list first (`openList`). */
const rowOf = (page: Page, id: string) => column(page).locator(`[data-testid="queue-row"][data-id="${id}"]`);
const count = (page: Page) => page.getByTestId('queue-count');
async function openList(page: Page) {
	if (!(await column(page).isVisible())) await page.getByTestId('queue-all').click();
	await expect(column(page)).toBeVisible();
}
async function closeList(page: Page) {
	if (await column(page).isVisible()) await page.keyboard.press('Escape');
	await expect(column(page)).toBeHidden();
}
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

test("from Today: Call on the second row opens the calling layout; Save and next follows the queue; a moved lead leaves it; the phone's bar", async ({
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

	// The lead opens with ?queue=today (the ?call=1 is dropped once the call is made); the bar says
	// "Lead 2 of N", and its list holds Today's rows.
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?queue=today$/);
	await hydrated(page);
	await expect(bar(page)).toBeVisible();
	const second = leadId(page);
	const ids = await todayIds(page);
	expect(ids.length).toBeGreaterThanOrEqual(4);
	expect(ids[1]).toBe(second);
	await expect(count(page)).toHaveText(`Lead 2 of ${ids.length}`);
	await expect(page.getByTestId('queue-back')).toHaveText(/Today/);
	await expect(page.getByTestId('queue-back')).toHaveAttribute('href', '/sales/today');
	await expect(page.getByTestId('back-link')).toHaveCount(0);
	// R45: the calling layout is under Today in the menu, not Leads.
	await expect(mainNav(page).getByRole('link', { name: itemName('Today') })).toHaveAttribute('aria-current', 'page');
	await expect(mainNav(page).getByRole('link', { name: itemName('Leads') })).not.toHaveAttribute('aria-current', 'page');
	// The bar stands across the top of the page, above the lead's name.
	const topBar = (await bar(page).boundingBox())!;
	const h1 = (await page.getByRole('heading', { level: 1 }).boundingBox())!;
	expect(topBar.y + topBar.height).toBeLessThanOrEqual(h1.y + 1);
	await expect(page.getByTestId('queue-line')).toContainText('Next:');
	// While this lead's call waits for its outcome, the list and Skip step back: Save and next is the way on.
	await expect(page.getByTestId('queue-all')).toHaveCount(0);
	await expect(page.getByTestId('queue-skip')).toHaveCount(0);

	// The call from my phone (calling is not on for this rep): the outcome; Save and next (no
	// answer) opens row 3, row 2 ticked, "Lead 3 of N".
	const form = page.getByTestId('outcome-form');
	await expect(form).toBeVisible();
	await page.getByTestId('toggle-no-answer').click();
	await form.getByTestId('wrapup-save').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[2]}\\?queue=today$`));
	await expect(count(page)).toHaveText(new RegExp(`^Lead 3 of ${ids.length}$`));
	// The new lead has no call waiting: the list is there, row 3 the current one, row 2 ticked; Skip goes to row 4.
	await expect(page.getByTestId('queue-skip')).toHaveAttribute('href', new RegExp(`/sales/people/${ids[3]}\\?queue=today$`));
	await openList(page);
	await expect(rows(page).nth(2)).toHaveAttribute('aria-current', 'true');
	await expect(page.locator('[aria-current="true"][data-testid="queue-row"]')).toHaveCount(1);
	await expect(page.getByTestId('queue-all')).toContainText(`All ${ids.length}`);
	await expect(rowOf(page, second)).toHaveAttribute('data-done', 'true');
	await expect(rowOf(page, second)).toHaveAccessibleName(/, called$/);

	// The sales lead moves row 4 to another rep in another browser: within the live refresh the
	// list no longer lists it. (A sales lead cannot park a lead by hand: tries running out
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
	await closeList(page);
	await expect(count(page)).toHaveText(`Lead 3 of ${after}`);

	// At 390 px: a short bar "3 of N · Next: Name ›" above the name, no list; the lead's own
	// action bar (Call · Log outcome · …) stands where the app's menu was.
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(page.getByTestId('queue-all')).toHaveCount(0);
	await expect(column(page)).toHaveCount(0);
	await expect(page.getByTestId('lead-bar')).toBeVisible();
	await expect(page.locator('nav[data-bottom-bar]')).toHaveCount(0);
	await expect(count(page)).toHaveText(new RegExp(`^3 of ${after}$`));
	await expect(page.getByTestId('queue-skip')).toHaveText(/^Next: \S+/);
	await expect(page.getByTestId('queue-line')).toHaveCount(0);
	const title = (await page.getByRole('heading', { level: 1 }).boundingBox())!;
	const barBox = (await bar(page).boundingBox())!;
	expect(barBox.y + barBox.height).toBeLessThanOrEqual(title.y + 1);
});

test('opened from People (no ?queue): no queue bar and no list', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people');
	await hydrated(page);
	const mine = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await page.getByRole('link', { name: mine.name, exact: true }).first().click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${mine.id}$`));
	await hydrated(page);
	await expect(page.getByRole('heading', { name: mine.name, level: 1 })).toBeVisible();
	await expect(bar(page)).toHaveCount(0);
	await expect(page.getByTestId('queue-all')).toHaveCount(0);
	await expect(page.getByTestId('queue-line')).toHaveCount(0);
	await expect(page.getByTestId('back-link')).toBeVisible();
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
	// R44: drawn in the page right under the header (below Call), not over the queue bar…
	await expect(bar(page)).toBeVisible();
	const barBox = (await bar(page).boundingBox())!;
	const drawn = (await offline.boundingBox())!;
	const callBox = (await call.boundingBox())!;
	expect(drawn.y).toBeGreaterThanOrEqual(barBox.y + barBox.height - 1);
	expect(drawn.y).toBeGreaterThanOrEqual(callBox.y + callBox.height - 1);
	// …and in the page right after the header: from Call, Tab reaches Reconnect before anything
	// else on the page (the header's Log outcome and menu first), and never passes through the queue bar.
	await call.focus();
	let reached = false;
	for (let i = 0; i < 8 && !reached; i++) {
		await page.keyboard.press('Tab');
		const at = await page.evaluate(() => {
			const el = document.activeElement as HTMLElement | null;
			return { id: el?.dataset.testid ?? '', inQueue: !!el?.closest('[data-testid="queue-bar"], [data-testid="queue-column"]') };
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

test('a call survives a click in the queue list and Save and next; the call card announces states, not seconds (A11Y-4)', async ({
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
	await openList(page);
	await expect(rows(page).first()).toHaveAttribute('data-id', ids[0]);
	await expect(rows(page).first()).toHaveAttribute('aria-current', 'true');
	await closeList(page);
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

	// A click on another lead in the list: the card stays, on the same call.
	await openList(page);
	await rowOf(page, ids[1]).click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[1]}\\?queue=today$`));
	await expect(card).toContainText('On call');
	await expect(card).toContainText(name);
	// Always back to Today in the calling layout, not to the lead before.
	await expect(page.getByTestId('queue-back')).toHaveText(/Today/);
	await expect(page.getByTestId('queue-back')).toHaveAttribute('href', '/sales/today');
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
	await openList(page);
	await expect(rowOf(page, ids[1])).toHaveAttribute('data-done', 'true');
	await closeList(page);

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
	// The reason may be followed, in the same line, by the way to the call it waits for ("Open Anita").
	const start = new RegExp(`^${reason}`);
	await expect(shown).toHaveText(start);
	await expect(call).toHaveAttribute('aria-describedby', (await shown.getAttribute('id'))!);
	await expect(call).toHaveAccessibleDescription(start);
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

test('an unsaved outcome is not lost by moving on: the lead keeps it waiting, the next Call says why', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	await page.goto(`/sales/people/${ids[0]}?queue=today`);
	await hydrated(page);
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	// With the outcome waiting the bar steps back: no list, no Skip (Save and next is the way on).
	await expect(page.getByTestId('queue-all')).toHaveCount(0);
	await expect(page.getByTestId('queue-skip')).toHaveCount(0);
	// The rep moves on without saving (the address of the next lead; the waiting outcome is kept in
	// this browser).
	await page.goto(`/sales/people/${ids[1]}?queue=today`);
	await hydrated(page);
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[1]}\\?queue=today$`));
	await openList(page);
	await expect(rowOf(page, ids[0])).toContainText('No outcome yet');
	await closeList(page);
	await expectGreyedWithReason(page, 'Wrap up the last call first');
	// An outcome logged by hand on this lead (Save and next) leaves the other lead's waiting.
	await page.getByTestId('log-outcome').click();
	const byHand = page.getByTestId('outcome-form');
	await byHand.getByTestId('status-CB').click();
	await byHand.getByTestId('chip-3 days').click();
	await byHand.getByTestId('wrapup-save').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[2]}\\?queue=today$`));
	await openList(page);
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
	await openList(page);
	await expect(rowOf(page, last)).toHaveAttribute('aria-current', 'true');
	await expect(column(page).locator('[data-done="false"]')).toHaveCount(1);
	await closeList(page);
	await expect(page.getByTestId('queue-last')).toHaveCount(0);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-save').click();
	await expect(form).toHaveCount(0);
	// The page stays on the last lead; the line under the bar says so and leads back to Today.
	await expect(page).toHaveURL(new RegExp(`/sales/people/${last}\\?queue=today$`));
	const done = page.getByTestId('queue-last');
	await expect(done).toContainText('That was the last one for today.');
	await openList(page);
	await expect(rowOf(page, last)).toHaveAttribute('data-done', 'true');
	await closeList(page);
	await done.getByRole('link', { name: 'Back to Today' }).click();
	await expect(page).toHaveURL(/\/sales\/today$/);
});

test('the open lead no longer in the list: the page says so and Save and next goes to the first lead not done', async ({ page, browser }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	await page.goto(`/sales/people/${ids[1]}?queue=today`);
	await hydrated(page);
	await openList(page);
	await expect(rowOf(page, ids[1])).toHaveAttribute('aria-current', 'true');
	await closeList(page);
	// Meanwhile the sales manager moves the lead to another SDR in another tab: it leaves this
	// SDR's Today. (A status set by hand would now count as a call and keep it listed as done.)
	const ctx = await localContext(browser);
	const other = await ctx.newPage();
	await signInAs(other, f.lead.email);
	const set = await other.request.post('/api/sales/people/bulk', {
		data: { ids: [ids[1]], change: { kind: 'owner', user_id: f.rep_b.id } }
	});
	expect(set.ok(), await set.text()).toBeTruthy();
	await ctx.close();
	await expect(page.getByTestId('queue-gone')).toHaveText("This lead is no longer in today's list.", { timeout: 15_000 });
	await openList(page);
	await expect(rowOf(page, ids[1])).toHaveCount(0);
	await closeList(page);
	await expect(count(page)).toHaveCount(0);
	// The lead is another SDR's now, so this one cannot log an outcome on it: Next goes to the
	// first lead not done.
	await page.getByTestId('queue-skip').first().click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${ids[0]}\\?queue=today$`));
	await openList(page);
	await expect(rowOf(page, ids[0])).toHaveAttribute('aria-current', 'true');
});

test('the sidebar no longer folds by itself under 1,500 px when a lead is opened from Today (the queue is a bar)', async ({ page }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, f.rep_a.email);
	const ids = await todayIds(page);
	await page.goto('/sales/today');
	await hydrated(page);
	expect(await sidebarFolded(page)).toBe(false);
	await page.goto(`/sales/people/${ids[0]}?queue=today`);
	await hydrated(page);
	await expect(bar(page)).toBeVisible();
	// The menu keeps its words beside the bar; give a fold the time it would have taken.
	await page.waitForTimeout(500);
	expect(await sidebarFolded(page)).toBe(false);
	await expect(mainNav(page).getByRole('link', { name: itemName('Today') })).toBeVisible();
	// Leaving the lead for Today changes nothing either; the person's own fold was never touched.
	await goTo(page, 'Today');
	expect(await sidebarFolded(page)).toBe(false);
	expect(await page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).not.toBe('true');
	// 1,500 px and wider: the bar and the open sidebar side by side.
	await page.setViewportSize({ width: 1600, height: 900 });
	await page.goto(`/sales/people/${ids[0]}?queue=today`);
	await hydrated(page);
	await expect(bar(page)).toBeVisible();
	expect(await sidebarFolded(page)).toBe(false);
});

for (const width of [1366, 390]) {
	test(`the calling layout has no accessibility violations at ${width} px`, async ({ page }) => {
		await page.setViewportSize({ width, height: width > 400 ? 768 : 844 });
		await signInAs(page, f.rep_a.email);
		const ids = await todayIds(page);
		await page.goto(`/sales/people/${ids[1]}?queue=today`);
		await hydrated(page);
		await expect(bar(page)).toBeVisible();
		const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
	});
}

// R44 (as moved by screen review 07, ruling 2): the call card stands in the lead's header beside
// Call, the queue's list open or closed. Never over an outcome choice or Save.
for (const size of [
	{ width: 1366, height: 768 },
	{ width: 1280, height: 720 },
	{ width: 1920, height: 1080 }
]) {
	test(`R44: at ${size.width}x${size.height} the call card is never over an outcome choice or Save, the queue list open or closed`, async ({ page, request }) => {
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

		const frames = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
		const check = async (state: string) => {
			await page.evaluate(() => window.scrollTo(0, 0));
			await frames();
			const choices = form.getByTestId('status-picker').getByRole('button');
			await expect(choices.nth(5), state).toBeVisible(); // the statuses are read when the form opens
			const n = Math.min(6, await choices.count());
			expect(n, state).toBeGreaterThanOrEqual(6);
			// The first screen shows the first choice uncovered, without scrolling.
			expect(await coveredBy(choices.first()), `${state}: choice 1 on the first screen`).toBe('');
			// Every quick choice (1 to 6), scrolled to, is not under the card. Since the call card has a
			// row of its own under the name (UI audit, 23 Dec), 1280x720 no longer shows all six on the
			// first screen: the panel's middle scrolls, as it is meant to, and the card stays above it.
			for (let i = 0; i < n; i++) {
				await choices.nth(i).scrollIntoViewIfNeeded();
				await frames();
				expect(await reachable(choices.nth(i)), `${state}: choice ${i + 1}`).toBe(true);
			}
			// Save, scrolled to, is not under the card.
			const save = form.getByTestId('wrapup-save');
			await save.scrollIntoViewIfNeeded();
			await frames();
			expect(await reachable(save), `${state}: Save`).toBe(true);
			// The card's own buttons can be pressed.
			expect(await reachable(card.getByTestId('call-hang-up')), `${state}: Hang up`).toBe(true);
		};

		// Screen review 07 (ruling 2): the card stands in the lead's header, beside Call, not at the
		// queue column's foot. The outcome panel pins below it, so it is never over a choice or Save.
		const inHead = async (state: string) => {
			const c = (await card.boundingBox())!;
			const callBtn = (await page.getByTestId('call-main').boundingBox())!;
			// The outcome card stands at the top of Activity (16 Dec; the History before).
			const aside = (await page.getByTestId('outcome-form').boundingBox())!;
			expect(c.y, `${state}: in the header, above the outcome panel's choices`).toBeLessThan(aside.y + 1);
			expect(c.y + c.height, `${state}: clear of the outcome panel`).toBeLessThanOrEqual(aside.y + 1);
			expect(Math.abs(c.y - callBtn.y), `${state}: beside Call`).toBeLessThan(callBtn.height * 3);
			// Mute, Keypad and Hang up are in one row.
			const ys = await Promise.all(['Mute', 'Keypad', 'Hang up'].map(async (n) => (await card.getByRole('button', { name: n }).boundingBox())!.y));
			expect(Math.max(...ys) - Math.min(...ys), `${state}: one row`).toBeLessThan(2);
		};
		// The card is not in the queue bar.
		await expect(bar(page)).toBeVisible();
		expect(await card.evaluate((e) => !!e.closest('[data-testid="queue-bar"]'))).toBe(false);
		await inHead('list closed');
		await check('list closed');

		// The list open (the bar is busy while an outcome waits, so only when it offers the list):
		// its last row can be brought into reach, and the card keeps its place in the header.
		await page.evaluate(() => window.scrollTo(0, 0));
		if (await page.getByTestId('queue-all').count()) {
			await openList(page);
			const last = rows(page).last();
			await last.scrollIntoViewIfNeeded();
			expect(await reachable(last), 'last queue row').toBe(true);
			await inHead('list open');
			await closeList(page);
		}
		await page.getByTestId('call-hang-up').click();
	});
}


// Round 7 (6.1): at 1280x720 the lead's two columns become one (the lead is under 1000 px) and the
// outcome card opened under the brief, below the fold. In one column it now stands above the brief
// while it is open: from "Call from my phone" (the way reps call) its choices and Save are on the
// first screen, at 1366x768 (two columns, the card at the top of Activity) too.
for (const size of [
	{ width: 1280, height: 720 },
	{ width: 1366, height: 768 }
]) {
	test(`round 7: at ${size.width}x${size.height} "Call from my phone" opens the outcome with its choices and Save in view`, async ({ page }) => {
		await page.setViewportSize(size);
		await noDialler(page);
		await signInAs(page, f.rep_a.email);
		const ids = await todayIds(page);
		await page.goto(`/sales/people/${ids[0]}?queue=today`);
		await hydrated(page);
		await page.getByTestId('call-main').click();
		const form = page.getByTestId('outcome-form');
		await expect(form).toBeVisible();
		const answered = form.getByTestId('toggle-connected');
		const missed = form.getByTestId('toggle-no-answer');
		const save = form.getByTestId('wrapup-save');
		for (const l of [answered, missed, save]) {
			await expect(l).toBeInViewport({ ratio: 1 });
			expect(await reachable(l)).toBe(true);
		}
		// One column: the card comes before the brief.
		const card = (await form.boundingBox())!;
		const brief = (await page.locator('#brief-call-h').boundingBox())!;
		if (size.width === 1280) expect(card.y).toBeLessThan(brief.y);
		// A choice made: Save is still in view.
		await missed.click();
		await expect(save).toBeInViewport({ ratio: 1 });
		expect(await reachable(save)).toBe(true);
	});

	// tc #5 (round 7): Log outcome's room is kept while the card is open, so the header row never
	// jumps a line as it opens and closes.
	test(`round 7: at ${size.width}x${size.height} the header keeps its height when Log outcome opens and closes`, async ({ page }) => {
		await page.setViewportSize(size);
		await signInAs(page, f.rep_a.email);
		const mine = f.people.find((p) => p.owner_id === f.rep_a.id)!;
		await page.goto(`/sales/people/${mine.id}`);
		await hydrated(page);
		const head = page.locator('[data-testid="lead-page"] > header');
		const before = { head: (await head.boundingBox())!.height };
		// In the page, not the window (the open card may be scrolled into view).
		const callAt = async () => (await page.getByTestId('call-main').boundingBox())!.y + (await page.evaluate(() => window.scrollY));
		const callY = await callAt();
		await page.getByTestId('log-outcome').click();
		const form = page.getByTestId('outcome-form');
		await expect(form).toBeVisible();
		await expect(page.getByTestId('log-outcome')).toHaveCount(0);
		expect(Math.abs((await head.boundingBox())!.height - before.head), 'open').toBeLessThan(1);
		// Call stays on the name's row: the kept room is Log outcome's own width.
		expect(Math.abs((await callAt()) - callY), 'Call on its row').toBeLessThan(1);
		await form.getByTestId('outcome-close').first().click();
		await expect(form).toHaveCount(0);
		await expect(page.getByTestId('log-outcome')).toBeVisible();
		expect(Math.abs((await head.boundingBox())!.height - before.head), 'closed').toBeLessThan(1);
	});
}
