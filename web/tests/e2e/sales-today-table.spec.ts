/**
 * Today as a sectioned table (sales tables, Lane E): the sections as group rows in Today's order,
 * a filter that keeps the sections, the Call column last and always there, an edited row that stays
 * in place marked "updated", the calling layout's queue bar that keeps following the WHOLE list under a
 * filter, and Today's phone rows at 390 px. Written 13 Dec, not run: the filter cases need the
 * server of Lane A (the `f` parameter on `GET /api/sales/today`).
 */
import { expect, test, type Page } from '@playwright/test';
import { localContext, localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { uxWorld } from './ux-world';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

const hydrated = (page: Page) => page.locator('html[data-hydrated]').waitFor();
const headings = (page: Page) => page.locator('[role="grid"] .section');
// The name only: the row may also carry a mark ("Next up", "updated") on a second line.
const rowNames = async (page: Page) => (await page.locator('[data-testid="table-row"] [data-col="name"]').allInnerTexts()).map((t) => t.split('\n')[0].trim());

/**
 * A reload with an outcome waiting takes the rep to that lead once (the wrap-up host), so Today is
 * reached from the lead's page without a reload, as a rep would: through the menu, outcome still waiting.
 */
async function toTodayInTheApp(page: Page, waitingId: string) {
	void waitingId;
	// The menu's Today link. On a phone the lead's own action bar stands where the app's menu was, and
	// the outcome sheet covers the page, so Back to Leads (a client-side move: the outcome still waits)
	// is followed without a pointer, and the menu is there.
	if ((await page.locator('a[href="/sales/today"]').count()) === 0) {
		await page.evaluate(() => document.querySelector<HTMLAnchorElement>('[data-testid="back-link"]')?.click());
		await page.locator('a[href="/sales/today"]').first().waitFor({ state: 'attached' });
	}
	await page.evaluate(() => document.querySelector<HTMLAnchorElement>('a[href="/sales/today"]')?.click());
	await expect(page).toHaveURL(/\/sales\/today/);
	await hydrated(page);
}

/** The rep's today (their day is India's): after 18:30 UTC the UTC date is yesterday there, and
 *  "today" then read "1 day late". */
function repToday(): string {
	return new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
}

/** Rep A's leads, and the first one set to come back today (so Today has two sections). */
async function twoSections(page: Page) {
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const due = mine[0];
	const today = repToday();
	const set = await page.request.post(`/api/sales/people/${due.id}/status`, { data: { code: 'CB', follow_up_on: today } });
	expect(set.ok(), await set.text()).toBeTruthy();
	return { mine, due };
}

test('Today is one table: the sections are group rows in Today\'s order, and there is no sort', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	const { due } = await twoSections(page);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('data-table')).toBeVisible();
	await expect(headings(page)).toHaveText([/^Priority 1$/, /^New leads \d+$/]);
	// Rule C (23 Dec 2026): Status stands where Why now stood, and the reason sits under the name.
	const cols = await page.locator('[role="columnheader"][data-col]').evaluateAll((hs) => hs.map((h) => h.getAttribute('data-col')));
	expect(cols.slice(0, 4)).toEqual(['name', 'company', 'status', 'last_note']);
	await expect(page.locator('[role="columnheader"][data-col="why_now"]')).toHaveCount(0);
	const dueRow = page.getByTestId('table-row').first();
	await expect(dueRow.locator('[data-col="status"]')).toContainText(/Call back/i);
	const name = dueRow.locator('[data-col="name"] a');
	const why = dueRow.locator('[data-col="name"] [data-testid="row-reason"]');
	// Under Priority "Today" only repeats the group (29 Dec); what adds something stays.
	await expect(why).toHaveCount(0);
	const detail = (await (await page.request.get(`/api/sales/people/${due.id}`)).json()) as { updated_at: string };
	const patched = await page.request.patch(`/api/sales/people/${due.id}`, {
		data: { updated_at: detail.updated_at, follow_up_on: repToday(), waiting_for: 'A reply to my email' }
	});
	expect(patched.ok(), await patched.text()).toBeTruthy();
	await page.reload();
	await hydrated(page);
	await expect(why).toHaveText(/^waiting for /);
	const [n, w] = [(await name.boundingBox())!, (await why.boundingBox())!];
	expect(w.y, 'the reason is under the name').toBeGreaterThanOrEqual(n.y + n.height - 1);
	expect(Math.abs(w.x - n.x), 'and lines up with it').toBeLessThanOrEqual(1);
	expect(await why.evaluate((e) => getComputedStyle(e).color)).not.toBe(await name.evaluate((e) => getComputedStyle(e).color));
	// No heading sorts: the order is what tells a rep who to call next.
	await expect(page.locator('[role="grid"] [aria-sort]')).toHaveCount(0);
	await expect(page.getByTestId('today-progress')).toBeVisible();
});

