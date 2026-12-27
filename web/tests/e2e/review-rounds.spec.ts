import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { recordSaid, said } from './studio-helpers';

// Plan 4 Slice B (B3): sending feedback as one round, approving, extra rounds, addressed changes
// and the studio recording rounds and approvals for the client. Every test starts from the
// review fixture (`POST /api/test/review-fixture`) and drives the review page
// (`/projects/{p}/versions/{v}`, Slice A) whose `slice B: actions` region mounts ReviewActions.
//
// Written in B3 and checked with `npm run check`; per the owner's rule of 30 Nov these specs run
// in the plan's one full browser run after every slice has merged (not run in the lane).
test.use({ baseURL: WEB });

interface Person {
	user_id: string;
	email: string;
}
interface Fixture {
	project_id: string;
	milestone_id: string;
	version_id: string;
	client_number: number;
	items: { item_id: string; slot_id: string; file_id: string }[];
	lead: Person;
	artists: Person[];
	client_lead: Person | null;
	reviewer: Person | null;
	round_id?: string;
	request_id?: string;
	comment_ids?: string[];
	addressed_ids?: string[];
	next_version_id?: string;
}

async function fixture(page: Page, body: Record<string, unknown>): Promise<Fixture> {
	const res = await page.request.post(`${API}/api/test/review-fixture`, { data: { kind: 'image', ...body } });
	expect(res.ok(), `the review fixture (${String(body.state)}) must succeed`).toBeTruthy();
	return res.json();
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, f: Fixture, version = f.version_id) {
	await page.goto(`/projects/${f.project_id}/versions/${version}`);
	await page.locator('html[data-hydrated]').waitFor();
}

/** What the page sends from now on to an address matching `path`, other than GETs: a press that
 *  only says what is missing must send nothing (round-2, "tests changed" table). */
function writesTo(page: Page, path: RegExp): string[] {
	const seen: string[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && path.test(new URL(r.url()).pathname)) seen.push(`${r.method()} ${r.url()}`);
	});
	return seen;
}

