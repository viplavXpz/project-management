/**
 * Sales CRM lane C: calling in the browser (design §8.1, §8.3). Written in Wave 1, run in Wave 2.
 *
 * The provider is the API's scripted fake (`POST /api/dev/sales/calls/fake`), and Exotel's
 * browser SDK is replaced before the page loads by a stand-in that registers at once and lets
 * the test ring the phone (`window.__ring`). Specs that need another lane's screens (the phone
 * menu and the wrap-up card of lane A, the person page's tabs) carry `@integration`.
 */
import { expect, test, type Page } from '@playwright/test';
import { callingOn, fake, fakeSoftphone } from './calls';
import { moreSheet, openMore, openSettings } from './nav';
import { reachable } from './reach';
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
	await expect(dock).toContainText('Phone ready');
	const second = await context.newPage();
	await fakeSoftphone(second);
	await second.goto(`${WEB}/sales/today`);
	await hydrated(second);
	await expect(second.getByTestId('phone-dock')).toContainText('Phone in another tab');
	// The first tab closes: the second becomes the phone.
	await page.close();
	await expect(second.getByTestId('phone-dock')).toContainText('Phone ready');
});

test('a rep without calling sees "Call from my phone" and no dock @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toHaveCount(0);
	await page.getByRole('button', { name: `Options for ${anita.phone}` }).click();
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
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
	// A row click never rings anyone: only the menu item does.
	await page.getByRole('button', { name: `Options for ${anita.phone}` }).click();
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
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
	await page.getByRole('button', { name: `Options for ${anita.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	// Settings, outside /sales: the call and the dock stay.
	await openSettings(page);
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
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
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

test('the Calls filter in Activity plays a recording @integration', async ({ page, request }) => {
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
	const url = 'https://recordings.exotel.example/e2e.mp3';
	await fake(request, { action: 'recording', url });
	await page.getByRole('button', { name: `Options for ${anita.phone}` }).click();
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
	// The outcome form opens in the page by itself, with focus in it; Activity sits under it.
	const wrap = page.getByTestId('outcome-form');
	await expect(wrap).toBeVisible({ timeout: 15_000 });
	// Activity lists a call once its outcome is saved (one history, no separate call list): answer it.
	await wrap.getByTestId('status-CB').click();
	await wrap.getByTestId('chip-3 days').click();
	await wrap.getByTestId('wrapup-save').click();
	await expect(wrap).toHaveCount(0);
	await page.getByTestId('activity-filter').click();
	await page.getByRole('option', { name: /^Calls/ }).click();
	await expect(page.getByTestId('activity')).toContainText('Answered');
	await page.getByTestId('call-play').click({ timeout: 30_000 });
	await expect(page.getByTestId('call-recording')).toBeVisible();
});

test('at phone width the phone state is in More, not over the page, and the outcome sheet is reachable @integration', async ({ page, request }) => {
	// QA I3: the Ready pill sat over a name in Today, the card's "WhatsApp instead", and the
	// Cancel of the meeting dialog. It lived in the top bar; with the sidebar shell it is the first
	// row of More on a phone (ruling R28).
	await page.setViewportSize({ width: 390, height: 844 });
	const f = await salesFixture(request);
	const anita = anitaOf(f);
	await callingOn(request, f.rep_a.id);
	await fakeSoftphone(page);
	await page.route('tel:*', (r) => r.abort());
	// Opening a short Today asks for fresh leads; the top-up's reload ("+6 new leads added") could
	// move the rows while each is scrolled into view and checked. Only where they stand is checked
	// here: Today's own tests cover the top-up.
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await openMore(page);
	const dock = moreSheet(page).getByTestId('phone-dock');
	await expect(dock).toContainText('Phone ready');
	await page.keyboard.press('Escape');
	await expect(moreSheet(page)).toHaveCount(0);
	// Any row brought into view stands clear of it, and so does the end of the page.
	const rows = page.getByTestId(/today-row/);
	await expect(rows.nth(3)).toBeVisible();
	for (const row of [rows.nth(1), rows.nth(3), rows.last()]) {
		await row.evaluate((el) => el.scrollIntoView({ block: 'end' }));
		expect(await reachable(row)).toBe(true);
	}

	// A dialog is above the page: Book meeting from the "…" menu.
	await page.goto(`/sales/people/${anita.id}`);
	await hydrated(page);
	await page.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: 'Book meeting' }).click();
	await expect(page.getByRole('dialog', { name: 'Book a meeting' })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.getByRole('dialog', { name: 'Book a meeting' })).toHaveCount(0);

	// After a call the outcome opens as a sheet over the page: every one of its buttons can be pressed.
	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await expect(card).toBeVisible();
	await card.getByTestId('toggle-no-answer').click();
	for (const id of ['wrapup-save', 'call-again', 'whatsapp-instead', 'call-back-on']) {
		const b = card.getByTestId(id);
		await b.scrollIntoViewIfNeeded();
		expect(await reachable(b), id).toBe(true);
	}
});