test('the Call column is last and always shown, whatever columns are chosen', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	const first = page.getByTestId('table-row').first();
	await expect(first.locator('[role="gridcell"]').last().getByTestId('row-call')).toBeVisible();
	await expect(first.getByTestId('row-call')).toHaveAttribute('href', /\/sales\/people\/[0-9a-f-]+\?call=1&queue=today$/);
	await expect(first.locator('[data-col="name"] a')).toHaveAttribute('href', /\?queue=today$/);
	// Hide every optional column: the Call button is still there, and still last.
	await page.getByTestId('columns-button').click();
	for (const name of ['Company', 'Job title', 'Status', 'Last note', 'Their time']) {
		await page.getByRole('checkbox', { name }).uncheck();
	}
	await page.keyboard.press('Escape');
	await expect(page.getByTestId('table-row').first().locator('[role="gridcell"]').last().getByTestId('row-call')).toBeVisible();
});

test('a filter keeps the sections, and says Save and next still follows the whole list', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	const { mine, due } = await twoSections(page);
	const mate = mine.find((p) => p.id !== due.id && p.company_id === due.company_id);
	test.skip(!mate, 'the fixture has no second lead of that company for rep A');
	const company = f.companies.find((c) => c.id === due.company_id)!.name;
	await page.goto(`/sales/today?f=${encodeURIComponent(`company:contains:${company}`)}`);
	await hydrated(page);
	await expect(page.getByTestId('filters-button')).toContainText('1');
	await expect(headings(page)).toHaveText([/^Priority \d+$/, /^New leads \d+$/]);
	await expect(page.getByTestId('whole-list-note')).toContainText('Save and next still follows the whole list');
	// Taking the filter off takes the line away.
	await page.getByRole('button', { name: /Clear filters/ }).first().click();
	await expect(page.getByTestId('whole-list-note')).toHaveCount(0);
});

test('a cell edited here stays in place, marked "updated"', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	// Opening a short Today asks for fresh leads; the top-up runs in the background and its live hint
	// redraws the list with them ("+6 new leads added") at a moment the test does not choose, often
	// after the list below is taken. Only the edit is measured here: Today's own tests cover the top-up.
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/today');
	await hydrated(page);
	const before = await rowNames(page);
	// Job title is not in Today's default columns (Name, Company, Status, Last note, Call): show it first.
	await page.getByTestId('columns-button').click();
	await page.getByRole('checkbox', { name: 'Job title' }).check();
	await page.keyboard.press('Escape');
	const row = page.getByTestId('table-row').nth(1);
	const cell = row.locator('[data-col="job_title"]');
	await cell.dblclick();
	const input = cell.getByRole('textbox');
	await input.fill('Head of Buying');
	await input.press('Enter');
	await expect(cell).toContainText('Head of Buying');
	await expect(row.locator('.mark')).toHaveText('updated');
	expect(await rowNames(page)).toEqual(before);
});

