/**
 * THROWAWAY (23 Dec 2026, branch claude/today-priority): screenshots of Today's new Status column,
 * the reason line under the name, the phone rows and the calling queue, for a UI review. It fails
 * on purpose at the end so CI keeps the pictures (test-results). Removed before the branch is done.
 */
import { expect, test } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test('look: Today desktop, phone and the queue', async ({ page, context, request }, info) => {
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	await page.route('tel:*', (r) => r.abort());
	await signInAs(page, f.rep_a.email);
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const today = new Date().toISOString().slice(0, 10);
	for (const [i, code] of [[0, 'CB'], [1, 'FP'], [2, 'MB']] as const) {
		if (!mine[i]) continue;
		const r = await page.request.post(`/api/sales/people/${mine[i].id}/status`, { data: { code, follow_up_on: today } });
		info.annotations.push({ type: 'status', description: `${code}: ${r.status()}` });
	}
	if (mine[1]) await page.request.patch(`/api/sales/people/${mine[1].id}`, { data: { follow_up_on: today, follow_up_action: 'email', waiting_for: 'A reply to my email' } });
	for (const [w, h, name] of [[1366, 768, 'desktop'], [1024, 768, 'tablet'], [390, 844, 'phone'], [360, 740, 'phone-small']] as const) {
		await page.setViewportSize({ width: w, height: h });
		await page.goto('/sales/today');
		await page.locator('html[data-hydrated]').waitFor();
		await page.waitForTimeout(800);
		await page.screenshot({ path: info.outputPath(`today-${name}.png`), fullPage: false });
	}
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto(`/sales/people/${mine[0].id}?queue=today`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('queue-all').click();
	await page.waitForTimeout(500);
	await page.screenshot({ path: info.outputPath('queue-desktop.png') });
	expect(false, 'look only: fails so CI keeps the screenshots').toBe(true);
});
