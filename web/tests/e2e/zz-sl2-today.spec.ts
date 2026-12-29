/** TEMPORARY (29 Dec): Today's header, the pills and the waiting call at the small-laptop sizes.
 *  Fails on purpose at the end so the shots upload. Deleted before the branch is done. */
import { expect, test } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

const SIZES = [
	[1093, 615],
	[1280, 720],
	[1366, 768],
	[1536, 864]
];

test('zz shots: Today, the pills, the waiting call', async ({ page, context, request }, info) => {
	test.setTimeout(240_000);
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			if ((e.target as HTMLElement).closest('a[href^="tel:"]')) e.preventDefault();
		});
	});
	await signInAs(page, f.rep_a.email);
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const today = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
	for (const p of mine.slice(0, 3)) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: today } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	const hydrated = () => page.locator('html[data-hydrated]').waitFor();
	const shot = async (name: string) => {
		const s = page.viewportSize()!;
		await page.waitForTimeout(500);
		await page.screenshot({ path: info.outputPath(`${name}__${s.width}x${s.height}.png`) });
	};
	const every = async (name: string, path: string) => {
		for (const [width, height] of SIZES) {
			await page.setViewportSize({ width, height });
			await page.goto(path);
			await hydrated();
			await shot(name);
		}
	};
	await every('today', '/sales/today');
	await every('leads', '/sales/people');
	await page.setViewportSize({ width: 1093, height: 615 });
	await page.getByTestId('needs-email-pill').click();
	await shot('list');
	await page.keyboard.press('Escape');
	// A call with no outcome yet: Today's line, and the sidebar's pill elsewhere.
	await page.goto(`/sales/people/${mine[0].id}`);
	await hydrated();
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	await every('unlogged', '/sales/companies');
	for (const [width, height] of SIZES) {
		await page.setViewportSize({ width, height });
		await page.goto('/sales/today');
		await hydrated();
		await shot('today-waiting');
	}
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/sales/today');
	await hydrated();
	await shot('phone-today');
	await page.goto('/sales/people');
	await hydrated();
	await shot('phone-leads');
	await page.context().clearCookies();
	await signInAs(page, f.lead.email);
	await every('empty', '/sales/today');
	expect(false).toBe(true);
});
