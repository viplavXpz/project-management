import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// Plan 3B Task 10: a Lead records the client's decisions made outside the portal (a call, a
// meeting, email, WhatsApp) on the studio's project page. Every test starts from the test seed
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
const changesRegion = (page: Page) => page.getByRole('region', { name: 'Date changes' });
const recordDialog = (page: Page) => page.locator('[role="dialog"].record');

/** Fill the record dialog (how, a note) and confirm it with its button. */
async function fillAndRecord(page: Page, how: string, note: string, confirmLabel: RegExp | string) {
	const dialog = recordDialog(page);
	await expect(dialog).toBeVisible();
	await dialog.getByRole('radio', { name: how }).check();
	await dialog.getByLabel('Note for the record').fill(note);
	await dialog.getByRole('button', { name: confirmLabel }).click();
	await expect(dialog).toBeHidden();
}

test('lead_records_confirmation_on_a_project_without_client_login @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	await planRegion(page).getByRole('button', { name: "Record the client's confirmation" }).click();
	const dialog = recordDialog(page);
	await expect(dialog).toContainText('These dates become agreed:');
	await expect(dialog).toContainText('Layout review');
	await expect(dialog).toContainText('Final delivery');
	// The internal milestone is never part of what the client agrees.
	await expect(dialog).not.toContainText('Modelling');
	await expect(dialog).toContainText('The client sees this note in their history');
	await fillAndRecord(page, 'Call', 'Riya agreed the dates on the Monday call.', 'Record confirmation');

	await expect(page.getByTestId('toast').filter({ hasText: 'recorded' })).toBeVisible();
	const status = page.getByTestId('plan-status');
	await expect(status).toContainText('Confirmed for the client by Lena');
	await expect(status).toContainText('agreed on a call');
	await expect(planRegion(page)).toContainText('“Riya agreed the dates on the Monday call.”');
	// The client-facing dates are agreed and locked; the internal one is not.
	await expect(page.getByRole('article', { name: 'Layout review' }).getByLabel('Agreed date')).toHaveValue('2030-03-14');
	await expect(page.getByRole('article', { name: 'Final delivery' }).getByLabel('Agreed date')).toHaveValue('2030-03-20');
	await expect(page.getByRole('article', { name: 'Modelling' }).getByLabel('Agreed date')).toHaveCount(0);
	// Nothing left to record or send.
	await expect(page.getByRole('button', { name: "Record the client's confirmation" })).toHaveCount(0);
});

test('send_without_a_client_confirmer_says_to_record_their_confirmation', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	await expect(page.getByTestId('no-confirmer')).toHaveText(
		'Nobody at the client can confirm in the portal. You can still record their decisions here.'
	);

	await planRegion(page).getByRole('button', { name: 'Send plan to client' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Send plan' }).click();
	await expect(planRegion(page).getByTestId('send-notice')).toHaveText(
		'Sent. Nobody at the client can confirm in the portal. Record their confirmation here when they agree.'
	);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	// From Sent, the recording carries the version the lead saw.
	await planRegion(page).getByRole('button', { name: "Record the client's confirmation" }).click();
	await fillAndRecord(page, 'WhatsApp', 'Riya said yes on WhatsApp.', 'Record confirmation');
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed for the client by Lena');
	await expect(page.getByTestId('plan-status')).toContainText('agreed on WhatsApp');
});

test('record_with_changed_plan_shows_the_reload_sentence', async ({ page, context }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	await planRegion(page).getByRole('button', { name: "Record the client's confirmation" }).click();
	const dialog = recordDialog(page);
	await dialog.getByRole('radio', { name: 'Meeting' }).check();
	await dialog.getByLabel('Note for the record').fill('Agreed in the review meeting.');

	// Meanwhile, in a second tab, a date the client would agree changes.
	const other = await context.newPage();
	await open(other);
	const card = other.getByRole('article', { name: 'Final delivery' });
	await card.getByLabel('Ends').fill('2030-03-22');
	await card.getByRole('button', { name: 'Save milestone' }).click();
	await expect(other.getByTestId('toast').filter({ hasText: 'Milestone saved' })).toBeVisible();
	await other.close();

	await dialog.getByRole('button', { name: 'Record confirmation' }).click();
	await expect(planRegion(page)).toContainText(
		'The plan changed while you were recording. Check the dates and record again.'
	);
	// Nothing was locked; the page now shows the new date to record again.
	await expect(page.getByTestId('plan-status')).toContainText('Draft');
	await expect(page.getByRole('article', { name: 'Final delivery' }).getByLabel('Ends')).toHaveValue('2030-03-22');
	await planRegion(page).getByRole('button', { name: "Record the client's confirmation" }).click();
	await expect(dialog).toContainText('22 Mar 2030');
});

test('lead_records_approval_of_a_pending_request @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	await open(page);

	const row = changesRegion(page).getByTestId('date-change');
	await expect(row).toContainText('Waiting for the client');
	// The milestone card offers the same two buttons.
	const card = page.getByRole('article', { name: 'Final delivery' });
	await expect(card.getByRole('button', { name: "Record client's approval" })).toBeVisible();
	await expect(card.getByRole('button', { name: "Record client's decline" })).toBeVisible();

	await row.getByRole('button', { name: "Record client's approval" }).click();
	const dialog = recordDialog(page);
	await expect(dialog).toContainText('Final delivery moves from');
	await expect(dialog).toContainText('27 Mar 2030');
	await fillAndRecord(page, 'Email', 'Riya approved the new date by email.', 'Record approval');

	await expect(row).toContainText('Approved for the client');
	await expect(row).toContainText('approved for the client by Lena · agreed by email');
	await expect(row).toContainText('“Riya approved the new date by email.”');
	await expect(card.getByLabel('Agreed date')).toHaveValue('2030-03-27');
	await expect(card.getByRole('button', { name: "Record client's approval" })).toHaveCount(0);
});

