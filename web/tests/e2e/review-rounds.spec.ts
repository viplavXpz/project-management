import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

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

/** A draft through Slice A's comment route, as the signed-in client. */
async function draft(page: Page, f: Fixture, body: string, item = f.items[0].item_id, version = f.version_id) {
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${version}/comments`, {
		data: { item_id: item, body, anchor: { kind: 'point', x: 0.5, y: 0.5 } }
	});
	expect(res.status()).toBe(201);
	return ((await res.json()) as { id: string }).id;
}

const actions = (page: Page) => page.getByTestId('review-actions');
const sendDialog = (page: Page) => page.getByRole('dialog', { name: 'Send feedback to the studio' });

test('reviewer_drafts_lead_reviews_and_sends @ci', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.reviewer!.email);
	await draft(page, f, 'Make the cap darker');
	await open(page, f);
	// Any member mode: the reviewer may send too.
	await expect(actions(page).getByRole('button', { name: /Send feedback to studio/ })).toBeVisible();
	await signInAs(page, f.client_lead!.email);
	await open(page, f);
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await expect(sendDialog(page)).toContainText('Make the cap darker');
	await expect(sendDialog(page)).toContainText('This starts round 1 of 3.');
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(page.getByText('Sent to the studio as round 1.')).toBeVisible();
	await expect(page.getByTestId('round-badge')).toHaveText('Round 2 of 3');

	// Only client leads: the reviewer reads the lead sentence.
	const g = await fixture(page, { state: 'shared', send_mode: 'client_lead_only' });
	await signInAs(page, g.reviewer!.email);
	await open(page, g);
	await expect(actions(page)).toContainText('Your client lead sends the feedback.');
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
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	// Within one poll (20 s), or at once on focus.
	await studio.bringToFront();
	await expect(studio.getByText('Warmer light on the bottle')).toBeVisible({ timeout: 25_000 });
});

test('colleague_draft_during_send_shows_batch_changed', async ({ page }) => {
	const f = await fixture(page, { state: 'shared' });
	await signInAs(page, f.client_lead!.email);
	await draft(page, f, 'First note');
	await open(page, f);
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await expect(sendDialog(page)).toContainText('First note');
	// A colleague adds one while the dialog is open.
	await signInAs(page, f.reviewer!.email);
	await draft(page, f, 'Second note');
	await signInAs(page, f.client_lead!.email);
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(sendDialog(page)).toContainText('Your team changed the drafts; check the list again.');
	await expect(sendDialog(page)).toContainText('Second note');
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(page.getByText('Sent to the studio as round 1.')).toBeVisible();
});

test('partial_approval_then_carry_over_stays_approved @ci', async ({ page }) => {
	const f = await fixture(page, { state: 'shared', items: 2 });
	await signInAs(page, f.client_lead!.email);
	const changeId = await draft(page, f, 'Only the second one', f.items[1].item_id);
	await open(page, f);
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await sendDialog(page).getByRole('checkbox').first().check();
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(page.getByText('Sent to the studio as round 1.')).toBeVisible();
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
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await expect(sendDialog(page).getByRole('checkbox')).toHaveCount(1);
});

test('extra_round_at_limit_reviewer_sends_and_lead_accepts', async ({ page }) => {
	const f = await fixture(page, { state: 'shared', round_limit: 0 });
	await signInAs(page, f.reviewer!.email);
	await draft(page, f, 'One more change');
	await open(page, f);
	await expect(page.getByTestId('round-badge')).toHaveText("Every feedback round needs the studio's OK");
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await expect(sendDialog(page)).toContainText('This is an extra round.');
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(actions(page)).toContainText('Waiting for the studio to accept the extra round.');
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
	await expect(dialog.getByRole('button', { name: 'Decline' })).toHaveAttribute('aria-disabled', 'true');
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
	await expect(page.getByText('8 of 9 changes made')).toBeVisible();
	await page.getByRole('group', { name: /Check the change for/ }).first().getByRole('button', { name: 'Looks good' }).click();
	await expect(
		page.getByRole('group', { name: /Check the change for/ }).first().getByRole('button', { name: 'Looks good ✓' })
	).toBeVisible();
	await page.getByRole('group', { name: /Check the change for/ }).nth(1).getByRole('button', { name: 'Still needs work' }).click();
	await page.getByRole('textbox').last().fill('Still too light');
	await page.getByRole('button', { name: 'Save draft' }).click();
	await expect(page.getByText(/^Your drafts \(1\)/)).toBeVisible();
	await actions(page).getByRole('button', { name: /Send feedback to studio/ }).click();
	await expect(sendDialog(page)).toContainText('Changes you checked (1)');
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(page.getByText('Reopened').first()).toBeVisible();
});

// Gate P-1 / P-2 (fix round A): the studio records the client's "still needs work" from Log
// mode (the composer opens on the old mark, the logged comment reopens the change once recorded)
// and records "looks good" in the Record dialog.
test('studio_logs_still_needs_work_and_records_looks_good', async ({ page }) => {
	const f = await fixture(page, { state: 'addressed', items: 3 });
	await signInAs(page, f.lead.email);
	await open(page, f, f.next_version_id);
	await page.getByTestId('log-toggle').getByRole('checkbox').check();
	const checks = page.getByRole('group', { name: /Check the change for/ });
	await expect(checks.first()).toBeVisible();
	const reopenedTag = ((await checks.first().getAttribute('aria-label')) ?? '').replace('Check the change for ', '');
	await checks.first().getByRole('button', { name: 'Log "still needs work"' }).click();
	await page.getByRole('textbox').last().fill('Client on the call: still too light');
	await page.getByRole('button', { name: 'Log for the client' }).click();
	await expect(page.getByTestId('logged-section')).toContainText('Client on the call: still too light');
	// Record: the logged comment, and one change the client said looks good.
	await actions(page).getByTestId('record-round').click();
	const dialog = page.getByRole('dialog', { name: /Record as round/ });
	await dialog
		.locator('label')
		.filter({ hasText: 'Looks good' })
		.filter({ hasNotText: `${reopenedTag} ·` })
		.first()
		.getByRole('checkbox')
		.check();
	await dialog.getByTestId('record-feedback-next').click();
	const agree = page.getByRole('dialog', { name: 'Record the round for the client' });
	await agree.getByRole('radio', { name: 'Call' }).check();
	await agree.getByLabel('Note for the record').fill('Agreed on the review call.');
	await agree.getByRole('button', { name: 'Record the round' }).click();
	await expect(page.locator('[data-status="reopened"]').first()).toBeVisible();
	await expect(page.locator('[data-status="verified"]').first()).toBeVisible();
});

test('compare_toggle_same_frame', async ({ page }) => {
	const f = await fixture(page, { state: 'addressed', kind: 'video' });
	await signInAs(page, f.client_lead!.email);
	await open(page, f, f.next_version_id);
	const toggle = page.getByTestId('compare-toggle');
	await expect(toggle).toHaveAttribute('aria-pressed', 'false');
	await page.locator('body').press('c');
	await expect(toggle).toHaveAttribute('aria-pressed', 'true');
	await expect(toggle).toContainText('Showing Version 1');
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
	await bar.getByRole('button', { name: /Send feedback to studio/ }).click();
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).click();
	await expect(page.getByText('Sent to the studio as round 1.')).toBeVisible();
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
	await expect(actions(page)).toContainText('Nobody at the client can send feedback in the portal');
	await actions(page).getByRole('button', { name: 'Record as round 1' }).click();
	await page.getByTestId('record-feedback-next').click();
	const record = page.locator('[role="dialog"].record');
	await record.getByRole('radio', { name: 'Call' }).check();
	await record.getByLabel('Note').fill('Agreed on the Monday call.');
	await record.getByRole('button', { name: 'Record the round' }).click();
	await expect(page.getByText('Recorded for the client as round 1.')).toBeVisible();
	await page.goto(`/projects/${f.project_id}?open=rounds`);
	await expect(page.getByText(/Round 1 · recorded for the client by/)).toBeVisible();
});

test('lead_records_approval', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await open(page, f);
	await actions(page).getByRole('button', { name: "Record the client's approval" }).click();
	const record = page.locator('[role="dialog"].record');
	await expect(record).toContainText(`Approve Version ${f.client_number}`);
	await record.getByRole('radio', { name: 'Email' }).check();
	await record.getByLabel('Note').fill('Approved by email.');
	await record.getByRole('button', { name: 'Record approval' }).click();
	await expect(page.getByText("The client's approval is recorded.")).toBeVisible();
	await expect(actions(page)).toContainText('Approved for the client by');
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
	const send = actions(page).getByRole('button', { name: /Send feedback to studio/ });
	await send.focus();
	await page.keyboard.press('Enter');
	await expect(sendDialog(page)).toBeVisible();
	await sendDialog(page).getByRole('button', { name: 'Send to the studio' }).focus();
	await page.keyboard.press('Enter');
	await expect(page.getByText('Sent to the studio as round 1.')).toBeVisible();
	// Focus comes back to the page, not the top of the document.
	await expect(page.locator(':focus')).not.toHaveCount(0);
	const axe = await new AxeBuilder({ page }).include('[data-testid="review-actions"]').analyze();
	expect(axe.violations).toEqual([]);
});
