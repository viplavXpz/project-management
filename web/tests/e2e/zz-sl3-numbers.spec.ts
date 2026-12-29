/** TEMPORARY (29 Dec): My numbers, Numbers and the team board at the small-laptop sizes. Fails on
 *  purpose at the end so the shots upload. Deleted before the branch is done. */
import { expect, test } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test('zz shots: numbers and the team board', async ({ page, context, request }, info) => {
	test.setTimeout(240_000);
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	const notes: string[] = [];
	const hydrated = () => page.locator('html[data-hydrated]').waitFor();
	for (const [rep, codes] of [
		[f.rep_a, ['CB', 'NI', 'MS', 'NR', 'DC', 'CB']],
		[f.rep_b, ['CB', 'NR']]
	] as const) {
		await signInAs(page, rep.email);
		const mine = f.people.filter((p) => p.owner_id === rep.id);
		for (const [i, code] of codes.entries()) {
			const res = await page.request.post(`/api/sales/people/${mine[i].id}/status`, { data: { code, follow_up_on: '2026-01-05', lost_reason: 'Not now' } });
			notes.push(`status ${code}: ${res.status()}`);
		}
	}
	await signInAs(page, f.lead.email);
	const renamed = await page.request.patch(`/api/sales/lists/${f.lists.hot}`, {
		data: { name: 'Retail and home appliances, Maharashtra and Gujarat, December batch 2' }
	});
	notes.push(`rename list: ${renamed.status()}`);
	for (const [width, height] of [
		[1093, 615],
		[1280, 720],
		[1366, 768],
		[1536, 864]
	]) {
		const size = `${width}x${height}`;
		const shot = async (name: string) => {
			await page.waitForTimeout(500);
			await page.screenshot({ path: info.outputPath(`${name}__${size}.png`) });
			const m = await page.evaluate(() => ({ h: document.documentElement.scrollHeight, side: document.documentElement.scrollWidth - document.documentElement.clientWidth }));
			notes.push(`${name} ${size}: height ${m.h}, sideways ${m.side}`);
		};
		await page.setViewportSize({ width, height });
		await signInAs(page, f.rep_a.email);
		await page.goto('/sales/numbers');
		await hydrated();
		await shot('my-numbers');
		await page.screenshot({ path: info.outputPath(`my-numbers-full__${size}.png`), fullPage: true });
		await signInAs(page, f.lead.email);
		for (const [name, path] of [
			['numbers-week', '/sales/numbers'],
			['numbers-list', '/sales/numbers?by=list'],
			['numbers-rep', `/sales/numbers?by=rep&rep_id=${f.rep_a.id}`],
			['team', '/sales/team']
		]) {
			await page.goto(path);
			await hydrated();
			await shot(name);
		}
		const rows = await page.getByTestId('board-row').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().height)));
		const last = await page.getByTestId('board-row').last().boundingBox();
		notes.push(`team ${size}: rows ${rows.join(',')}; last row ends ${last!.y + last!.height}`);
	}
	await page.setViewportSize({ width: 1093, height: 615 });
	await page.goto('/sales/numbers?by=list');
	await hydrated();
	await page.getByTestId('numbers-columns').click();
	await page.screenshot({ path: info.outputPath('numbers-columns-open.png') });
	console.log(notes.join('\n'));
	expect(false).toBe(true);
});