test('lead_records_an_agreed_change_in_one_step', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const fx = await fixture(page, 'request_pending');
	const layout = fx.milestones.find((m) => m.name === 'Layout review')!;
	// Start from a confirmed plan with nothing waiting: withdraw the fixture's request.
	await open(page);
	await changesRegion(page).getByRole('button', { name: /Withdraw request/ }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Withdraw request' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Request withdrawn' })).toBeVisible();

	const section = changesRegion(page);
	await expect(section).toContainText(
		"Agreed dates only move with the client's approval, given here or recorded by the studio."
	);
	await section.getByRole('radio', { name: 'They already agreed: record it' }).check();
	await section.getByRole('combobox', { name: 'Milestone', exact: true }).selectOption(layout.id);
	await section.getByLabel('New date').fill('2030-03-17');
	await section.getByLabel('Reason for the client').fill('More time for layout');
	await section.getByRole('button', { name: 'Record agreed change' }).click();

	const dialog = recordDialog(page);
	await expect(dialog).toContainText('Layout review moves from');
	await expect(dialog).toContainText('17 Mar 2030');
	await fillAndRecord(page, 'WhatsApp', 'Riya agreed the later layout date on WhatsApp.', 'Record approval');

	const row = section.getByTestId('date-change').filter({ hasText: 'Layout review' });
	await expect(row).toContainText('approved for the client by Lena · agreed on WhatsApp');
	await expect(page.getByRole('article', { name: 'Layout review' }).getByLabel('Agreed date')).toHaveValue('2030-03-17');
});

