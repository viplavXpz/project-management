/**
 * Sales CRM lane C: calling in the browser (design §8.1, §8.3). Written in Wave 1, run in Wave 2.
 *
 * The provider is the API's scripted fake (`POST /api/dev/sales/calls/fake`), and Exotel's
 * browser SDK is replaced before the page loads by a stand-in that registers at once and lets
 * the test ring the phone (`window.__ring`). Specs that need another lane's screens (the phone
 * menu and the wrap-up card of lane A, the person page's tabs) carry `@integration`.
 */
import { expect, test, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
});

/** The fake provider: script what it says next. */
async function fake(request: APIRequestContext, body: Record<string, unknown>) {
	const res = await request.post(`${API}/api/dev/sales/calls/fake`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
	return res.json();
}

/** Switch calling on for a rep (set up at the fake provider). */
async function callingOn(request: APIRequestContext, userId: string) {
	await fake(request, { action: 'enable', user_id: userId });
}

/** Exotel's SDK, replaced: registers at once; `window.__ring(sid, number)` rings the phone. */
async function fakeSoftphone(page: Page) {
	await page.addInitScript(() => {
		type Cb = (o: { callSid?: string }, event: string, phone?: string) => void;
		const w = window as unknown as Record<string, unknown>;
		let onCall: Cb = () => {};
		const call = {
			Answer: () => setTimeout(() => onCall({}, 'connected'), 50),
			Hangup: () => setTimeout(() => onCall({}, 'callEnded'), 50),
			Mute: () => {},
			UnMute: () => {},
			sendDTMF: () => {}
		};
		class ExotelWebClient {
			initWebrtc(_a: unknown, reg: (s: string) => void, c: Cb) {
				onCall = c;
				setTimeout(() => reg('registered'), 50);
				return true;
			}
			DoRegister() {
				return true;
			}
			UnRegister() {}
			getCall() {
				return call;
			}
		}
		w.exotelSDK = { ExotelWebClient };
		w.__ring = (sid: string, number: string) => onCall({ callSid: sid }, 'incoming', number);
	});
}

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** The id of the newest call on the open person's page. The card shows before the server has
 *  recorded the call, so this waits for it (a slow machine otherwise reads an empty list). */
async function firstCallId(page: Page): Promise<string> {
	let id: string | undefined;
	await expect
		.poll(async () => {
			id = await page.evaluate(async () => {
				const r = await fetch('/api/sales/people/' + location.pathname.split('/').pop() + '/calls');
				if (!r.ok) return undefined;
				return ((await r.json()) as { calls: { id: string }[] }).calls[0]?.id;
			});
			return id;
		})
		.toBeTruthy();
	return id as string;
}

function anitaOf(f: SalesFixture) {
	const p = f.people.find((x) => x.owner_id === f.rep_a.id);
	if (!p) throw new Error('rep A has people');
	return p;
}

test('a rep with calling on sees the dock Ready, and a second tab says it is not the phone', async ({
	page,
	context,
	request
}) => {
	const f = await salesFixture(request);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	const dock = page.getByTestId('phone-dock');
	await expect(dock).toContainText('Ready');
	const second = await context.newPage();
	await fakeSoftphone(second);
	await second.goto(`${WEB}/sales/today`);
	await hydrated(second);
	await expect(second.getByTestId('phone-dock')).toContainText('This tab is not your phone');
	// The first tab closes: the second becomes the phone.
	await page.close();
	await expect(second.getByTestId('phone-dock')).toContainText('Ready');
});

test('a rep without calling sees "Call from my phone" and no dock @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toHaveCount(0);
	await page.getByRole('button', { name: anita.phone }).click();
	await expect(page.getByRole('menuitem', { name: /Call from my phone/ })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: /^Call$/ })).toHaveCount(0);
});

test('Call from the menu, hang up, and the wrap-up opens with No answer @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Ready');
	// A row click never rings anyone: only the menu item does.
	await page.getByRole('button', { name: anita.phone }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	await expect(card).toContainText(anita.name);
	// Exotel rings our own leg: the phone answers it by itself.
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(card).toContainText('On call');
	const callId = await firstCallId(page);
	await fake(request, { action: 'details', call_id: callId, status: 'no-answer', talk_s: 0, duration_s: 20 });
	await page.getByTestId('call-hang-up').click();
	await expect(card).toContainText(/Checking result|Call ended/);
	await expect(page.getByText(/No answer · .*Anita/)).toBeVisible({ timeout: 15_000 });
});

