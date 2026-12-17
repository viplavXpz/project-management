/**
 * Plan 3B gate fixes, web side: the record dialog (permanence line, stays open until the answer,
 * pre-checks), what the history says (recorded day, "(client)"), the nudges for a project nobody
 * at the client can sign in to, who may record from Draft, per-audience sentences, one date
 * format, the Internal hint, and the Admin → People notices.
 *
 * Starts from the test seed (Admin Asha, Lead Lena, Artist Arjun, client lead Riya on Alpha; its
 * plan has Modelling (internal), Layout review and Final delivery) and the decisions fixture.
 */
import { expect, test, type APIRequestContext, type Page, type PlaywrightWorkerArgs } from '@playwright/test';
import { API, WEB } from './stack';
import { addMilestone, chooseFrom, openMilestone, openPeople, openSaid, panelOf, recordSaid, rowOf, said } from './studio-helpers';
import { pickDate, pickOption } from './controls';

test.use({ baseURL: WEB });

type Playwright = PlaywrightWorkerArgs['playwright'];

interface Seed {
	admin_email: string;
	lead_email: string;
	lead_user_id: string;
	client_email: string;
	client_user_id: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function fixture(page: Page, state: 'draft_no_client' | 'sent' | 'request_pending') {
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

/** Today in the studio's zone (IST) as `YYYY-MM-DD`, moved by whole days. */
function istDay(offsetDays = 0): string {
	return new Date(Date.now() + 330 * 60_000 + offsetDays * 86_400_000).toISOString().slice(0, 10);
}
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
function dayShort(iso: string): string {
	const [y, m, d] = iso.split('-').map(Number);
	const thisYear = Number(istDay().slice(0, 4));
	return `${d} ${MONTHS[m - 1]}${y === thisYear ? '' : ` ${y}`}`;
}

/** Make Lena a custom studio role (the caps given, access to all projects). */
async function lenaWith(playwright: Playwright, caps: string[]) {
	const admin = await playwright.request.newContext({ baseURL: WEB });
	expect((await admin.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	const role = await admin.post('/api/admin/roles', {
		data: { side: 'studio', name: 'Custom desk', caps, project_scope: 'all' }
	});
	expect(role.status()).toBe(201);
	const roleId = (await role.json()).id;
	expect((await admin.patch(`/api/admin/users/${seed.lead_user_id}`, { data: { role_id: roleId } })).ok()).toBeTruthy();
	await admin.dispose();
}

async function leadApi(playwright: Playwright): Promise<APIRequestContext> {
	const ctx = await playwright.request.newContext({ baseURL: WEB });
	expect((await ctx.post('/api/test/sign-in-as', { data: { email: seed.lead_email } })).status()).toBe(204);
	return ctx;
}

const planRegion = (page: Page) => page.getByRole('region', { name: 'Plan' });
const PLAN = /^Yes to the plan/;

test('client_said_says_it_is_permanent_and_stays_open_until_the_answer', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);

	// The first answer is a refusal the person can fix, held back so the waiting state shows.
	let release!: () => void;
	const held = new Promise<void>((resolve) => (release = resolve));
	await page.route('**/api/projects/*/record', async (route) => {
		await held;
		await route.fulfill({
			status: 422,
			contentType: 'application/json',
			body: JSON.stringify({ error: 'agreed_before_project' })
		});
	});

	const dialog = await openSaid(page);
	await expect(dialog.getByTestId('record-permanent')).toContainText("Kestrel Films sees this. It can't be undone.");
	await expect(dialog.getByTestId('record-permanent')).toContainText('To correct it, record a new answer: both stay in the history.');
	await dialog.getByRole('radio', { name: PLAN }).check();
	await dialog.getByRole('radio', { name: 'Email' }).check();
	await dialog.getByLabel('Note for the record').fill('Riya agreed by email on Friday.');
	const record = dialog.getByTestId('said-record');
	await record.click();

	// While it is on its way the sheet stays, says so, and Escape does not close it.
	await expect(record).toHaveText('Recording');
	await page.keyboard.press('Escape');
	await expect(dialog).toBeVisible();
	release();

	// Refused: the sentence is inside the sheet and nothing typed is lost.
	await expect(dialog.getByRole('alert')).toContainText(
		"The date they agreed can't be more than a year before the project was created."
	);
	await expect(dialog.getByRole('radio', { name: 'Email' })).toBeChecked();
	await expect(dialog.getByLabel('Note for the record')).toHaveValue('Riya agreed by email on Friday.');

	// Closing with something written asks first.
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Keep writing' }).click();
	await expect(dialog.getByLabel('Note for the record')).toHaveValue('Riya agreed by email on Friday.');

	// The studio's own wording when the client confirmed meanwhile (P-9), also inside the sheet.
	await page.unroute('**/api/projects/*/record');
	await page.route('**/api/projects/*/record', (route) =>
		route.fulfill({ status: 409, contentType: 'application/json', body: JSON.stringify({ error: 'already_confirmed', part: 'plan' }) })
	);
	await record.click();
	await expect(dialog.getByRole('alert')).toContainText('The plan is confirmed already.');

	// Fixed (the server accepts it now): the same text records, and the sheet closes.
	await page.unroute('**/api/projects/*/record');
	await record.click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('plan-status')).toContainText('Recorded by Lena');
	await expect(planRegion(page)).toContainText('“Riya agreed by email on Friday.”');
});


test('an_empty_plan_or_a_missing_delivery_is_said_before_any_dialog', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const company = (await (await page.request.get('/api/companies')).json()).items[0].id;
	const made = await page.request.post('/api/projects', {
		data: { company_id: company, code: 'PRE-CHECK-1', name: 'Pre-check plan' }
	});
	const { id } = await made.json();
	await open(page, `/projects/${id}`);
	// Nothing to send or to record yet.
	await expect(page.getByRole('button', { name: /^Send/ })).toHaveCount(0);
	await page.locator('header').getByRole('button', { name: "Record the client's answer" }).click();
	await expect(said(page)).toContainText('Nothing waits for an answer');
	await page.keyboard.press('Escape');

	await addMilestone(page, { name: 'Storyboard', kind: 'review', start: '2030-04-01', end: '2030-04-05' });
	await expect(rowOf(page, 'Storyboard')).toBeVisible();
	await page.getByRole('button', { name: 'Close New milestone' }).click();
	await page.getByRole('button', { name: 'Send plan' }).click();
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(planRegion(page)).toContainText('The plan needs its final delivery milestone first.');
	// Recording says the same beside the answer and sends nothing.
	const dialog = await openSaid(page);
	await dialog.getByRole('radio', { name: PLAN }).check();
	await expect(dialog).toContainText('The plan needs its final delivery milestone first.');
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toBeVisible();
});