test('under a filter the calling layout\'s queue still holds the whole list', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	// Opening Today asks for fresh leads when the day is short; they would land in the list after it
	// is counted (since 15 Dec the unassigned people are shared out one by one). Today's own tests
	// cover the top-up.
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	await signInAs(page, f.rep_a.email);
	const whole = (await (await page.request.get('/api/sales/today')).json()) as { sections: { items: unknown[] }[]; done_today?: unknown[] };
	const ids = new Set<string>();
	for (const s of whole.sections) for (const i of s.items as { person_id: string }[]) ids.add(i.person_id);
	for (const d of (whole.done_today ?? []) as { person_id: string }[]) ids.add(d.person_id);
	const count = ids.size;
	const mine = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	// A name that only one lead has: the filtered table lists one person.
	const name = ((await (await page.request.get(`/api/sales/people/${mine.id}`)).json()) as { name: string }).name;
	await page.goto(`/sales/today?f=${encodeURIComponent(`name:contains:${name}`)}`);
	await hydrated(page);
	await expect(page.getByTestId('whole-list-note')).toBeVisible();
	const requests: string[] = [];
	page.on('request', (r) => r.url().includes('/api/sales/today') && requests.push(r.url()));
	await page.getByTestId('table-row').first().getByTestId('row-call').click();
	// The lead's page takes `call=1` out of the address once it has started the call, so either form is right.
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?(call=1&)?queue=today$/);
	// The bar counts the whole list ("Lead 1 of N"), not the filtered table.
	await expect(page.getByTestId('queue-count')).toHaveText(new RegExp(`^Lead \\d+ of ${count}$`));
	expect(requests.filter((u) => u.includes('f=')), 'the queue reads Today without filters').toEqual([]);
});

test('Today on a phone keeps its two-line rows with a round 44 px Call, under the section headings', async ({ page }) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.rep_a.email);
	await twoSections(page);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('phone-rows').getByRole('heading', { name: 'Priority' })).toBeVisible();
	await expect(page.getByTestId('phone-rows').getByRole('heading', { name: 'New leads' })).toBeVisible();
	// The status beside each name, the same words as the table ("New lead" for a lead nobody qualified).
	await expect(page.getByTestId(/today-row/).first().getByTestId('row-status')).toHaveText(/Call back/i);
	await expect(page.getByTestId(/today-row/).nth(1).getByTestId('row-status')).toHaveText('New lead');
	const row = page.getByTestId(/today-row/).first();
	const call = row.getByTestId('row-call');
	const box = (await call.boundingBox())!;
	expect(box.width).toBeGreaterThanOrEqual(43.99);
	expect(box.width).toBeLessThan(44.5);
	expect(box.height).toBeGreaterThanOrEqual(43.99);
	expect(box.height).toBeLessThan(44.5);
	expect(await call.evaluate((e) => getComputedStyle(e).borderRadius)).toBe('50%');
	await expect(call).toHaveAccessibleName(/^Call \S/);
	expect((await row.boundingBox())!.height, 'two short lines, not a card').toBeLessThanOrEqual(80);
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test('while another call awaits its outcome, Call is greyed on every other row and the banner says why once', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	await page.route('tel:*', (r) => r.abort());
	// Opening a short Today asks for fresh leads; the top-up's reload could move row b out of the
	// drawn rows while it is measured. Only the greyed Call is measured here: Today's own tests
	// cover the top-up.
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	const [a, b] = f.people.filter((p) => p.owner_id === f.rep_a.id);
	await page.goto(`/sales/people/${a.id}`);
	await hydrated(page);
	await page.getByTestId('call-main').click().catch(() => {});
	await toTodayInTheApp(page, a.id);
	const banner = page.getByTestId('outcome-waiting');
	// One sentence, and the header's one way to the call (round 3, ui #23).
	await expect(banner).toHaveText(/has no outcome yet\. Save it before the next call\.$/);
	await expect(banner.getByRole('link')).toHaveCount(0);
	await expect(page.getByTestId('open-outcome')).toHaveAttribute('href', `/sales/people/${a.id}?queue=today`);
	const row = page.locator('[data-testid="table-row"]', { has: page.locator(`a[href*="${b.id}"]`) });
	await expect(row.getByTestId('row-call')).toHaveAttribute('aria-disabled', 'true');
	await expect(row.getByTestId('row-call')).toHaveAttribute('aria-describedby', 'outcome-waiting');
	// One 56 px row (the name and its reason under it): the cell does not grow or overflow.
	expect((await row.boundingBox())!.height).toBeLessThanOrEqual(56.5);
	const cell = (await row.locator('[role="gridcell"]').last().boundingBox())!;
	const btn = (await row.getByTestId('row-call').boundingBox())!;
	expect(btn.x + btn.width).toBeLessThanOrEqual(cell.x + cell.width + 0.5);
});

