/** TEMPORARY (29 Dec): the first screen of Today and the lead page at the small-laptop sizes.
 *  Fails on purpose at the end so the shots upload. Deleted before the branch is done. */
import { expect, test } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test('zz shots: Today, the lead page, the outcome form', async ({ page, context, request }, info) => {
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
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const today = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
	for (const p of mine.slice(0, 3)) {
		const res = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: today } });
		expect(res.ok(), await res.text()).toBeTruthy();
	}
	const hydrated = () => page.locator('html[data-hydrated]').waitFor();
	const measured: string[] = [];
	for (const [width, height] of [
		[1093, 615],
		[1280, 720],
		[1366, 768],
		[1536, 864]
	]) {
		const size = `${width}x${height}`;
		const shot = async (name: string) => {
			await page.waitForTimeout(400);
			await page.screenshot({ path: info.outputPath(`${name}__${size}.png`) });
		};
		await page.setViewportSize({ width, height });
		await page.goto('/sales/today');
		await hydrated();
		await expect(page.getByTestId('today-waiting')).toContainText('due now');
		await shot('today');
		await page.goto(`/sales/people/${mine[0].id}?queue=today`);
		await hydrated();
		await expect(page.getByTestId('call-main')).toBeVisible();
		await shot('lead');
		const h1 = (await page.getByRole('heading', { level: 1 }).boundingBox())!;
		const call = (await page.getByTestId('call-main').boundingBox())!;
		const more = (await page.getByTestId('person-more').boundingBox())!;
		measured.push(`${size}: name y ${h1.y}, call y ${call.y}, more y ${more.y}`);
		// One row: the buttons start within the name's block (name and meta line, about 50 px).
		if (width === 1280 || width === 1366) expect.soft(call.y, `one row at ${size}`).toBeLessThan(h1.y + 40);
		await page.getByTestId('log-outcome').click();
		const form = page.getByTestId('outcome-form');
		await expect(form).toBeVisible();
		const answered = form.getByTestId('toggle-connected');
		if (await answered.isVisible()) await answered.click();
		await form.getByTestId('status-CB').click();
		await shot('outcome');
	}
	console.log(measured.join('\n'));
	expect(false).toBe(true);
});
