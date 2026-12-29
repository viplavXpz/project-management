/**
 * The sales Inbox and the WhatsApp thread (lane D, design §8.4 and §8.6).
 *
 * Written in Wave 1, run in Wave 2. Needs the e2e API to know Meta's app secret: the spec posts
 * signed webhook bodies with `WHATSAPP_APP_SECRET` = `E2E_META_SECRET` below (the coordinator adds
 * it to the API environment in `playwright.config.ts`). WhatsApp itself is the fake sender.
 *
 * The sales world comes from `salesFixture`: rep A owns eight people, there are people nobody
 * owns, and every person has a main number starting +91.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { countName, itemName, mainNav } from './nav';
import { API, WEB } from './stack';
import { localContext, localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 90_000 });

const E2E_META_SECRET = 'e2e-only-meta-app-secret-0123456789abcdef';

let world: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	world = await salesFixture(request);
});

let counter = 0;

/** Meta sends a text from `phone` (E.164) to the shared number, signed as Meta signs it. */
async function incoming(request: APIRequestContext, phone: string, text: string) {
	counter += 1;
	const body = JSON.stringify({
		object: 'whatsapp_business_account',
		entry: [
			{
				changes: [
					{
						field: 'messages',
						value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.e2e.${Date.now()}.${counter}`, type: 'text', text: { body: text } }] }
					}
				]
			}
		]
	});
	const signature = `sha256=${createHmac('sha256', E2E_META_SECRET).update(body).digest('hex')}`;
	const res = await request.post(`${API}/api/hooks/whatsapp`, {
		data: body,
		headers: { 'content-type': 'application/json', 'x-hub-signature-256': signature }
	});
	expect(res.status()).toBe(200);
}

const repAPerson = () => {
	const p = world.people.find((x) => x.owner_id === world.rep_a.id);
	if (!p) throw new Error('the fixture has no person owned by rep A');
	return p;
};

async function openInbox(page: Page, query = '') {
	await page.goto(`/sales/inbox${query}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('heading', { name: 'Inbox', level: 1 })).toBeVisible();
}

test('a message appears in the Inbox without a reload and the count goes up @integration', async ({ page, request }) => {
	const p = repAPerson();
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await expect(page.getByTestId('inbox-empty')).toBeVisible();
	// The Inbox's count is the sidebar item's (UI redesign Part 1; the sales tab row is gone).
	const inboxItem = mainNav(page).getByRole('link', { name: itemName('Inbox') });
	await expect(inboxItem).toHaveAccessibleName('Inbox');

	await incoming(request, p.phone, 'Hello, I would like to hear more');
	await expect(page.getByTestId('inbox-row').filter({ hasText: p.name })).toBeVisible();
	await expect(inboxItem).toHaveAccessibleName(countName('Inbox', 1));
	await expect(page).toHaveTitle('(1) Inbox · Sales');
	// Nothing in the page title names anyone.
	expect(await page.title()).not.toContain(p.name);
});

test('replying clears the row', async ({ page, request }) => {
	const p = repAPerson();
	await incoming(request, p.phone, 'Can you call me?');
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	await expect(page.getByTestId('wa-thread')).toContainText('Can you call me?');
	// She wrote just now: the 24 hours are open.
	await expect(page.getByTestId('wa-window')).toContainText('You can write freely for');
	await page.getByTestId('wa-text').fill('Yes, calling in five minutes.');
	await page.getByTestId('wa-text').press('Enter');
	await expect(page.getByTestId('wa-thread')).toContainText('Yes, calling in five minutes.');
	await expect(page.getByTestId('inbox-empty')).toBeVisible();
	await expect(mainNav(page).getByRole('link', { name: itemName('Inbox') })).toHaveAccessibleName('Inbox');
});

test('on a wide window a row that loads slowly leaves the rep in the box: what they type still sends', async ({ page, request }) => {
	const p = repAPerson();
	await incoming(request, p.phone, 'Are you free after lunch?');
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	// The oldest waiting message is open at once on a wide window.
	await expect(page.getByTestId('wa-thread')).toContainText('Are you free after lunch?');
	// The row's page is held, as on a slow server, while the rep starts writing in the box.
	let release = () => {};
	const held = new Promise<void>((r) => (release = r));
	await page.route((url) => url.pathname === '/sales/inbox/__data.json', async (route) => {
		await held;
		await route.continue();
	});
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	const box = page.getByTestId('wa-text');
	await box.fill('Yes, call me at three.');
	await expect(box).toBeFocused();
	// The page lands: the box keeps the focus, so Enter (pressed wherever the focus is) sends.
	release();
	await expect(page).toHaveURL(new RegExp(`person=${p.id}`));
	await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
	await expect(box).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(page.getByTestId('wa-thread')).toContainText('Yes, call me at three.');
});

test('the thread opens at its newest message and follows new ones, unless the rep has scrolled up', async ({ page, request }) => {
	const p = repAPerson();
	for (let i = 1; i <= 16; i++) await incoming(request, p.phone, `Message number ${i}`);
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	const thread = page.getByTestId('wa-thread');
	await expect(thread).toContainText('Message number 16');
	// The viewer's own rows carry no owner tag.
	await expect(page.getByTestId('inbox-row').filter({ hasText: p.name }).getByTestId('inbox-owner')).toHaveCount(0);
	const below = () => thread.evaluate((el) => Math.round(el.scrollHeight - el.scrollTop - el.clientHeight));
	await expect.poll(below).toBeLessThanOrEqual(1);
	await incoming(request, p.phone, 'A newer one');
	await expect(thread).toContainText('A newer one');
	await expect.poll(below).toBeLessThanOrEqual(1);
	// Reading further up: a new message leaves the rep where they are.
	await thread.evaluate((el) => (el.scrollTop = 0));
	await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
	await incoming(request, p.phone, 'One more while reading');
	await expect(thread).toContainText('One more while reading');
	expect(await thread.evaluate((el) => el.scrollTop)).toBe(0);
	// Their own send comes into view.
	await page.getByTestId('wa-text').fill('On it.');
	await page.getByTestId('wa-text').press('Enter');
	await expect(thread).toContainText('On it.');
	await expect.poll(below).toBeLessThanOrEqual(1);
});

test('Done clears the row and Undo brings it back', async ({ page, request }) => {
	const p = repAPerson();
	await incoming(request, p.phone, 'Thanks, noted.');
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	await page.getByTestId('inbox-done').click();
	await expect(page.getByTestId('inbox-empty')).toBeVisible();
	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(page.getByTestId('inbox-row').filter({ hasText: p.name })).toBeVisible();
	await expect(mainNav(page).getByRole('link', { name: itemName('Inbox') })).toHaveAccessibleName(countName('Inbox', 1));
});

test('a channel that hides waiting messages says so, and Show all brings them back', async ({ page, request }) => {
	// Round 7 (4.7): not "You are all caught up" while a WhatsApp message waits under All.
	const p = repAPerson();
	await incoming(request, p.phone, 'Any news on the quote?');
	await signInAs(page, world.rep_a.email);
	await openInbox(page, '?channel=call');
	await expect(page.getByTestId('inbox-empty')).toContainText('Nothing waiting under Calls.');
	await expect(page.getByTestId('inbox-empty')).not.toContainText('caught up');
	await page.getByTestId('inbox-empty').getByRole('button', { name: 'Show all' }).click();
	await expect(page.getByTestId('inbox-row').filter({ hasText: p.name })).toBeVisible();
});

test('in the Inbox a double press on Retry sends once, says why it was refused, and each Retry is described by its error', async ({ page, request }) => {
	// Round 7 (4.5, 4.8): two messages that did not go, shown as the server would; the send a
	// Retry makes is slow.
	const p = repAPerson();
	await incoming(request, p.phone, 'Please resend the reel');
	const refused = 'WhatsApp did not accept the message.';
	const maybe = "WhatsApp didn't answer, so it may have gone. Check the conversation before sending again.";
	const failedMessage = (n: number, body: string, error: string, mayHaveGone: boolean) => ({
		id: `00000000-0000-7000-8000-00000000f4b${n}`,
		direction: 'out',
		body,
		template: null,
		status: 'failed',
		error,
		may_have_gone: mayHaveGone,
		sent_by: world.rep_a.id,
		at: new Date(Date.now() - n * 60_000).toISOString(),
		media: null
	});
	await page.route((url) => url.pathname === `/api/sales/whatsapp/${p.id}`, async (route) => {
		const res = await route.fetch();
		const thread = await res.json();
		const failed = [failedMessage(1, 'Our studio reel.', refused, false), failedMessage(2, 'The price list.', maybe, true)];
		await route.fulfill({ response: res, json: { ...thread, messages: [...failed, ...thread.messages] } });
	});
	let sends = 0;
	await page.route((url) => url.pathname === `/api/sales/whatsapp/${p.id}/send`, async (route) => {
		sends += 1;
		await new Promise((r) => setTimeout(r, 1500));
		await route.fulfill({ status: 502, json: { error: 'provider_refused', code: 'provider_refused', message: 'This number is not on WhatsApp.' } });
	});
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	const thread = page.getByTestId('wa-thread');
	await expect(thread).toContainText('Please resend the reel');
	const first = thread.getByTestId('wa-failed').filter({ hasText: refused });
	const second = thread.getByTestId('wa-failed').filter({ hasText: 'may have gone' });
	await expect(first.getByTestId('wa-retry')).toHaveAccessibleDescription(refused);
	await expect(second.getByTestId('wa-retry')).toHaveAccessibleDescription(maybe);

	// The question is read with Send again and Cancel.
	await second.getByTestId('wa-retry').click();
	await expect(second.getByTestId('wa-send-again')).toHaveAccessibleDescription('It may have gone already. Send again?');
	await expect(second.getByTestId('wa-retry-cancel')).toHaveAccessibleDescription('It may have gone already. Send again?');
	await second.getByTestId('wa-retry-cancel').click();

	// A double press on Retry: one send.
	const retry = first.getByTestId('wa-retry');
	await retry.dblclick();
	await expect(retry).toHaveAttribute('aria-disabled', 'true');
	await expect(retry).not.toHaveAttribute('aria-disabled', 'true', { timeout: 10_000 });
	expect(sends).toBe(1);
	// The refusal is said under the row retried, in its alert (4.6), not twice.
	await expect(first.getByTestId('wa-retry-refused')).toHaveText('This number is not on WhatsApp.');
	await expect(page.getByText('This number is not on WhatsApp.')).toHaveCount(1);
});

test('an unknown caller needs a Claim, and the second rep is told someone else has it', async ({ page, browser, request }) => {
	// A rep's Inbox shows an unassigned person only when they are an unknown caller (fix round
	// S3): the lead a missed call from an unknown number made, who then writes on WhatsApp.
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	world = await salesFixture(request, { unknown_caller: true });
	const free = world.unknown_caller;
	if (!free) throw new Error('the fixture made no unknown caller');
	await incoming(request, free.phone, 'Hi, who handles my brand film?');
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await page.getByTestId('inbox-row').filter({ hasText: free.name }).click();
	// Nothing can be written before the claim.
	await expect(page.getByTestId('inbox-claim')).toBeVisible();
	await expect(page.getByTestId('wa-composer')).toHaveCount(0);

	// Rep B has the same row open, and presses Claim a moment later.
	const other = await localContext(browser);
	const page2 = await other.newPage();
	await signInAs(page2, world.rep_b.email);
	await openInbox(page2);
	await page2.getByTestId('inbox-row').filter({ hasText: free.name }).click();
	await page.getByTestId('inbox-claim').click();
	await expect(page.getByTestId('wa-composer')).toBeVisible();
	await page2.getByTestId('inbox-claim').click();
	await expect(page2.getByText('Someone else has just claimed this lead.')).toBeVisible();
	await other.close();
});

test('on a phone the list comes first, then the person with a way back @integration', async ({ page, request }) => {
	const p = repAPerson();
	await incoming(request, p.phone, 'Hello from my phone');
	await page.setViewportSize({ width: 375, height: 812 });
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	await expect(page.getByTestId('inbox-list')).toBeVisible();
	await expect(page.getByTestId('inbox-pane')).toHaveCount(0);
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	await expect(page.getByTestId('inbox-pane')).toBeVisible();
	await expect(page.getByTestId('inbox-list')).toBeHidden();
	await page.getByRole('link', { name: 'Back to the list' }).click();
	await expect(page.getByTestId('inbox-list')).toBeVisible();
});

test('the Inbox has no accessibility violations', async ({ page, request }) => {
	const p = repAPerson();
	await incoming(request, p.phone, 'Checking the page');
	await signInAs(page, world.rep_a.email);
	await openInbox(page);
	const list = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(list.violations, JSON.stringify(list.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))).toEqual([]);
	await page.getByTestId('inbox-row').filter({ hasText: p.name }).click();
	await expect(page.getByTestId('wa-thread')).toBeVisible();
	const open = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(open.violations, JSON.stringify(open.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))).toEqual([]);
});
