/** Temporary: screenshots of the Inbox, the composers and the lead page at four sizes. Deleted before hand-over. */
import { expect, test, type Page } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { API, WEB } from './stack';
import { localOnly, salesFixture, signInAs } from './sales-helpers';

test.use({ baseURL: WEB });
test.setTimeout(300_000);

async function fakeConsent(page: Page, account: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({ status: 302, headers: { location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}` } });
	});
}
const hydrated = (page: Page) => page.locator('html[data-hydrated]').waitFor();

test('shots', async ({ page, context, request }, info) => {
	await localOnly(context);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const world = await salesFixture(request);
	const mine = world.people.filter((x) => x.owner_id === world.rep_a.id);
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
	for (const p of mine.slice(1)) await incoming(p.phone, 'Please share the quote for the launch film when you can');
	const p = mine[0];
	for (let i = 1; i <= 20; i++) await incoming(p.phone, `Question ${i}: can you tell me more about the reel?`);
	await incoming(p.phone, 'NEWEST: please send the quote today.');
	expect((await request.post(`${API}/api/dev/sales/google`, { data: { set_email: { person_id: p.id, email: 'anita@brightleaf.example' } } })).status()).toBe(200);

	// The Brochure template gets its PDF, then the rep connects Google.
	await signInAs(page, world.lead.email);
	await page.goto('/settings/sales/email');
	await hydrated(page);
	await page.getByTestId('email-template-row').filter({ hasText: 'Brochure' }).getByRole('button', { name: 'Brochure', exact: true }).click();
	const panel = page.getByTestId('email-panel');
	await panel.getByTestId('template-file-input').setInputFiles({ name: 'Xperienz brochure.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 brochure') });
	await expect(panel.getByTestId('template-file')).toContainText('Xperienz brochure.pdf');
	await signInAs(page, world.rep_a.email);
	await fakeConsent(page, world.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('compose-email').click();
	await page.getByTestId('email-tab').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(/google=connected$/);

	// An email thread in the Inbox: a sent one and a reply.
	await page.goto(`/sales/people/${p.id}?tab=email`);
	await hydrated(page);
	await page.getByTestId('email-subject').fill('Films for Brightleaf');
	await page.getByTestId('email-body').fill('Hi Anita,\nHere is our reel.\nWe made it for a mixer launch.\nTell me when to call.\nThanks\nRavi');
	await page.getByTestId('email-send').click();
	await expect(page.getByTestId('activity').locator('[data-kind="email"]')).toBeVisible();
	const res = await request.post(`${API}/api/dev/sales/google`, { data: { deliver: { mailbox: world.rep_a.email, from: 'anita@brightleaf.example', subject: 'Re: Films for Brightleaf', body: 'Sounds good, call me Thursday.\nPlease bring the rates.' } } });
	expect(res.status(), await res.text()).toBe(200);
	const notes: string[] = [];
	for (const [w, h] of [[1093, 615], [1366, 768]]) {
		await page.setViewportSize({ width: w, height: h });
		await page.goto(`/sales/inbox?person=${p.id}`);
		await hydrated(page);
		await page.getByRole('tab', { name: 'Email' }).click({ timeout: 15_000 });
		await expect(page.getByTestId('email-composer')).toBeVisible();
		await page.waitForTimeout(500);
		await page.screenshot({ path: info.outputPath(`03-inbox-email-tab__${w}x${h}.png`) });
		const m = await page.evaluate(() => ({ page: document.documentElement.scrollHeight, win: window.innerHeight, row: document.querySelector('[data-testid="inbox-row"]')?.getBoundingClientRect().height }));
		notes.push(`${w}x${h} ${JSON.stringify(m)}`);
		await page.getByRole('tab', { name: 'WhatsApp' }).click({ timeout: 15_000 });
		await expect(page.getByTestId('wa-thread')).toContainText('NEWEST');
		await page.screenshot({ path: info.outputPath(`01-inbox-whatsapp__${w}x${h}.png`) });
	}
	await info.attach('sizes', { body: notes.join('\n'), contentType: 'text/plain' });
	console.log(notes.join('\n'));
	expect(false).toBe(true);
});
