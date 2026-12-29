/**
 * The lead page's Activity, three fixes the owner asked for on 17 Dec 2026:
 *  1. pressing Send on one WhatsApp template says "Sending…" on that template only;
 *  2. a long WhatsApp chat folds: three or more messages in a row are one block showing the last
 *     three, with "Show all N messages";
 *  3. messages are bubbles: theirs on the left, ours on the right.
 *
 * Their messages come in as Meta sends them (signed with the e2e app secret in
 * `playwright.config.ts`); ours go through the page's own box, to WhatsApp's fake sender.
 *
 * From web/:  npx playwright test sales-lead-activity
 */
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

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
						value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.e2e.activity.${Date.now()}.${counter}`, type: 'text', text: { body: text } }] }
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

async function openLead(page: Page, id: string) {
	await page.goto(`/sales/people/${id}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('activity')).toBeVisible();
}

test('Send on one template says Sending on that template only; the others stay ready', async ({ page }) => {
	const p = repAPerson();
	await signInAs(page, world.rep_a.email);
	await openLead(page, p.id);
	await page.getByTestId('compose-whatsapp').click();
	// The lead has not written in: only templates can go (the studio's two: Intro, CGI call follow-up).
	const list = page.getByTestId('wa-templates');
	await expect(list).toBeVisible();
	const intro = list.getByRole('button', { name: 'Send the Intro template' });
	const followUp = list.getByRole('button', { name: 'Send the CGI call follow-up template' });
	await expect(intro).toHaveText('Send');
	await expect(followUp).toHaveText('Send');

	await intro.click();
	// Held 5 seconds for Undo: that template is the one going.
	await expect(page.getByTestId('wa-template-held')).toContainText('Intro');
	await expect(intro).toHaveText('Sending…');
	await expect(intro).toBeDisabled();
	await expect(followUp).toHaveText('Send');
	await expect(followUp).toBeEnabled();
	await expect(list.getByText('Sending…')).toHaveCount(1);

	// Undo: nothing goes, and both are ready again.
	await page.getByTestId('wa-template-undo').click();
	await expect(page.getByTestId('wa-template-held')).toHaveCount(0);
	await expect(intro).toHaveText('Send');
	await expect(intro).toBeEnabled();
});

test('a long WhatsApp chat folds to its last three, opens in place, and theirs sit left of ours', async ({ page, request }) => {
	const p = repAPerson();
	// Two from them, then three from us: five WhatsApp messages in a row, both sides.
	await incoming(request, p.phone, 'Hello, saw your reel.');
	await incoming(request, p.phone, 'Can you share prices?');
	await signInAs(page, world.rep_a.email);
	await openLead(page, p.id);
	const activity = page.getByTestId('activity');
	await expect(activity.getByText('Can you share prices?')).toBeVisible();
	await page.getByTestId('compose-whatsapp').click();
	const box = page.getByTestId('wa-text');
	for (const text of ['Thanks for writing.', 'Prices depend on the film length.', 'I will send the sheet today.']) {
		await box.fill(text);
		await box.press('Enter');
		await expect(activity.getByText(text)).toBeVisible();
		await expect(box).toHaveValue('');
	}

	// One block: five messages, the last three (the newest) shown.
	const run = activity.getByTestId('activity-run');
	await expect(run).toHaveCount(1);
	await expect(run).toContainText('WhatsApp · 5 messages');
	await expect(run.getByTestId('wa-message')).toHaveCount(3);
	await expect(run.getByText('I will send the sheet today.')).toBeVisible();
	await expect(run.getByText('Hello, saw your reel.')).toHaveCount(0);
	const toggle = run.getByRole('button', { name: 'Show all 5 messages' });
	await expect(toggle).toHaveAttribute('aria-expanded', 'false');

	await toggle.click();
	await expect(run.getByTestId('wa-message')).toHaveCount(5);
	await expect(run.getByText('Hello, saw your reel.')).toBeVisible();
	const fewer = run.getByRole('button', { name: 'Show fewer' });
	await expect(fewer).toHaveAttribute('aria-expanded', 'true');

	// Theirs on the left, ours on the right.
	const theirs = await run.locator('[data-side="theirs"] [data-testid="wa-message"]').first().boundingBox();
	const ours = await run.locator('[data-side="ours"] [data-testid="wa-message"]').first().boundingBox();
	if (!theirs || !ours) throw new Error('a bubble is not drawn');
	expect(theirs.x).toBeLessThan(ours.x);
	expect(theirs.x + theirs.width).toBeLessThan(ours.x + ours.width);
	// Ours say who wrote them: the rep looking is "You".
	await expect(run.locator('[data-side="ours"]').first()).toContainText('You');

	await fewer.click();
	await expect(run.getByTestId('wa-message')).toHaveCount(3);
});