/** A draft through Slice A's comment route, as the signed-in client. */
async function draft(page: Page, f: Fixture, body: string, item = f.items[0].item_id, version = f.version_id) {
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${version}/comments`, {
		data: { item_id: item, body, anchor: { kind: 'point', x: 0.5, y: 0.5 } }
	});
	expect(res.status()).toBe(201);
	return ((await res.json()) as { id: string }).id;
}

const actions = (page: Page) => page.getByTestId('review-actions');
const sendDialog = (page: Page) => page.getByRole('dialog', { name: /^Send .* to the studio\?$/ });
const send = (page: Page) => actions(page).getByTestId('send-feedback');
const sendNow = (page: Page) => sendDialog(page).getByTestId('send-confirm').click();

/** "Client said…" of the room's bar (its "..." when the bar is full). */
async function clientSaid(page: Page) {
	const button = actions(page).getByTestId('client-said');
	const more = actions(page).getByRole('button', { name: 'More for Review' });
	await expect(button.or(more).first()).toBeVisible();
	if (await button.isVisible()) await button.click();
	else {
		await more.click();
		await page.getByRole('menuitem', { name: "Record the client's answer…" }).click();
	}
	const dialog = said(page);
	await expect(dialog.getByText('What did they say?')).toBeVisible();
	return dialog;
}

test('reviewer_drafts_lead_reviews_and_sends @ci', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.reviewer!.email);
	await draft(page, f, 'Make the cap darker');
	await open(page, f);
	// Any member mode: the reviewer may send too, beside telling the lead.
	await expect(actions(page).getByTestId('ready')).toHaveText(/^I'm done, tell /);
	await expect(send(page)).toBeVisible();
	await signInAs(page, f.client_lead!.email);
	await open(page, f);
	// M4: the reviewer is still writing, so nothing of theirs is ticked; it goes only on purpose.
	await expect(actions(page)).toContainText('is still writing');
	await send(page).click();
	await expect(sendDialog(page)).toContainText('Make the cap darker');
	await expect(sendDialog(page).getByRole('checkbox')).not.toBeChecked();
	await sendDialog(page).getByTestId('send-confirm').click();
	await expect(sendDialog(page)).toContainText('Tick at least one comment.');
	await sendDialog(page).getByRole('checkbox').check();
	await expect(sendDialog(page).getByTestId('send-cost')).toContainText('Uses round 1 of 3');
	// The round is said once (UI audit 23 Dec, 69); the line under it says what a round is.
	await expect(sendDialog(page).getByTestId('send-cost')).toContainText('We change what you send, then show you a new version.');
	await sendNow(page);
	await expect(actions(page)).toContainText('Sent to the studio, 1 comment.');
	// High 2: no invitation to a second round, only a quiet way to add.
	await expect(send(page)).toHaveCount(0);
	await expect(actions(page).getByTestId('add-something')).toBeVisible();

	// Only client leads: the reviewer reads the lead sentence.
	const g = await fixture(page, { state: 'shared', send_mode: 'client_lead_only' });
	await signInAs(page, g.reviewer!.email);
	await open(page, g);
	await draft(page, g, 'Mine');
	await open(page, g);
	await expect(actions(page)).toContainText(/ can send/);
	await expect(send(page)).toHaveCount(0);
	await expect(page.getByTestId('approve')).toHaveCount(0);
});

test('studio_sees_comments_after_send', async ({ page, browser }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.client_lead!.email);
	await draft(page, f, 'Warmer light on the bottle');
	const studio = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(studio, f.lead.email);
	await open(studio, f);
	await expect(studio.getByText('Warmer light on the bottle')).toHaveCount(0);
	await open(page, f);
	await send(page).click();
	await sendNow(page);
	// Within one poll (20 s), or at once on focus.
	await studio.bringToFront();
	await expect(studio.getByText('Warmer light on the bottle')).toBeVisible({ timeout: 25_000 });
});

test('colleague_draft_during_send_shows_batch_changed', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.client_lead!.email);
	await draft(page, f, 'First note');
	await open(page, f);
	await send(page).click();
	await expect(sendDialog(page)).toContainText('First note');
	// A colleague adds one while the dialog is open.
	await signInAs(page, f.reviewer!.email);
	await draft(page, f, 'Second note');
	await signInAs(page, f.client_lead!.email);
	await sendNow(page);
	await expect(sendDialog(page)).toContainText('Your team changed the comments. Check the list, then send again.');
	await expect(sendDialog(page)).toContainText('Second note');
	// Own comment still ticked, the colleague's new one not (M4).
	await expect(sendDialog(page).getByRole('checkbox', { name: /First note/ })).toBeChecked();
	await expect(sendDialog(page).getByRole('checkbox', { name: /Second note/ })).not.toBeChecked();
	await sendNow(page);
	await expect(page.getByTestId('sent-section')).toContainText('First note');
	await expect(page.getByTestId('drafts-section')).toContainText('Second note');
	// What stayed behind can join the round until the studio starts.
	await expect(page.getByTestId('review-lead')).toContainText('These join round 1');
});

test('partial_approval_then_carry_over_stays_approved @ci', async ({ page }) => {
	const f = await fixture(page, { state: 'shared', items: 2 });
	await signInAs(page, f.client_lead!.email);
	const changeId = await draft(page, f, 'Only the second one', f.items[1].item_id);
	await open(page, f);
	await page.getByTestId('approve-item').check();
	// S1: no tick for the one with an unsent comment on it.
	await page.getByTestId('item-strip').getByRole('button').nth(1).click();
	await expect(page.getByTestId('approve-item')).toBeDisabled();
	await send(page).click();
	await expect(sendDialog(page)).toContainText('Approved with this');
	await sendNow(page);
	await expect(page.getByTestId('sent-section')).toContainText('Only the second one');
	// The studio makes the next version from this one (every item carried over), ticks the
	// change and shares it. The carried-over, already approved item gets no approve box.
	await signInAs(page, f.lead.email);
	const made = await page.request.post(`/api/projects/${f.project_id}/versions`, {
		data: { milestone_id: f.milestone_id, kind: 'review', copy_items_from: f.version_id }
	});
	expect(made.status()).toBe(201);
	const next = ((await made.json()) as { id: string }).id;
	expect((await page.request.put(`/api/projects/${f.project_id}/versions/${next}/addresses/${changeId}`)).status()).toBe(204);
	expect((await page.request.post(`/api/projects/${f.project_id}/versions/${next}/share`)).status()).toBe(200);
	await signInAs(page, f.client_lead!.email);
	await open(page, f, next);
	await expect(page.getByTestId('item-approved')).toBeVisible();
	await expect(page.getByTestId('approve-item')).toHaveCount(0);
	await page.getByTestId('item-strip').getByRole('button').nth(1).click();
	await expect(page.getByTestId('approve-item')).toBeEnabled();
});

test('extra_round_at_limit_the_client_lead_sends_and_the_studio_accepts', async ({ page }) => {
	const f = await fixture(page, { state: 'shared', round_limit: 0 });
	await signInAs(page, f.reviewer!.email);
	await draft(page, f, 'One more change');
	await open(page, f);
	// UX 12.2: a colleague who may only comment cannot ask for an extra round (the server refuses
	// it), so the room says who can before anything is pressed, and offers no send.
	await expect(actions(page)).toContainText(/The included rounds are used up\. .+ can ask .+ for an extra round\./);
	await expect(send(page)).toHaveCount(0);
	// The client lead sends it, as an extra round.
	await signInAs(page, f.client_lead!.email);
	await open(page, f);
	await expect(page.getByTestId('review-lead')).toContainText('This would be an extra feedback round');
	await send(page).click();
	// A colleague's comment is not ticked by itself: the cost line shows once something is chosen.
	const tick = sendDialog(page).getByRole('checkbox').first();
	if (!(await tick.isChecked())) await tick.check();
	await expect(sendDialog(page).getByTestId('send-cost')).toContainText(/Extra round: .* has to say yes first/);
	await sendNow(page);
	await expect(actions(page)).toContainText(/has to say yes to the extra round first/);
	// CLIENT-8: no further round while it waits.
	await expect(send(page)).toHaveCount(0);
	await signInAs(page, f.lead.email);
	await open(page, f);
	await page.getByTestId('request-card').getByRole('button', { name: 'Accept extra round' }).click();
	await expect(page.getByText('Extra round accepted. Work can start.')).toBeVisible();
});

test('decline_extra_needs_reason_and_client_sees_it', async ({ page }) => {
	const f = await fixture(page, { state: 'extra_pending' });
	await signInAs(page, f.lead.email);
	await open(page, f);
	await page.getByTestId('request-card').getByRole('button', { name: 'Decline' }).click();
	const dialog = page.getByRole('dialog', { name: 'Decline the extra round?' });
	// Pressed without a reason, it says what is missing (UI audit 23 Dec, no. 76) and sends nothing:
	// the request is still open.
	const decisions = writesTo(page, /\/decide$/);
	await dialog.getByRole('button', { name: 'Decline' }).click();
	await expect(dialog.getByRole('alert')).toHaveText('Write the reason: the client reads it.');
	await expect(dialog).toBeVisible();
	expect(decisions, 'nothing was sent').toEqual([]);
	const waiting = (await (await page.request.get(`/api/projects/${f.project_id}/requests`)).json()) as { id: string; kind: string }[];
	expect(waiting.some((r) => r.kind === 'extra_round'), 'the extra round still waits').toBe(true);
	await dialog.getByLabel('Reason (the client reads it)').fill('Out of scope');
	await dialog.getByRole('button', { name: 'Decline' }).click();
	await signInAs(page, f.client_lead!.email);
	await open(page, f);
	await expect(page.getByText('Extra round not accepted: Out of scope').first()).toBeVisible();
});

test('addressed_changes_checked_and_reopened', async ({ page }) => {
	const f = await fixture(page, { state: 'addressed', items: 3 });
	await signInAs(page, f.client_lead!.email);
	await open(page, f, f.next_version_id);
	await expect(page.getByText('What you asked for: 8 of 9 made')).toBeVisible();
	// 5a and M5: nothing looked at yet, so approving is quiet and says only "Approve".
	await expect(page.getByTestId('approve')).toHaveText('Approve');
	await expect(page.getByTestId('approve')).toHaveClass(/quiet/);
	// The change not made is one of them, in its own words.
	await expect(page.getByTestId('not-made')).toContainText('Not made yet');
	const answers = page.getByTestId('changes-section').getByRole('group', { name: /^Answer change/ });
	await answers.first().getByRole('button', { name: 'Looks good' }).click();
	await expect(answers.first().getByRole('button', { name: 'Looks good' })).toHaveAttribute('aria-pressed', 'true');
	await answers.nth(1).getByRole('button', { name: 'Not yet' }).click();
	// M10: it asks what is missing.
	await expect(page.getByTestId('composer')).toContainText('What is still missing?');
	await page.getByTestId('composer').getByRole('textbox').fill('Still too light');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('drafts-section')).toContainText('Not sent yet (1)');
	await expect(answers.nth(1).getByRole('button', { name: 'Not yet' })).toHaveAttribute('aria-pressed', 'true');
	// D7: the button says what sending costs; its name still says what goes.
	await expect(send(page)).toHaveText('Send for changes (uses a round)');
	await expect(send(page)).toHaveAccessibleName(/^Send 1 change back: /);
	await send(page).click();
	await expect(sendDialog(page)).toContainText('1 change you said looks good');
	await sendNow(page);
	await expect(page.locator('[data-status="reopened"]').first()).toContainText('Sent back');
});

// Gate P-1 / P-2 (fix round A): the studio records the client's "still needs work" from Log
// mode (the composer opens on the old mark, the logged comment reopens the change once recorded)
// and records "looks good" in the Record dialog.
test('studio_logs_still_needs_work_and_records_looks_good', async ({ page }) => {
	const f = await fixture(page, { state: 'addressed', items: 3 });
	await signInAs(page, f.lead.email);
	await open(page, f, f.next_version_id);
	const reopenedTag = '1';
	await page.getByRole('button', { name: 'Work on comment 1' }).click();
	await page.getByRole('menuitem', { name: 'The client says: not yet' }).click();
	await expect(page.getByTestId('composer')).toContainText('What does the client still want?');
	await page.getByTestId('composer').getByRole('textbox').fill('Client on the call: still too light');
	await page.getByTestId('composer-save').click();
	await expect(page.getByTestId('logged-section')).toContainText('Client on the call: still too light');
	// Record: the logged comment, and one change the client said looks good.
	await actions(page).getByTestId('record-round').click();
	const dialog = said(page);
	await expect(dialog.getByRole('radio', { name: /^Changes/ })).toBeChecked();
	await expect(dialog).toContainText('Client on the call: still too light');
	await dialog.getByText('They also checked or approved something').click();
	await dialog.getByRole('group', { name: 'Fixes they checked' }).locator('label').filter({ hasNotText: `${reopenedTag}. ` }).first().getByRole('checkbox').check();
	await recordSaid(dialog, [], 'Call', 'Agreed on the review call.');
	await expect(page.locator('[data-status="reopened"]').first()).toBeVisible();
	await expect(page.locator('[data-status="verified"]').first()).toBeVisible();
});

test('compare_toggle_same_frame', async ({ page }) => {
	const f = await fixture(page, { state: 'addressed', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await open(page, f, f.next_version_id);
	await expect(page.getByTestId('media-stage')).toBeVisible();
	const toggle = page.getByTestId('compare-toggle');
	await expect(toggle).toHaveAttribute('aria-pressed', 'false');
	await page.locator('body').press('c');
	await expect(toggle).toHaveAttribute('aria-pressed', 'true');
	await expect(page.getByTestId('before-badge')).toHaveText('Version 1');
	await page.locator('body').press('c');
	await expect(page.getByTestId('before-badge')).toHaveCount(0);
	// Held: only while the button is down.
	const b = (await toggle.boundingBox())!;
	await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
	await page.mouse.down();
	await expect(page.getByTestId('before-badge')).toHaveText('Version 1');
	await page.waitForTimeout(500);
	await page.mouse.up();
	await expect(page.getByTestId('before-badge')).toHaveCount(0);
});

test('phone_send_at_375px', async ({ page }) => {
	await page.setViewportSize({ width: 375, height: 812 });
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.client_lead!.email);
	await draft(page, f, 'On the phone');
	await open(page, f);
	const bar = actions(page);
	await expect(bar).toBeVisible();
	const noScroll = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
	expect(noScroll).toBeTruthy();
	await send(page).click();
	await sendNow(page);
	await expect(bar).toContainText('Sent to the studio, 1 comment.');
});

test('lead_records_logged_round', async ({ page }) => {
	const f = await fixture(page, { state: 'shared', no_client_login: true });
	await signInAs(page, f.lead.email);
	// Two logged points through Slice A's logged-comment route.
	for (const body of ['Logo bigger', 'Less grain']) {
		const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/logged-comments`, {
			data: { item_id: f.items[0].item_id, body, anchor: { kind: 'point', x: 0.3, y: 0.3 } }
		});
		expect(res.status()).toBe(201);
	}
	await open(page, f);
	await expect(actions(page)).toContainText('2 comments from the client, not recorded yet');
	await actions(page).getByRole('button', { name: 'Record 2 comments' }).click();
	const record = said(page);
	await expect(record.getByRole('list', { name: 'Comments to record' }).getByRole('listitem')).toHaveCount(2);
	await recordSaid(record, [], 'Call', 'Agreed on the Monday call.');
	await expect(page.getByText(/Recorded/).first()).toBeVisible();
	await page.goto(`/projects/${f.project_id}?open=rounds`);
	await expect(page.getByText(/Round 1, added by /)).toBeVisible();
});

