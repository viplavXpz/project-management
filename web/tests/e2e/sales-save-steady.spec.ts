/**
 * The lead page's outcome card holds still (23 Dec): the card used to size itself from its own
 * on-screen top on every scroll, so a resize changed the page's height, the browser clamped the
 * scroll, the card's top moved and it resized again. Save moved about 30 px between a press and
 * its release and the click was lost (no save went). The card is now sized from where its column
 * starts in the page, which neither its own size nor the scroll changes.
 *
 * Also the header's place (23 Dec): "Lahore · India" joined the location's first part to the
 * lead's market, as if Lahore were in India. The place is the lead's own location; the market is
 * a label of its own.
 *
 * Google is the API's fake (`SALES_GOOGLE_FAKE=1`); nothing leaves this machine (`localOnly`).
 *
 * From web/:  npx playwright test sales-save-steady
 */
import { expect, test, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { call, connectGoogle, hydrated, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, viewport: { width: 1366, height: 768 } });
test.describe.configure({ timeout: 120_000 });

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

async function setEmail(request: APIRequestContext, personId: string, email: string) {
	const res = await request.post(`${API}/api/dev/sales/google`, { data: { set_email: { person_id: personId, email } } });
	expect(res.status(), await res.text()).toBe(200);
}

/** Save's box over a dozen frames, from the frame after `move` runs (a scroll): it must not move. */
async function expectSteady(page: Page, save: Locator, move: string) {
	const boxes = await save.evaluate(async (el, how) => {
		if (how === 'bit') window.scrollBy(0, 120);
		if (how === 'end') window.scrollTo(0, document.documentElement.scrollHeight);
		const out: { x: number; y: number; w: number; h: number; scroll: number }[] = [];
		for (let i = 0; i < 12; i++) {
			await new Promise((r) => requestAnimationFrame(() => r(null)));
			const r = el.getBoundingClientRect();
			out.push({ x: r.x, y: r.y, w: r.width, h: r.height, scroll: window.scrollY });
		}
		return out;
	}, move);
	const [first] = boxes;
	for (const b of boxes) {
		const moved = Math.max(Math.abs(b.x - first.x), Math.abs(b.y - first.y), Math.abs(b.w - first.w), Math.abs(b.h - first.h));
		expect(moved, `Save moved after the "${move}" scroll: ${JSON.stringify(boxes)}`).toBeLessThanOrEqual(1);
		expect(b.scroll, `the page kept scrolling after the "${move}" scroll: ${JSON.stringify(boxes)}`).toBe(first.scroll);
	}
	// At rest and scrolled a little it is in the window (at the page's end the card may have run
	// out of its column and gone up with it).
	if (move !== 'end') {
		const height = await page.evaluate(() => window.innerHeight);
		expect(first.y + first.h, `Save is in the window after the "${move}" scroll`).toBeLessThanOrEqual(height);
		expect(first.y).toBeGreaterThanOrEqual(0);
	}
}

test('Save holds still when the page scrolls, and its click saves right after "Meeting booked" closes @integration', async ({ page, request }) => {
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await setEmail(request, p.id, 'anita@brightleaf.example');
	await signInAs(page, f.rep_a.email);
	expect(await connectGoogle(page, f.rep_a.email)).toBeNull();
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await expect(page.getByTestId('lead-page')).toBeVisible();

	await page.getByTestId('call-main').click();
	const card = page.getByTestId('outcome-form');
	await expect(card).toBeVisible();
	await card.getByTestId('toggle-connected').click();
	await card.getByTestId('status-CB').click();
	await card.getByTestId('chip-Tomorrow').click();
	await card.getByTestId('wrapup-remark').fill('Wants to see the reel.');
	const save = card.getByTestId('wrapup-save');

	// At rest, at 1366 x 768, Save is in view without scrolling.
	await expectSteady(page, save, 'none');
	// Scrolled a bit, and to the page's end (where a resize used to clamp the scroll): still.
	await expectSteady(page, save, 'bit');
	await expectSteady(page, save, 'end');
	await page.evaluate(() => window.scrollTo(0, 0));

	await card.getByTestId('book-meeting').click();
	const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
	await dialog.getByTestId('meeting-book').click();
	const done = page.getByRole('dialog', { name: 'Meeting booked' });
	await expect(done.getByTestId('meet-link')).toBeVisible();
	await done.getByRole('button', { name: 'Close' }).click();
	// Clicked at once: the click lands and the save goes (the page reloads its data meanwhile).
	const saved = page.waitForResponse((r) => r.request().method() === 'POST' && /\/api\/sales\/people\/[0-9a-f-]{36}\/wrap-up$/.test(new URL(r.url()).pathname));
	await save.click();
	const res = await saved;
	expect(res.status(), await res.text()).toBe(200);
	await expect(card).toHaveCount(0);
	const after = (await call(page, 'GET', `/api/sales/people/${p.id}`)).json as { status: string; meeting_at: string | null };
	expect(after.status).toBe('MS');
	expect(after.meeting_at).not.toBeNull();
});

test("the header's place is the lead's own location, and the market is a label of its own", async ({ page }) => {
	await signInAs(page, f.lead.email);
	const p = f.people[0];
	const now = (await call(page, 'GET', `/api/sales/people/${p.id}`)).json as { updated_at: string; market?: string | null };
	const patched = await call(page, 'PATCH', `/api/sales/people/${p.id}`, { updated_at: now.updated_at, location: 'Lahore, Punjab, Pakistan' });
	expect(patched.status, patched.text).toBe(200);
	if (now.market !== 'india') {
		const moved = await call(page, 'POST', `/api/sales/people/${p.id}/market`, { market: 'india' });
		expect(moved.status, moved.text).toBe(200);
	}
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await expect(page.getByTestId('lead-place')).toHaveText('Lahore, Pakistan');
	await expect(page.getByTestId('lead-market')).toHaveText('India market');
	// Never "Lahore · India": the market is not part of the line under the name.
	await expect(page.getByTestId('page-meta').locator('span', { hasText: /^(India|International)$/ })).toHaveCount(0);
});