test('recording_from_draft_needs_the_right_to_send_too', async ({ page, playwright }) => {
	await lenaWith(playwright, ['project.view', 'client_decision.record']);
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	// A Draft: nothing to send (no right) and nothing to record (needs the right to send as well).
	await page.locator('header').getByRole('button', { name: "Record the client's answer" }).click();
	await expect(said(page)).toContainText('Nothing waits for an answer');
	await page.keyboard.press('Escape');
	await expect(page.getByRole('button', { name: /^Send/ })).toHaveCount(0);

	// Once the plan is Sent, recording its confirmation needs only the right to record.
	await fixture(page, 'sent');
	await open(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect((await openSaid(page)).getByRole('radio', { name: PLAN })).toBeVisible();
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'More for Alpha', exact: true }).click();
	await expect(page.getByRole('menuitem', { name: 'Review rounds' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: 'Send the plan again' })).toHaveCount(0);
});

test('a_project_nobody_can_sign_in_to_nudges_to_record_and_defaults_to_record', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	await expect(planRegion(page).getByTestId('record-nudge')).toContainText('Nobody at Kestrel Films can sign in to confirm.');

	// Record the confirmation; then the question about a date starts on "They already agreed".
	await recordSaid(await openSaid(page), [PLAN], 'Call');
	await expect(planRegion(page).getByTestId('record-nudge')).toHaveCount(0);

	await chooseFrom(page, 'Final delivery', 'Ask for a new date');
	const dialog = page.getByRole('dialog', { name: 'New date for Final delivery' });
	await expect(dialog.getByRole('radio', { name: 'They already agreed' })).toBeChecked();
	await expect(dialog.getByRole('button', { name: 'Record agreed change' })).toBeVisible();
	// The person can still choose to ask in the portal.
	await dialog.getByRole('radio', { name: 'Ask the client' }).check();
	await expect(dialog.getByRole('button', { name: 'Send request' })).toBeVisible();
});