test('lead_records_approval', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await open(page, f);
	const record = await clientSaid(page);
	// How is evidence: never preselected.
	await expect(record.getByRole('radio', { checked: true })).toHaveCount(0);
	await expect(record.getByRole('checkbox', { checked: true })).toHaveCount(0);
	await recordSaid(record, [new RegExp(`^Approved .*Version ${f.client_number}$`)], 'Email', 'Approved by email.');
	await expect(actions(page)).toContainText(/Approved by email, .*Added by /);
	// M1: the client reads how it was given, never "Approved by you".
	await signInAs(page, f.client_lead!.email);
	await open(page, f);
	await expect(actions(page)).toContainText(/Approved by email, .*Added by /);
	await expect(actions(page)).not.toContainText('by you');
});

test('mark_logged_round_not_counted', async ({ page }) => {
	const f = await fixture(page, { state: 'recorded', no_client_login: true });
	await signInAs(page, f.lead.email);
	await page.goto(`/projects/${f.project_id}?open=rounds`);
	await page.getByRole('button', { name: /Mark not counted/ }).first().click();
	const dialog = page.getByRole('dialog', { name: 'Mark this round not counted?' });
	await dialog.getByLabel('Reason').fill('Logged twice by mistake');
	await dialog.getByRole('button', { name: 'Mark not counted' }).click();
	await expect(page.getByText("not counted (studio's call)").first()).toBeVisible();
});

test('send_by_keyboard', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.client_lead!.email);
	await draft(page, f, 'Keyboard only');
	await open(page, f);
	await send(page).focus();
	await page.keyboard.press('Enter');
	await expect(sendDialog(page)).toBeVisible();
	await sendDialog(page).getByTestId('send-confirm').focus();
	await page.keyboard.press('Enter');
	await expect(actions(page)).toContainText('Sent to the studio, 1 comment.');
	// Focus comes back to the page, not the top of the document.
	await expect(page.locator(':focus')).not.toHaveCount(0);
	const axe = await new AxeBuilder({ page }).include('[data-testid="review-actions"]').analyze();
	expect(axe.violations).toEqual([]);
});
