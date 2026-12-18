import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { chooseFrom, openMilestone, openPeople, openSaid, pressSaid, recordSaid, rowOf, said } from './studio-helpers';
import { pickDate } from './controls';

// Plan 3B Task 10: a Lead records the client's decisions made outside the portal (a call, a
// meeting, email, WhatsApp) with "Client said…". Every test starts from the test seed
// (Admin Asha, Lead Lena, Artist Arjun, client lead Riya on Alpha; Alpha's plan has Modelling
// (internal), Layout review (ends 14 Mar 2030) and Final delivery (ends 20 Mar 2030)) and then
// the decisions fixture for the state it needs.
test.use({ baseURL: WEB });

interface Seed {
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
interface Fixture {
	milestones: { id: string; name: string; kind: string }[];
	plan_version: number | null;
	request_id: string | null;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

type State = 'draft_no_client' | 'sent' | 'request_pending';

async function fixture(page: Page, state: State): Promise<Fixture> {
	const res = await page.request.post(`${API}/api/test/decisions-fixture`, {
		data: { project_id: seed.project_visible, state }
	});
	expect(res.ok(), `the decisions fixture (${state}) must succeed`).toBeTruthy();
	return res.json();
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, url = `/projects/${seed.project_visible}`) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

/** Today and tomorrow as `YYYY-MM-DD` in the browser's (this machine's) zone. */
/** A day in the studio's zone (IST), as the dialog and the server read "today": the runner's own zone (UTC in CI) is a day behind for 5.5 hours every night. */
function localDay(offsetDays = 0): string {
	const parts = Object.fromEntries(
		new Intl.DateTimeFormat('en-GB', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' })
			.formatToParts(new Date(Date.now() + offsetDays * 86_400_000))
			.map((p) => [p.type, p.value])
	);
	return `${parts.year}-${parts.month}-${parts.day}`;
}

const planRegion = (page: Page) => page.getByRole('region', { name: 'Plan' });
const PLAN = /^Yes to the plan/;

test('lead_records_confirmation_on_a_project_without_client_login @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	const dialog = await openSaid(page);
	await dialog.getByRole('radio', { name: PLAN }).check();
	await expect(dialog).toContainText('These dates become agreed:');
	await expect(dialog).toContainText('Layout review');
	await expect(dialog).toContainText('Final delivery');
	// The internal milestone is never part of what the client agrees.
	await expect(dialog).not.toContainText('Modelling');
	// UX 10.8: who sees it is said once, at the foot; the note's own hint says where it goes.
	await expect(dialog).toContainText('The note goes in the history with their answer.');
	await expect(dialog).toContainText('Kestrel Films sees this.');
	await expect(dialog.getByTestId('said-record')).toHaveText('Record confirmation');
	await recordSaid(dialog, [], 'Call', 'Riya agreed the dates on the Monday call.');

	await expect(page.getByTestId('toast').filter({ hasText: 'The plan is confirmed and its dates are agreed.' })).toBeVisible();
	const status = page.getByTestId('plan-status');
	await expect(status).toContainText('Confirmed on a call');
	await expect(status).toContainText('Recorded by Lena');
	await expect(planRegion(page)).toContainText('“Riya agreed the dates on the Monday call.”');
	// The client-facing dates are agreed and locked; the internal one is not.
	await expect(rowOf(page, 'Layout review')).toContainText('Agreed with the client Thu 14 Mar 2030');
	await expect(rowOf(page, 'Final delivery')).toContainText('Agreed with the client Wed 20 Mar 2030');
	await expect(rowOf(page, 'Modelling')).not.toContainText('Agreed');
	// Nothing left to record or send.
	await expect(page.getByRole('button', { name: /^Send/ })).toHaveCount(0);
	await pressSaid(page);
	await expect(said(page)).toContainText('Nothing waits for an answer from Kestrel Films now.');
});

test('send_without_a_client_confirmer_says_to_record_their_confirmation', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	const people = await openPeople(page);
	await expect(people.getByTestId('no-confirmer')).toHaveText(
		'Nobody at the client can confirm in the portal. You can still record their decisions here.'
	);

	await page.getByTestId('project-tab-overview').click();
	await page.getByTestId('before-sent').getByRole('button', { name: 'Send plan' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Send plan' }).click();
	await expect(
		page.getByTestId('toast').filter({
			hasText: 'Nobody at the client can confirm in the portal. Record their confirmation here when they agree.'
		})
	).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	// From Sent, the recording carries the version the lead saw.
	const dialog = await openSaid(page);
	const asked = page.waitForRequest((r) => r.url().endsWith('/record') && r.method() === 'POST');
	await recordSaid(dialog, [PLAN], 'WhatsApp');
	// The note was prefilled from the channel (owner answer 4).
	expect((await asked).postDataJSON()).toMatchObject({
		plan: { version: 1 },
		agreed: { via: 'whatsapp', note: 'Told me on WhatsApp' }
	});
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed on WhatsApp');
});

test('record_with_changed_plan_keeps_the_sheet_and_shows_the_new_dates', async ({ page }) => {
	await page.route('**/api/live**', (route) => route.abort());
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	const dialog = await openSaid(page);
	await dialog.getByRole('radio', { name: PLAN }).check();
	await dialog.getByRole('radio', { name: 'Meeting' }).check();
	await dialog.getByLabel('Note for the record').fill('Agreed in the review meeting.');

	// Meanwhile a date the client would agree changes.
	const base = `/api/projects/${seed.project_visible}/milestones`;
	const list = await (await page.request.get(base)).json();
	const delivery = list.find((m: { name: string }) => m.name === 'Final delivery');
	expect((await page.request.patch(`${base}/${delivery.id}`, { data: { planned_end: '2030-03-22' } })).ok()).toBeTruthy();

	await dialog.getByTestId('said-record').click();
	await expect(dialog.getByRole('alert')).toContainText('The plan changed while you were writing. Check the dates and record again.');
	// Nothing was locked; what was typed is still there, with the new date to record.
	await expect(dialog.getByLabel('Note for the record')).toHaveValue('Agreed in the review meeting.');
	await expect(dialog).toContainText('Final delivery: Fri 22 Mar 2030');
	const plan = await (await page.request.get(`/api/projects/${seed.project_visible}/plan`)).json();
	expect(plan.plan_status).toBe('draft');
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toBeHidden();
	await expect(rowOf(page, 'Final delivery')).toContainText('Agreed with the client Fri 22 Mar 2030');
});

test('lead_records_approval_of_a_pending_request @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	await open(page);

	await expect(rowOf(page, 'Final delivery')).toContainText('Move to Wed 27 Mar 2030: waiting for the client');
	// The panel offers the same sheet, with this request first.
	const panel = await openMilestone(page, 'Final delivery');
	await expect(panel.getByTestId('pending-request')).toContainText('Waiting for the client');
	await panel.getByRole('button', { name: "Record the client's answer" }).click();
	const dialog = said(page);
	await dialog.getByRole('radio', { name: /^Yes to Wed 27 Mar 2030/ }).check();
	await expect(dialog).toContainText('Final delivery moves from Wed 20 Mar 2030 to Wed 27 Mar 2030. This becomes the agreed date.');
	// Yes and no exclude each other.
	await dialog.getByRole('radio', { name: /^No to/ }).check();
	await expect(dialog.getByRole('radio', { name: /^Yes to Wed/ })).not.toBeChecked();
	await recordSaid(dialog, [/^Yes to Wed/], 'Email', 'Riya approved the new date by email.');

	await expect(rowOf(page, 'Final delivery')).toContainText('Agreed with the client Wed 27 Mar 2030');
	await expect(panel.getByTestId('pending-request')).toHaveCount(0);
	await panel.getByText('Earlier date changes').click();
	const row = panel.getByTestId('date-change');
	await expect(row).toContainText('Yes, by email');
	await expect(row).toContainText('Recorded by Lena');
	await expect(row).toContainText('“Riya approved the new date by email.”');
});

test('lead_records_an_agreed_change_in_one_step', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	// Start from a confirmed plan with nothing waiting: withdraw the fixture's request.
	await open(page);
	await chooseFrom(page, 'Final delivery', 'Withdraw request');
	await page.getByRole('dialog').getByRole('button', { name: 'Withdraw request' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Request withdrawn' })).toBeVisible();

	await chooseFrom(page, 'Layout review', 'Ask for a new date');
	const dialog = page.getByRole('dialog', { name: 'New date for Layout review' });
	await dialog.getByRole('radio', { name: 'They already agreed' }).check();
	await pickDate(dialog.getByLabel('New date'), '2030-03-17');
	await dialog.getByLabel('Reason for the client').fill('More time for layout');
	await expect(dialog.getByTestId('date-effect')).toContainText('Layout review moves from Thu 14 Mar 2030 to Sun 17 Mar 2030');
	await expect(dialog.getByTestId('record-permanent')).toBeVisible();
	await dialog.getByRole('radio', { name: 'WhatsApp' }).check();
	await dialog.getByLabel('Note for the record').fill('Riya agreed the later layout date on WhatsApp.');
	await dialog.getByRole('button', { name: 'Record agreed change' }).click();
	await expect(dialog).toBeHidden();

	await expect(rowOf(page, 'Layout review')).toContainText('Agreed with the client Sun 17 Mar 2030');
	const panel = await openMilestone(page, 'Layout review');
	await panel.getByText('Earlier date changes').click();
	await expect(panel.getByTestId('date-change')).toContainText('Yes, on WhatsApp');
});

test('artist_sees_no_record_buttons @ci', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	// A draft plan: nothing to record for an artist.
	await open(page);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByRole('button', { name: /Record the client's answer/ })).toHaveCount(0);

	// A request waiting for the client: still nothing to record, in the row or its panel.
	await fixture(page, 'request_pending');
	await open(page);
	await expect(rowOf(page, 'Final delivery')).toContainText('waiting for the client');
	const panel = await openMilestone(page, 'Final delivery');
	await expect(panel.getByTestId('pending-request')).toBeVisible();
	await expect(panel.getByRole('button', { name: /Record the client's answer|Withdraw|Ask/ })).toHaveCount(0);
	await expect(page.getByRole('button', { name: /Record the client's answer/ })).toHaveCount(0);
});

test('client_said_keyboard_only_and_focus_returns', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	// Before the plan is sent it is in the project's "…".
	const trigger = page.locator('header').getByRole('button', { name: 'More for Alpha', exact: true });
	await trigger.focus();
	await page.keyboard.press('Enter');
	await page.getByRole('menuitem', { name: "Record the client's answer" }).focus();
	await page.keyboard.press('Enter');
	const dialog = said(page);
	// Focus starts on the first thing they can have said, and Escape gives it back.
	const plan = dialog.getByRole('radio', { name: PLAN });
	await expect(plan).toBeFocused();
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(trigger).toBeFocused();

	// Again, keyboard only, to the end. How they told you is never preselected.
	await page.keyboard.press('Enter');
	await page.getByRole('menuitem', { name: "Record the client's answer" }).focus();
	await page.keyboard.press('Enter');
	await expect(plan).toBeFocused();
	await page.keyboard.press('Space');
	await expect(plan).toBeChecked();
	for (const channel of ['Call', 'Meeting', 'Email', 'WhatsApp', 'Other']) {
		await expect(dialog.getByRole('radio', { name: channel })).not.toBeChecked();
	}
	await page.keyboard.press('Tab');
	await expect(dialog.getByRole('radio', { name: 'Call' })).toBeFocused();
	await page.keyboard.press('Space');
	await expect(dialog.getByRole('radio', { name: 'Call' })).toBeChecked();
	const note = dialog.getByLabel('Note for the record');
	for (let i = 0; i < 6 && !(await note.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(note).toHaveValue('Told me on a call');
	await page.keyboard.press('Control+End');
	await page.keyboard.type(' this morning');
	await page.keyboard.press('Tab');
	await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
	await page.keyboard.press('Tab');
	await expect(dialog.getByTestId('said-record')).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed on a call');
	await expect(planRegion(page)).toContainText('“Told me on a call this morning”');
	await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('client_said_validates_like_the_server', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	const sent: string[] = [];
	page.on('request', (r) => {
		if (r.url().endsWith('/record')) sent.push(r.url());
	});

	const dialog = await openSaid(page);
	const record = dialog.getByTestId('said-record');
	await record.click();
	await expect(dialog).toContainText('Choose what they said.');
	await dialog.getByRole('radio', { name: PLAN }).check();
	await record.click();
	await expect(dialog).toContainText('Choose how they told you.');
	await dialog.getByRole('radio', { name: 'Call' }).check();
	await dialog.getByRole('button', { name: 'Change when they told you' }).click();
	// A later day than today cannot be chosen at all.
	await dialog.getByLabel('When?').click();
	await expect(page.locator(`.ui-cal__day[data-value="${localDay(1)}"]`)).toHaveAttribute('data-disabled', /.*/);
	// Escape closes only the calendar: the dialog does not ask to close.
	await page.keyboard.press('Escape');
	await expect(page.locator('.ui-cal__day').first()).toBeHidden();
	await expect(page.getByRole('dialog', { name: 'Close without recording?' })).toHaveCount(0);
	await dialog.getByLabel('Note for the record').fill('   ');
	await record.click();

	await expect(dialog).toBeVisible();
	await expect(dialog).toContainText('Add a short note saying how and when they told you.');
	await expect(dialog.getByLabel('Note for the record')).toHaveAttribute('aria-describedby', /note-err/);
	expect(sent, 'nothing is sent until the fields pass').toEqual([]);

	// Fixed, it records.
	await pickDate(dialog.getByLabel('When?'), localDay(0));
	await dialog.getByLabel('Note for the record').fill('Agreed by phone.');
	await record.click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed on a call');
	expect(sent).toHaveLength(1);
});

test('removing_the_last_confirmer_warns_but_works', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'sent');
	await open(page);

	const people = await openPeople(page);
	await expect(people.getByTestId('no-confirmer')).toHaveCount(0);
	await chooseFrom(page, 'Riya', 'Remove from project');
	const dialog = page.getByRole('dialog', { name: 'Remove Riya from this project?' });
	await expect(dialog).toContainText(
		'Nobody at the client can confirm in the portal. You can still record their decisions here.'
	);
	await dialog.getByRole('button', { name: 'Remove from project' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Riya was removed from the project' })).toBeVisible();
	await expect(people.getByTestId('no-confirmer')).toHaveText(
		'Nobody at the client can confirm in the portal. You can still record their decisions here.'
	);
	await page.getByTestId('project-tab-overview').click();
	// The plan still waits, and the studio can record the confirmation.
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect((await openSaid(page)).getByRole('radio', { name: PLAN })).toBeVisible();
});

test('client_said_axe_clean', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	await open(page);
	const dialog = await openSaid(page);
	await dialog.getByRole('radio', { name: /^No to/ }).check();
	const tags = ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'];
	expect((await new AxeBuilder({ page }).include('[role="dialog"].said').withTags(tags).analyze()).violations).toEqual([]);

	// With its validation messages showing, too.
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toContainText('Choose how they told you.');
	expect((await new AxeBuilder({ page }).include('[role="dialog"].said').withTags(tags).analyze()).violations).toEqual([]);

	// And the page itself.
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	expect((await new AxeBuilder({ page }).include('main').withTags(tags).analyze()).violations).toEqual([]);
});

test('plan_and_new_date_are_recorded_together_in_the_right_order', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	// The plan is sent again while the request still waits: the old dialogs could not record both.
	const base = `/api/projects/${seed.project_visible}`;
	// UX D4: in date order Final delivery is always last; the order by hand keeps Aftercare after it.
	expect((await page.request.put(`${base}/milestones/order`, { data: { order: 'manual' } })).ok()).toBeTruthy();
	const added = await page.request.post(`${base}/milestones`, {
		data: { name: 'Aftercare', kind: 'review', planned_start: '2030-04-21', planned_end: '2030-04-22' }
	});
	expect(added.ok(), await added.text()).toBeTruthy();
	expect((await page.request.post(`${base}/plan/send`)).ok()).toBeTruthy();
	await open(page);
	const dialog = await openSaid(page);
	// The new date alone has to wait for the plan; nothing is sent.
	await dialog.getByRole('radio', { name: /^Yes to Wed 27 Mar/ }).check();
	await dialog.getByRole('radio', { name: 'Call' }).check();
	await dialog.getByTestId('said-record').click();
	await expect(dialog.getByRole('alert')).toContainText('Tick "Yes to the plan" as well');
	// UX 10.3: each question (the plan, the date change) stands with its own yes and no, so the
	// plan's answer is there without "Something else too?".
	await expect(dialog.getByRole('button', { name: 'Something else too?' })).toHaveCount(0);
	await dialog.getByRole('radio', { name: PLAN }).check();
	await expect(dialog.getByTestId('said-record')).toHaveText('Record 2 answers');
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed on a call');
	await expect(rowOf(page, 'Final delivery')).toContainText('Agreed with the client Wed 27 Mar 2030');
});
