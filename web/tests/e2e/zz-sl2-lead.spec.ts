/** TEMPORARY (29 Dec): the lead page at the small-laptop sizes. Fails on purpose at the end so the
 *  shots upload. Deleted before the branch is done. */
import { expect, test } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test('zz shots: the lead page and the outcome form', async ({ page, context, request }, info) => {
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
			await page.waitForTimeout(500);
			await page.screenshot({ path: info.outputPath(`${name}__${size}.png`) });
		};
		await page.setViewportSize({ width, height });
		await page.goto(`/sales/people/${mine[0].id}?queue=today`);
		await hydrated();
		await expect(page.getByTestId('call-main')).toBeVisible();
		await shot('lead');
		const fold = page.getByTestId('brief-company-fold');
		if (await fold.count()) {
			await fold.click();
			await page.getByTestId('brief-person-fold').click();
			await shot('lead-open');
		}
		// "Call from my phone", then Answered and Call back: the longest the form gets.
		await page.getByTestId('call-main').click();
		const form = page.getByTestId('outcome-form');
		await expect(form).toBeVisible();
		await shot('calling');
		await form.getByTestId('toggle-connected').click();
		await form.getByTestId('status-CB').click();
		await shot('outcome');
		const save = (await form.getByTestId('wrapup-save').boundingBox())!;
		measured.push(`${size}: save bottom ${save.y + save.height} of ${height}`);
		await form.getByTestId('toggle-no-answer').click();
		await shot('miss');
		await form.getByTestId('didnt-call').click();
		await expect(form).toHaveCount(0);
	}
	console.log(measured.join('\n'));
	expect(false).toBe(true);
});