test('with_a_client_who_can_confirm_the_form_still_starts_on_ask', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	await open(page);
	// Riya can confirm, so nothing nudges and the form asks in the portal.
	await expect(planRegion(page).getByTestId('record-nudge')).toHaveCount(0);
	await chooseFrom(page, 'Final delivery', 'Withdraw request');
	await page.getByRole('dialog').getByRole('button', { name: 'Withdraw request' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Request withdrawn' })).toBeVisible();
	await chooseFrom(page, 'Final delivery', 'Ask for a new date');
	await expect(page.getByRole('dialog').getByRole('radio', { name: 'Ask the client' })).toBeChecked();
});

test('someone_who_cannot_record_is_not_sent_here', async ({ page, playwright }) => {
	await lenaWith(playwright, ['project.view', 'plan.send', 'milestone.edit', 'client.invite']);
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	await expect(page.getByRole('button', { name: /Record the client's answer/ })).toHaveCount(0);
	const people = await openPeople(page);
	await expect(people.getByTestId('no-confirmer')).toHaveText(
		'Nobody at the client can confirm in the portal. A studio lead can record their decisions.'
	);
	await page.getByTestId('project-tab-overview').click();
	await planRegion(page).getByRole('button', { name: 'Send plan' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Send plan' }).click();
	await expect(
		page.getByTestId('toast').filter({
			hasText: 'Nobody at the client can confirm in the portal. A studio lead can record their confirmation when they agree.'
		})
	).toBeVisible();
	await expect(planRegion(page).getByTestId('record-nudge')).toHaveCount(0);
});

test('a_backdated_record_says_when_it_was_recorded_to_both_audiences', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	// Sent, so Riya is still on the project: a client taken off it gets a 404, never the history.
	await fixture(page, 'sent');
	await open(page);
	const agreed = istDay(-3);
	const dialog = await openSaid(page);
	await dialog.getByRole('button', { name: 'Change when they told you' }).click();
	await pickDate(dialog.getByLabel('When?'), agreed);
	await recordSaid(dialog, [PLAN], 'Meeting', 'Agreed in the Monday meeting.');
	// A project made today: agreeing three days earlier is within the one-year rule (owner answer P-1).
	await expect(dialog).toBeHidden();

	await expect(page.getByTestId('plan-status')).toContainText('Confirmed in a meeting');
	await open(page, `/projects/${seed.project_visible}/history`);
	const studioHistory = page.locator('ol.history > li:not(.month)').first();
	await expect(studioHistory).toContainText(
		`Plan confirmed for the client by Lena · agreed in a meeting · recorded ${dayShort(istDay())}`
	);
	await expect(studioHistory.locator('time')).toContainText(dayShort(agreed));
	// The day is not said twice on a line.
	await expect(studioHistory.locator('.line')).not.toContainText(`${dayShort(agreed)}`);

	// The client reads the same, without the studio person's name.
	const client = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(client, seed.client_email);
	await open(client, `/projects/${seed.project_visible}/history`);
	const entry = client.getByRole('list', { name: 'History' }).getByRole('listitem').first();
	await expect(entry).toContainText(
		`Plan confirmed in a meeting. Added by the studio, ${dayShort(istDay())}`
	);
	expect(await client.locator('body').innerText()).not.toContain('Lena');
	await client.context().close();
});

test('a_client_decision_is_tagged_client_in_the_studio_history', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	const fx = await fixture(page, 'sent');
	// Riya confirms the sent plan herself.
	const riya = await playwright.request.newContext({ baseURL: WEB });
	expect((await riya.post('/api/test/sign-in-as', { data: { email: seed.client_email } })).status()).toBe(204);
	const confirmed = await riya.post(`/api/projects/${seed.project_visible}/plan/confirm`, { data: { version: fx.plan_version } });
	expect(confirmed.ok(), await confirmed.text()).toBeTruthy();
	await riya.dispose();
	await open(page, `/projects/${seed.project_visible}/history`);
	await expect(page.locator('ol.history > li:not(.month)').first()).toContainText(
		'Plan confirmed by Riya (client)'
	);
});

test('the_studio_ui_reads_instants_in_en_gb_in_the_viewers_zone_with_its_label', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'sent');
	await open(page);
	// "Sent 30 Nov 2026, 16:37 IST" (the viewer's own zone, labelled; SPEC-5): day first,
	// 24-hour clock, never "Nov 30, 2026, 4:37 PM".
	const status = (await page.getByTestId('plan-status').innerText()).replace(/\s+/g, ' ');
	expect(status).toMatch(/Sent \d{1,2} [A-Z][a-z]{2} \d{4}, \d{2}:\d{2} [A-Z][A-Za-z+\d:]*, waiting/);
	expect(status).not.toMatch(/\b[AP]M\b/);
});

test('the_internal_kind_says_clients_see_its_name_and_status', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'draft_no_client');
	await open(page);
	await page.getByRole('button', { name: 'Add milestone' }).click();
	const add = panelOf(page);
	await expect(add).not.toContainText('Clients see this name and its status');
	await pickOption(add.getByLabel('Kind'), 'Internal');
	await expect(add).toContainText('Clients see this name and its status');
	// The panel of an internal milestone says it too; a client one does not.
	await expect(await openMilestone(page, 'Modelling')).toContainText('Clients see this name and its status');
	await expect(await openMilestone(page, 'Layout review')).not.toContainText('Clients see this name and its status');
});

