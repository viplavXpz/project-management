/** Temporary: screenshots of the Inbox and lead page at four sizes. Deleted before hand-over. */
import { expect, test } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { API, WEB } from './stack';
import { localOnly, salesFixture, signInAs } from './sales-helpers';

test.use({ baseURL: WEB });
test.setTimeout(180_000);

test('shots', async ({ page, context, request }, info) => {
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const world = await salesFixture(request);
	const mine = world.people.filter((x) => x.owner_id === world.rep_a.id).slice(0, 5);
	let n = 0;
	const incoming = async (phone: string, text: string) => {
		n += 1;
		const body = JSON.stringify({
			object: 'whatsapp_business_account',
			entry: [{ changes: [{ field: 'messages', value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.zz.${Date.now()}.${n}`, type: 'text', text: { body: text } }] } }] }]
		});
		const signature = `sha256=${createHmac('sha256', 'e2e-only-meta-app-secret-0123456789abcdef').update(body).digest('hex')}`;
		await request.post(`${API}/api/hooks/whatsapp`, { data: body, headers: { 'content-type': 'application/json', 'x-hub-signature-256': signature } });
	};
	for (const p of mine.slice(1)) await incoming(p.phone, 'Please share the quote');
	const p = mine[0];
	for (let i = 1; i <= 20; i++) await incoming(p.phone, `Question ${i}: can you tell me more about the reel?`);
	await incoming(p.phone, 'NEWEST: please send the quote today.');
	await signInAs(page, world.rep_a.email);
	for (const [w, h] of [[1093, 615], [1280, 720], [1366, 768], [1536, 864]]) {
		await page.setViewportSize({ width: w, height: h });
		const shot = async (name: string) => page.screenshot({ path: info.outputPath(`${name}__${w}x${h}.png`) });
		await page.goto(`/sales/inbox?person=${p.id}`);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('wa-thread')).toContainText('NEWEST');
		await shot('01-inbox');
		await page.getByTestId('wa-thread').scrollIntoViewIfNeeded();
		await page.getByTestId('wa-text').scrollIntoViewIfNeeded();
		await shot('02-inbox-thread');
		await page.goto(`/sales/people/${p.id}`);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByTestId('activity')).toContainText('NEWEST');
		await shot('03-lead');
		await page.getByTestId('activity-composer').scrollIntoViewIfNeeded();
		await shot('04-lead-activity');
	}
	expect(false).toBe(true);
});
