/** TEMPORARY: first-screen shots of Today, Leads, Companies and Numbers at the four small-laptop
 *  sizes. Deleted before the end. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { istDay, setStatus } from './sales-crawl-world';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

const SIZES = [[1093, 615], [1280, 720], [1366, 768], [1536, 864]] as const;

const measure = (page: Page) =>
	page.evaluate(() => {
		const grid = document.querySelector('[data-testid="data-table"] [role="grid"]');
		const g = grid?.getBoundingClientRect();
		const rows = [...document.querySelectorAll('[data-testid="table-row"]')].map((r) => r.getBoundingClientRect());
		return {
			row: rows[0]?.height,
			group: document.querySelector('.srow')?.getBoundingClientRect().height,
			inView: g ? rows.filter((r) => r.bottom <= g.bottom + 1).length : null,
			under: g ? Math.round(innerHeight - g.bottom) : null,
			over: document.documentElement.scrollHeight - innerHeight
		};
	});

test('zz shots of the density', async ({ page, context, request }, info) => {
	test.setTimeout(300_000);
	await localOnly(context);
	await request.post(`${API}/api/test/seed`);
	const f = await salesFixture(request);
	await signInAs(page, f.rep_a.email);
	for (let i = 0; i < 24; i++) {
		const res = await page.request.post('/api/sales/people', {
			data: { name: `Sample Lead ${String(i).padStart(2, '0')}`, company_name: `Sample Company ${i % 9}`, job_title: 'Category Manager' }
		});
		if (!res.ok()) console.log(res.status(), await res.text());
		else if (i < 5) await setStatus(page, (await res.json()).id, { code: 'CB', follow_up_on: istDay(0) });
	}
	for (const who of ['rep', 'lead'] as const) {
		await context.clearCookies();
		await signInAs(page, who === 'lead' ? f.lead.email : f.rep_a.email);
		const paths = who === 'rep' ? ['today', 'people', 'numbers'] : ['people', 'companies', 'numbers'];
		for (const [width, height] of SIZES) {
			await page.setViewportSize({ width, height });
			for (const path of paths) {
				await page.goto(`/sales/${path}`);
				await page.locator('html[data-hydrated]').waitFor();
				await page.waitForTimeout(1200);
				await page.screenshot({ path: info.outputPath(`${who}-${path}-${width}.png`) });
				console.log(who, path, width, JSON.stringify(await measure(page)));
			}
		}
	}
	expect(false).toBe(true);
});