test('leaving the sales area mid-call keeps the call card @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Ready');
	await page.getByRole('button', { name: anita.phone }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	// Account settings, outside /sales: the call and the dock stay.
	await page.getByTestId('account').click();
	await page.getByRole('menuitem', { name: 'Settings' }).click();
	await expect(page).toHaveURL(/\/settings\//);
	await expect(card).toBeVisible();
	await expect(card).toContainText(anita.name);
	await expect(page.getByTestId('phone-dock')).toBeVisible();
});

test('an incoming ring shows the caller name', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Ready');
	// Exotel's flow asks who rings: rep A, Anita's owner. Then the invitation reaches the phone.
	await fake(request, { action: 'incoming', call_sid: 'in-e2e-1', from: anita.phone });
	await page.evaluate(
		(n) => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('in-e2e-1', n),
		anita.phone
	);
	const card = page.getByTestId('incoming-card');
	await expect(card).toBeVisible();
	await expect(page.getByTestId('incoming-name')).toHaveText(anita.name);
	await expect(card.getByRole('button', { name: 'Answer' })).toBeVisible();
	await expect(card.getByRole('button', { name: 'Decline' })).toBeVisible();
});

test('the Calls tab plays a recording @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Ready');
	const url = 'https://recordings.exotel.example/e2e.mp3';
	await fake(request, { action: 'recording', url });
	await page.getByRole('button', { name: anita.phone }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(page.getByTestId('call-card')).toContainText('On call');
	const callId = await firstCallId(page);
	await fake(request, {
		action: 'details',
		call_id: callId,
		status: 'completed',
		talk_s: 30,
		duration_s: 40,
		recording_url: url
	});
	await page.getByTestId('call-hang-up').click();
	// The wrap-up card opens over the page: shrink it to its pill (Escape in the card) to reach
	// the tabs behind it.
	const wrap = page.getByTestId('wrapup-card');
	await expect(wrap).toBeVisible({ timeout: 15_000 });
	await wrap.locator('h2').press('Escape');
	await expect(wrap).toBeHidden();
	await page.getByRole('tab', { name: 'Calls' }).click();
	await expect(page.getByTestId('calls-tab')).toContainText('Answered');
	await page.getByRole('button', { name: 'Play' }).click({ timeout: 30_000 });
	await expect(page.getByTestId('call-recording')).toBeVisible();
});

/** A tap anywhere along the middle of `l` (start, centre, end) lands on `l` itself. */
async function reachable(l: Locator): Promise<boolean> {
	return l.evaluate((el) => {
		const r = el.getBoundingClientRect();
		const y = r.top + r.height / 2;
		return [r.left + Math.min(12, r.width / 2), r.left + r.width / 2, r.right - Math.min(12, r.width / 2)].every((x) => {
			const hit = document.elementFromPoint(x, y);
			return !!hit && (hit === el || el.contains(hit));
		});
	});
}

test('at phone width the dock keeps clear of the page, the wrap-up card and dialogs @integration', async ({ page, request }) => {
	// QA I3: the Ready pill sat over a name in Today, the card's "WhatsApp instead", and the
	// Cancel of the meeting dialog.
	await page.setViewportSize({ width: 390, height: 844 });
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await page.route('tel:*', (r) => r.abort());
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	const dock = page.getByTestId('phone-dock');
	await expect(dock).toContainText('Ready');
	// Any row brought into view (as the keyboard or a link does) stands clear of the dock, and so
	// does the end of the page.
	const rows = page.getByTestId(/today-row/);
	await expect(rows.nth(3)).toBeVisible();
	for (const row of [rows.nth(1), rows.nth(3), rows.last()]) {
		await row.evaluate((el) => el.scrollIntoView({ block: 'end' }));
		expect(await reachable(row)).toBe(true);
	}
	await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
	expect(await reachable(rows.last())).toBe(true);

	// A dialog is above the dock.
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await page.getByTestId('book-meeting').first().click();
	await expect(page.getByRole('dialog', { name: 'Book a meeting' })).toBeVisible();
	expect(await reachable(dock)).toBe(false);
	await page.keyboard.press('Escape');
	await expect(page.getByRole('dialog', { name: 'Book a meeting' })).toHaveCount(0);

	// The wrap-up card is above the dock: every one of its buttons can be pressed.
	await page.getByTestId('phone-menu').first().click();
	await page.getByRole('menuitem', { name: 'Call from my phone' }).click();
	const card = page.getByTestId('wrapup-card');
	await expect(card).toBeVisible();
	for (const id of ['wrapup-save', 'call-again', 'whatsapp-instead', 'call-back-on']) {
		const b = card.getByTestId(id);
		await b.scrollIntoViewIfNeeded();
		expect(await reachable(b), id).toBe(true);
	}
});