test('artist_sees_no_record_buttons @ci', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	// A draft plan: nothing to record for an artist.
	await open(page);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByRole('button', { name: /^Record (the client|client's|agreed)/ })).toHaveCount(0);

	// A request waiting for the client: still nothing to record.
	await fixture(page, 'request_pending');
	await open(page);
	await expect(changesRegion(page).getByTestId('date-change')).toContainText('Waiting for the client');
	await expect(page.getByRole('button', { name: /^Record (the client|client's|agreed)/ })).toHaveCount(0);
	await expect(page.getByRole('radio', { name: 'They already agreed: record it' })).toHaveCount(0);
});

test('record_dialog_keyboard_only_and_focus_returns', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	const trigger = planRegion(page).getByRole('button', { name: "Record the client's confirmation" });
	await trigger.focus();
	await page.keyboard.press('Enter');
	const dialog = recordDialog(page);
	await expect(dialog).toBeVisible();
	// Focus starts on the first way they could have agreed.
	await expect(dialog.getByRole('radio', { name: 'Call' })).toBeFocused();
	// Escape cancels and focus goes back to the button that opened it.
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(trigger).toBeFocused();

	// Again, keyboard only, to the end.
	await page.keyboard.press('Enter');
	await expect(dialog.getByRole('radio', { name: 'Call' })).toBeFocused();
	await page.keyboard.press('Space');
	await expect(dialog.getByRole('radio', { name: 'Call' })).toBeChecked();
	const note = dialog.getByLabel('Note for the record');
	for (let i = 0; i < 6 && !(await note.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(note).toBeFocused();
	await page.keyboard.type('Agreed on the call this morning.');
	await page.keyboard.press('Tab');
	await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
	await page.keyboard.press('Tab');
	await expect(dialog.getByRole('button', { name: 'Record confirmation' })).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed for the client by Lena');
	// The button is gone with the recorded confirmation: focus lands on the Plan heading.
	await expect(planRegion(page).getByRole('heading', { name: 'Plan', exact: true })).toBeFocused();
});

test('record_dialog_validates_like_the_server', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	const sent: string[] = [];
	page.on('request', (r) => {
		if (r.url().includes('/record-confirmation')) sent.push(r.url());
	});

	await planRegion(page).getByRole('button', { name: "Record the client's confirmation" }).click();
	const dialog = recordDialog(page);
	await dialog.getByRole('radio', { name: 'Call' }).check();
	await dialog.getByLabel('When?').fill(localDay(1));
	await dialog.getByLabel('Note for the record').fill('   ');
	await dialog.getByRole('button', { name: 'Record confirmation' }).click();

	await expect(dialog).toBeVisible();
	await expect(dialog).toContainText("The date they agreed can't be later than today.");
	await expect(dialog).toContainText('Add a short note saying how and when the client agreed.');
	await expect(dialog.getByLabel('When?')).toHaveAttribute('aria-describedby', /record-date-error/);
	await expect(dialog.getByLabel('Note for the record')).toHaveAttribute('aria-describedby', /record-note-error/);
	expect(sent, 'nothing is sent until the fields pass').toEqual([]);

	// Fixed, it records.
	await dialog.getByLabel('When?').fill(localDay(0));
	await dialog.getByLabel('Note for the record').fill('Agreed by phone.');
	await dialog.getByRole('button', { name: 'Record confirmation' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed for the client');
	expect(sent).toHaveLength(1);
});

test('removing_the_last_confirmer_warns_but_works', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'sent');
	await open(page);

	const people = page.getByRole('region', { name: 'Client people on this project' });
	await expect(people.getByTestId('no-confirmer')).toHaveCount(0);
	await people.getByRole('button', { name: 'Remove Riya from the project' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Remove Riya from this project?');
	await expect(dialog).toContainText(
		'Nobody at the client can confirm in the portal. You can still record their decisions here.'
	);
	await dialog.getByRole('button', { name: 'Remove from project' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Riya was removed from the project' })).toBeVisible();
	await expect(people.getByTestId('no-confirmer')).toHaveText(
		'Nobody at the client can confirm in the portal. You can still record their decisions here.'
	);
	// The plan still waits, and the studio can record the confirmation.
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(planRegion(page).getByRole('button', { name: "Record the client's confirmation" })).toBeVisible();
});

test('record_dialog_axe_clean', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	await open(page);

	await changesRegion(page).getByTestId('date-change').getByRole('button', { name: "Record client's decline" }).click();
	const dialog = recordDialog(page);
	await expect(dialog).toBeVisible();
	const tags = ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'];
	expect((await new AxeBuilder({ page }).include('[role="dialog"].record').withTags(tags).analyze()).violations).toEqual([]);

	// With its validation messages showing, too.
	await dialog.getByRole('button', { name: 'Record decline' }).click();
	await expect(dialog).toContainText('Add a short note saying how and when the client agreed.');
	expect((await new AxeBuilder({ page }).include('[role="dialog"].record').withTags(tags).analyze()).violations).toEqual([]);

	// And the page with the record buttons.
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	expect((await new AxeBuilder({ page }).include('main').withTags(tags).analyze()).violations).toEqual([]);
});