test('on a phone, while an outcome waits, its line shows once above the list, in view, with Open the outcome', async ({ page }) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.rep_a.email);
	await page.route('tel:*', (r) => r.abort());
	const [a] = f.people.filter((p) => p.owner_id === f.rep_a.id);
	await page.goto(`/sales/people/${a.id}`);
	await hydrated(page);
	await page.getByTestId('call-main').click().catch(() => {});
	await toTodayInTheApp(page, a.id);
	const line = page.getByTestId('outcome-waiting');
	await expect(line).toHaveCount(1);
	await expect(line).toBeInViewport();
	await expect(page.getByTestId('open-outcome')).toHaveAttribute('href', `/sales/people/${a.id}?queue=today`);
	await expect(page.getByTestId('open-outcome')).toBeInViewport();
	// The round Call is hidden on the other rows (the line above says why); the waiting lead keeps its own.
	const other = f.people.filter((p) => p.owner_id === f.rep_a.id).find((p) => p.id !== a.id)!;
	await expect(page.locator('[data-testid^="today-row"]', { has: page.locator(`a[href*="${other.id}"]`) }).getByTestId('row-call')).toHaveCount(0);
});

test('an empty Today says so in the table\'s place, with no grid', async ({ page }) => {
	// The sales lead takes no fresh leads: their own Today is empty.
	await signInAs(page, f.lead.email);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('today-empty')).toHaveText('Nobody is waiting. New leads arrive here as they are given to you.');
	await expect(page.locator('[role="grid"]')).toHaveCount(0);
});

test('a preview edits nothing and asks for no fresh leads', async ({ page, request }) => {
	const world = await uxWorld(request);
	await signInAs(page, world.people.admin.email);
	const started = await page.request.post(`/api/admin/preview/${world.people.rep.id}`);
	expect(started.ok(), await started.text()).toBeTruthy();
	const posts: string[] = [];
	page.on('request', (r) => r.method() === 'POST' && posts.push(r.url()));
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page.getByTestId('preview-banner')).toBeVisible();
	const cell = page.locator('[role="gridcell"][data-col="name"]').first();
	if (await cell.count()) await expect(cell).toHaveAttribute('aria-readonly', 'true');
	await page.waitForTimeout(1000);
	expect(posts.filter((u) => u.includes('/top-up') || u.includes('/api/sales/people'))).toEqual([]);
	await page.request.post('/api/admin/preview/exit');
});

test('an older server that ignores filters: Today says so under the toolbar', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	await page.route((u) => u.pathname === '/api/sales/today' && u.search.includes('f='), async (route) => {
		const plain = await page.request.get('/api/sales/today');
		await route.fulfill({ response: plain });
	});
	await page.goto(`/sales/today?f=${encodeURIComponent('company:contains:zzz')}`);
	await hydrated(page);
	await expect(page.getByTestId('whole-list-note')).toContainText('This server does not filter Today yet');
});

test('a live reload keeps the filter the rep chose', async ({ page, browser }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	await page.goto(`/sales/today?f=${encodeURIComponent('name:contains:a')}`);
	await hydrated(page);
	await expect(page.getByTestId('filters-button')).toContainText('1');
	// The same rep in another tab sets a call-back: Today is read again by the live hint.
	const ctx = await localContext(browser);
	const other = await ctx.newPage();
	await signInAs(other, f.rep_a.email);
	const set = await other.request.post(`/api/sales/people/${mine[mine.length - 1].id}/status`, { data: { code: 'CB', follow_up_on: repToday() } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await ctx.close();
	await page.waitForTimeout(2500);
	await expect(page.getByTestId('filters-button')).toContainText('1');
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	expect(new URL(page.url()).searchParams.getAll('f')).toHaveLength(1);
});

test('a link\'s filter on a value that is not offered keeps its chip and shows nobody, not everyone', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/today?f=${encodeURIComponent('country:any_of:ZZ')}`);
	await hydrated(page);
	await expect(page.getByTestId('filters-button')).toContainText('1');
	await expect(page.getByTestId('table-row')).toHaveCount(0);
});