test('one design for the box and the list: the same top row and foot in Note and WhatsApp, the same card for a note and a message', async ({ page, request }) => {
	const p = repAPerson();
	// They wrote: the 24 hours are open, so WhatsApp shows a text box like the note's.
	await incoming(request, p.phone, 'Is the studio open on Saturday?');
	await signInAs(page, world.rep_a.email);
	await openLead(page, p.id);
	const box = page.getByTestId('activity-composer');
	const activity = page.getByTestId('activity');
	const right = async (id: string) => {
		const b = await box.getByTestId(id).boundingBox();
		if (!b) throw new Error(`${id} is not drawn`);
		return Math.round(b.x + b.width);
	};

	// Note: where it goes, on the box's top row; the main button at the foot's right.
	await expect(box.getByTestId('compose-where')).toHaveText(`Not sent to ${p.name.trim().split(/\s+/)[0]}`);
	await box.getByTestId('note-text').fill('Asked about Saturdays.');
	const noteRight = await right('note-add');
	await box.getByTestId('note-add').click();
	await expect(activity.getByTestId('timeline-entry').filter({ hasText: 'Asked about Saturdays.' })).toBeVisible();

	// WhatsApp: the 24-hour line in that same place, once; Send where Add note was.
	await page.getByTestId('compose-whatsapp').click();
	await expect(box.getByTestId('wa-window')).toHaveCount(1);
	await expect(box.getByTestId('wa-window')).toContainText('You can write freely');
	await expect(box.getByTestId('wa-send')).toBeVisible();
	expect(Math.abs((await right('wa-send')) - noteRight), 'Send sits where Add note sat').toBeLessThanOrEqual(1);

	// The list follows the box (29 Dec): on WhatsApp it shows their chat only, one click from all.
	const noteEntry = activity.getByTestId('timeline-entry').filter({ hasText: 'Asked about Saturdays.' });
	await expect(noteEntry).toHaveCount(0);
	await expect(activity.getByTestId('activity-only')).toContainText('Only WhatsApp messages shown.');
	await activity.getByRole('button', { name: 'Show everything' }).click();
	await expect(noteEntry).toBeVisible();

	// The list: their message and the note have the same card, starting at the same place.
	const cardX = async (entry: ReturnType<typeof activity.getByTestId>) => {
		const b = await entry.locator('.card').first().boundingBox();
		if (!b) throw new Error('a card is not drawn');
		return Math.round(b.x);
	};
	const theirs = activity.locator('[data-side="theirs"]').filter({ hasText: 'Is the studio open on Saturday?' });
	const note = activity.getByTestId('timeline-entry').filter({ hasText: 'Asked about Saturdays.' });
	expect(Math.abs((await cardX(theirs)) - (await cardX(note)))).toBeLessThanOrEqual(1);

	// At phone width nothing runs off the side.
	await page.setViewportSize({ width: 390, height: 844 });
	await page.getByTestId('tab-activity').click();
	await expect(box).toBeVisible();
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test('Retry on a message that may have gone asks first, keeps focus, and a double press sends once', async ({ page }) => {
	// Round 6 (4.3, 4.4): the lead page's Retry is the Inbox's. A send Meta did not answer for is
	// shown here as the server would (`may_have_gone`), and the send it retries is slow.
	const p = repAPerson();
	const words = "WhatsApp didn't answer, so it may have gone. Check the conversation before sending again.";
	await page.route((url) => url.pathname === `/api/sales/whatsapp/${p.id}`, async (route) => {
		const res = await route.fetch();
		const thread = await res.json();
		const failed = {
			id: '00000000-0000-7000-8000-00000000f4a1',
			direction: 'out',
			body: 'Our studio reel, as promised.',
			template: null,
			status: 'failed',
			error: words,
			may_have_gone: true,
			sent_by: world.rep_a.id,
			at: new Date(Date.now() - 60_000).toISOString(),
			media: null
		};
		await route.fulfill({ response: res, json: { ...thread, messages: [failed, ...thread.messages] } });
	});
	let sends = 0;
	await page.route((url) => url.pathname === `/api/sales/whatsapp/${p.id}/send`, async (route) => {
		sends += 1;
		await new Promise((r) => setTimeout(r, 1500));
		await route.fulfill({ status: 502, json: { error: 'provider_refused', code: 'provider_refused', message: words } });
	});
	await signInAs(page, world.rep_a.email);
	await openLead(page, p.id);
	const row = page.getByTestId('activity').getByTestId('wa-failed');
	await expect(row.getByRole('alert')).toHaveText(words);
	const retry = row.getByTestId('wa-retry');

	// Retry asks; focus moves to Cancel, and back to Retry after it. Nothing was sent.
	await retry.click();
	await expect(row.getByTestId('wa-retry-ask')).toContainText('Send again?');
	await expect(row.getByTestId('wa-retry-cancel')).toBeFocused();
	await expect(row.getByRole('alert')).not.toContainText('Send again?');
	await row.getByTestId('wa-retry-cancel').click();
	await expect(row.getByTestId('wa-retry-ask')).toHaveCount(0);
	await expect(retry).toBeFocused();
	expect(sends).toBe(0);

	// Send again: one send; Retry is grey while it goes, so pressing it again does nothing.
	await retry.click();
	await row.getByTestId('wa-send-again').click();
	await expect(retry).toHaveAttribute('aria-disabled', 'true');
	// Playwright waits for an aria-disabled button to come back; the rep's press does not wait.
	await retry.dispatchEvent('click');
	await expect(retry).not.toHaveAttribute('aria-disabled', 'true', { timeout: 10_000 });
	expect(sends).toBe(1);
	await expect(row.getByTestId('wa-retry-ask')).toHaveCount(0);
});