test('a_decision_that_waits_for_the_plan_says_why_approve_is_missing', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'request_pending');
	// Add a client milestone after the delivery: the plan reopens, and is sent again with the request still waiting.
	const lead = await leadApi(playwright);
	// UX D4: in date order (the default) Final delivery is always last, so a client milestone after
	// it could never be sent; the order by hand keeps it after the delivery, as this spec needs.
	const manual = await lead.put(`/api/projects/${seed.project_visible}/milestones/order`, { data: { order: 'manual' } });
	expect(manual.ok(), await manual.text()).toBeTruthy();
	const added = await lead.post(`/api/projects/${seed.project_visible}/milestones`, {
		data: { name: 'Aftercare', kind: 'review', planned_start: '2030-04-21', planned_end: '2030-04-22' }
	});
	expect(added.ok(), await added.text()).toBeTruthy();
	const sent = await lead.post(`/api/projects/${seed.project_visible}/plan/send`);
	expect(sent.ok(), await sent.text()).toBeTruthy();
	await lead.dispose();

	await open(page);
	const panel = await openMilestone(page, 'Final delivery');
	await expect(panel.getByTestId('pending-request')).toContainText('Waiting for the client');
	await panel.getByRole('button', { name: "Record the client's answer" }).click();
	const dialog = said(page);
	// Yes alone waits for the plan; no can be recorded now.
	await dialog.getByRole('radio', { name: 'Call' }).check();
	await dialog.getByRole('radio', { name: /^Yes to Wed/ }).check();
	await dialog.getByTestId('said-record').click();
	await expect(dialog.getByRole('alert')).toContainText('The plan waits for them too.');
	await recordSaid(dialog, [/^No to Wed/], 'Call');
	await expect(panel.getByTestId('pending-request')).toHaveCount(0);
});

test('the_client_reads_refusals_in_the_clients_words', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await fixture(page, 'sent');
	await signInAs(page, seed.client_email);
	await open(page);
	await page.route('**/plan/confirm', (route) =>
		route.fulfill({ status: 422, contentType: 'application/json', body: JSON.stringify({ error: 'already_confirmed' }) })
	);
	// One tap (owner answer 8): no second question.
	await page.getByRole('button', { name: 'Confirm these dates' }).click();
	await expect(page.getByTestId('form-message')).toContainText(
		'These dates were confirmed a moment ago. The page now shows it.'
	);
});

test('admin_people_says_which_projects_were_left_without_a_decider', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	// The API reports what a change left behind; here it is the answer to the deactivation.
	await page.route('**/api/admin/users/*', (route) => {
		if (route.request().method() !== 'PATCH') return route.continue();
		return route.fulfill({
			status: 200,
			contentType: 'application/json',
			body: JSON.stringify({ notices: [{ code: 'no_client_confirmer', projects: ['Alpha', 'Beta'] }] })
		});
	});
	// Nothing was waiting on Riya before, but she never signed in, so she could not be
	// reactivated: the question comes first. The notice from the API still names the projects the
	// change left without a decider.
	await page.getByRole('button', { name: 'More for Riya' }).click();
	await page.getByRole('menuitem', { name: 'Deactivate' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Deactivate' }).click();
	await expect(page.getByTestId('people-notice')).toHaveText(
		'Nobody at the client can confirm or decide in the portal now on Alpha and Beta. Record their decisions in each project.'
	);
});

test('the labels of Client said are plain text, not drawn as input boxes', async ({ page }) => {
	await fixture(page, 'sent');
	await signInAs(page, seed.lead_email);
	await open(page);
	const dialog = await openSaid(page);
	await dialog.getByRole('button', { name: 'Change when they told you' }).click();
	for (const name of ['When?', 'Note for the record']) {
		const label = dialog.locator('label', { hasText: name });
		const box = await label.evaluate((el) => {
			const c = getComputedStyle(el);
			return { border: c.borderTopWidth, minHeight: c.minHeight, background: c.backgroundColor };
		});
		expect(box.border, `${name} has no border`).toBe('0px');
		expect(box.minHeight, `${name} is not a 48px box`).not.toBe('48px');
		expect(box.background, `${name} has no fill`).toBe('rgba(0, 0, 0, 0)');
	}
	await page.screenshot({ path: 'test-results/client-said.png' });
});
