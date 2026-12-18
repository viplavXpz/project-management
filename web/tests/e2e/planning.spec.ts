import { expect, test, type Page, type PlaywrightWorkerArgs } from '@playwright/test';
import { API, WEB } from './stack';
import { addMilestone, chooseFrom, newRow, openInvite, openMilestone, openPeople, openSettings, pickPeople, rowOf } from './studio-helpers';
import { pickDate, pickOption } from './controls';
import { findButton, findDialog, goTo } from './nav';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

type Playwright = PlaywrightWorkerArgs['playwright'];


interface Seed {
	admin_email: string;
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
	project_hidden: string;
}
let seed: Seed;

// A clean studio for every test: Admin Asha, Lead Lena, Artist Arjun, client lead Riya (on Alpha),
// projects Alpha (with a plan ready to send) and Beta, and a "3D product video" template.
test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

/** Sign in as a seeded person (the browser cannot do Google sign-in). */
async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

/** Open a page and wait until its JavaScript is running. */
async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

/** Call the API as the signed-in person (the browser context carries the session cookie). */
async function apiCall(page: Page, method: 'post' | 'put' | 'patch', path: string, data?: unknown) {
	const res = await page.request[method](path, data === undefined ? {} : { data });
	return res;
}

test('lead creates a project in five fields @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	await page.getByRole('link', { name: 'New project' }).click();
	await expect(page).toHaveURL(/\/projects\/new$/);
	await page.locator('html[data-hydrated]').waitFor();

	await page.getByRole('combobox', { name: 'Company', exact: true }).fill('kestrel films');
	await page.getByLabel('Project name').fill('Spring film');
	await pickDate(page.getByLabel('Delivery date'), '2030-03-29');
	const person = page.getByTestId('client-person').first();
	await person.getByLabel('Person 1 name', { exact: true }).fill('Maya Shah');
	await person.getByLabel('Person 1 email or WhatsApp number').fill('maya@kestrel.com');
	// Everything else is the studio's usual, shown and marked; the code is made by itself and never
	// asked for. UX 2.1: "Plan template" and "Review rounds" on the studio side.
	await expect(page.getByRole('group', { name: 'Plan template' }).getByRole('button', { name: '3D product video', pressed: true })).toBeVisible();
	const settings = page.getByTestId('draft-settings');
	await expect(settings).toContainText('3 review rounds included');
	await expect(settings).toContainText('Anyone at the client');
	await expect(page.getByLabel(/code/i)).toHaveCount(0);
	await expect(page.getByText('The client is told nothing until you send the plan.')).toBeVisible();
	await page.getByRole('button', { name: 'Create project' }).click();

	await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
	await expect(page.getByRole('heading', { name: 'Spring film' })).toBeVisible();
	await expect(page.locator('header').getByText('Kestrel Films')).toBeVisible();
	// The template's milestones with real dates up to the delivery: the plan can go at once.
	await expect(page.getByTestId('milestone')).toHaveCount(3);
	await expect(rowOf(page, 'Final delivery')).toContainText('29 Mar 2030');
	await expect(page.getByText('Template dates')).toHaveCount(0);
	await expect(page.getByText('Maya Shah has not signed in yet: the invitation goes to them with the plan in it.')).toBeVisible();
});

test('a new project starts with no client chosen', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	const client = page.getByRole('combobox', { name: 'Company', exact: true });
	await expect(client).toHaveValue('');
	await page.getByLabel('Project name').fill('No company');
	await page.getByRole('button', { name: 'Create' }).click();
	await expect(page.getByText('Type the client’s name.')).toBeVisible();
	await expect(page.getByText('Choose the delivery date.')).toBeVisible();
	await expect(client).toBeFocused();
	await expect(page).toHaveURL(/\/projects\/new$/);
});

test('a typed name says whether it is a new client', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	const client = page.getByRole('combobox', { name: 'Company', exact: true });
	await client.fill('Kestrel Films');
	await expect(page.getByText(/will be created/)).toHaveCount(0);
	await client.fill('Falcon Films');
	await expect(page.getByText('New client: Falcon Films will be created')).toBeVisible();
});

test("the home lists what waits on the client; Find (not a box of Home's own) finds a project", async ({ page }) => {
	await signInAs(page, seed.admin_email);
	// Send Alpha's plan: it now waits on the client.
	const sent = await apiCall(page, 'post', `/api/projects/${seed.project_visible}/plan/send`);
	expect(sent.status()).toBe(200);
	await open(page, '/');
	const waiting = page.getByTestId('waiting').getByTestId('thing');
	await expect(waiting).toHaveCount(1);
	await expect(waiting).toContainText('Kestrel Films: confirm the plan');
	const running = page.getByTestId('running').getByTestId('running-row');
	await expect(running).toHaveCount(2);

	// UI redesign (spec Part 2, the Projects row): Home's "Find a project" box is replaced by Find.
	await expect(page.getByRole('searchbox', { name: 'Find a project' })).toHaveCount(0);
	await findButton(page).click();
	await page.keyboard.type('bet');
	await expect(findDialog(page).getByRole('group', { name: 'Projects' }).getByRole('option', { name: /^Beta\b/ })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(findDialog(page)).toHaveCount(0);
	await expect(running).toHaveCount(2);
	// Links of older summaries still land here.
	await open(page, '/?filter=waiting');
	await expect(waiting).toHaveCount(1);
});

test('the board view and the project code are gone, the old address still opens the home', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/?view=board');
	await expect(page.getByTestId('running').getByRole('link', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Board', exact: true })).toHaveCount(0);
	await expect(page.locator('main')).not.toContainText('KES-1');
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.locator('main')).not.toContainText('KES-1');
});

test.describe('on a 375px phone', () => {
	test.use({ viewport: { width: 375, height: 812 } });

	test('projects home and the new project form fit the screen', async ({ page }) => {
		await signInAs(page, seed.lead_email);
		for (const url of ['/', '/projects/new']) {
			await open(page, url);
			const fits = await page.evaluate(
				() => document.documentElement.scrollWidth <= window.innerWidth
			);
			expect(fits, `no horizontal scrolling at 375px on ${url}`).toBe(true);
		}
	});
});

// ---------------------------------------------------------------------------------------------
// The studio's project page: the plan editor, sending the plan, date changes, delays, the note
// ---------------------------------------------------------------------------------------------

/** The client lead confirms the plan through the API, in their own browser session. */
async function clientConfirms(playwright: Playwright, projectId: string, email: string, version = 1) {
	const ctx = await playwright.request.newContext({ baseURL: WEB });
	const signedIn = await ctx.post('/api/test/sign-in-as', { data: { email } });
	expect(signedIn.status()).toBe(204);
	const res = await ctx.post(`/api/projects/${projectId}/plan/confirm`, { data: { version } });
	expect(res.status(), 'the client must be able to confirm').toBe(200);
	await ctx.dispose();
}

/** Send the plan through its confirmation, which lists the dates the client will be asked to confirm. */
async function sendPlan(page: Page) {
	await page.getByRole('button', { name: 'Send plan', exact: true }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Send the plan to the client?');
	await dialog.getByRole('button', { name: 'Send plan' }).click();
	await expect(dialog).toBeHidden();
}

test('lead builds a plan, assigns an artist and sends it @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Not sent Kestrel Films sees nothing until you send it');

	await addMilestone(page, { name: 'Rigging', kind: 'internal', start: '2030-03-02', end: '2030-03-05' });
	await expect(rowOf(page, 'Rigging')).toBeVisible();

	// In the row itself, with Undo.
	await pickPeople(page, rowOf(page, 'Layout review'), 'Layout review', [/Arjun/]);
	await expect(page.getByTestId('toast').filter({ hasText: 'People saved' })).toBeVisible();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(rowOf(page, 'Layout review')).toContainText('Arjun');
	await expect(rowOf(page, 'Modelling')).toContainText('Nobody on it yet');

	// The confirmation lists the client-facing dates only, never internal work.
	await page.getByRole('button', { name: 'Send plan', exact: true }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Send the plan to the client?');
	await expect(dialog).toContainText('Layout review:');
	await expect(dialog).not.toContainText('Modelling');
	await expect(dialog).not.toContainText('Rigging');
	await dialog.getByRole('button', { name: 'Send plan' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Plan sent.' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(page.getByTestId('plan-status')).toContainText('waiting for Kestrel Films');
});

test('an agreed date is locked after the client confirms @ci', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await clientConfirms(playwright, seed.project_visible, seed.client_email);

	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed');
	const review = await openMilestone(page, 'Layout review');
	await expect(review.getByTestId('agreed-date')).toContainText('14 Mar 2030');
	await expect(review.getByLabel('Kind')).toBeDisabled();
	await expect(review.getByRole('button', { name: 'Ask for a new date' })).toBeVisible();
	// A later end never saves by itself: it opens the question to the client.
	await pickDate(review.getByLabel('Ends'), '2030-03-18');
	await review.getByRole('button', { name: 'Save milestone' }).click();
	const ask = page.getByRole('dialog', { name: 'New date for Layout review' });
	await expect(ask.getByLabel('New date')).toContainText('18 Mar 2030');
	await ask.getByRole('button', { name: 'Cancel' }).click();
	await pickDate(review.getByLabel('Ends'), '2030-03-14');
	// The internal milestone has nothing locked.
	const modelling = await openMilestone(page, 'Modelling');
	await expect(modelling.getByTestId('agreed-date')).toHaveCount(0);
});

test('editing a sent plan shows the withdrawn banner', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	const review = await openMilestone(page, 'Layout review');
	await pickDate(review.getByLabel('Ends'), '2030-03-13');
	await review.getByRole('button', { name: 'Save milestone' }).click();
	// Saving a change the client sees warns first that it takes the plan back to Draft.
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Change the plan sent to the client?');
	await dialog.getByRole('button', { name: 'Save and withdraw plan' }).click();
	await expect(page.getByTestId('plan-status')).toContainText('Changed after it was sent. Send it again');
});

test('lead raises a date-change request', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await clientConfirms(playwright, seed.project_visible, seed.client_email);

	await open(page, `/projects/${seed.project_visible}`);
	await chooseFrom(page, 'Layout review', 'Ask for a new date');
	const ask = page.getByRole('dialog', { name: 'New date for Layout review' });
	await pickDate(ask.getByLabel('New date'), '2030-03-18');
	await ask.getByLabel('Reason for the client').fill('Assets arrived late');
	await ask.getByRole('button', { name: 'Send request' }).click();

	await expect(ask).toBeHidden();
	await expect(rowOf(page, 'Layout review')).toContainText('Move to Mon 18 Mar 2030: waiting for the client');
	// The header says why, not only that.
	await expect(page.getByTestId('health')).toContainText('At risk: the move of Layout review to Mon 18 Mar 2030 is not answered yet');
});

test('the studio note saves and clears', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByRole('button', { name: 'Write a note to the client' }).click();
	const dialog = page.getByRole('dialog', { name: 'Note to the client' });
	const field = dialog.getByLabel('One line the client sees on Alpha');
	await field.fill('Render queue is busy this week');
	await dialog.getByRole('button', { name: 'Save note' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Note saved' })).toBeVisible();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByText('Note to the client: “Render queue is busy this week”')).toBeVisible();
	await page.getByRole('button', { name: 'Change the note to the client' }).click();
	await expect(field).toHaveValue('Render queue is busy this week');
	// Typed text is not lost without a question.
	await field.fill('Something else');
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Keep writing' }).click();
	await expect(field).toHaveValue('Something else');
	await dialog.getByRole('button', { name: 'Clear' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Note cleared' })).toBeVisible();
	await expect(page.getByText('No note to the client.')).toBeVisible();
});

test('a client delay can be recorded and is listed', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByTestId('project-settings').getByRole('button', { name: /^See or add one/ }).click();
	await pickDate(page.getByLabel('Expected on'), '2030-03-04');
	await pickDate(page.getByLabel('Arrived on'), '2030-03-06');
	await page.getByLabel(/^Note/).fill('Feedback two days late');
	await page.getByRole('button', { name: 'Record delay' }).click();
	await expect(page.getByTestId('delay-flag')).toContainText('2 days late');
});

test('an artist sees the project but cannot change the plan', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await expect(rowOf(page, 'Layout review')).toBeVisible();
	await expect(page.getByRole('button', { name: /Send plan|Give all to|Add milestone|Record the client's answer/ })).toHaveCount(0);
	// Nothing in the row can be changed, and the panel is for reading.
	await expect(rowOf(page, 'Layout review').getByRole('button', { name: /change/ })).toHaveCount(0);
	const panel = await openMilestone(page, 'Layout review');
	await expect(panel.getByRole('textbox')).toHaveCount(0);
	await expect(panel.getByRole('button', { name: /Save|Remove|Ask/ })).toHaveCount(0);
	// The delays panel is for the studio's leads, also by its address.
	await open(page, `/projects/${seed.project_visible}?open=delays`);
	await expect(page.getByLabel('Expected on')).toHaveCount(0);
});

// ---------------------------------------------------------------------------------------------
// The client's project page and the admin screens
// ---------------------------------------------------------------------------------------------

/** A browser-less session for the lead, to set the scene through the API. */
async function leadSession(playwright: Playwright) {
	const ctx = await playwright.request.newContext({ baseURL: WEB });
	const res = await ctx.post('/api/test/sign-in-as', { data: { email: seed.lead_email } });
	expect(res.status()).toBe(204);
	return ctx;
}

async function leadSendsPlan(playwright: Playwright) {
	const ctx = await leadSession(playwright);
	const res = await ctx.post(`/api/projects/${seed.project_visible}/plan/send`);
	expect(res.status()).toBe(200);
	return ctx;
}

test.describe('on a 375px phone', () => {
	test.use({ viewport: { width: 375, height: 812 } });

	test('client confirms the plan on a phone', async ({ page, playwright }) => {
		await (await leadSendsPlan(playwright)).dispose();
		await signInAs(page, seed.client_email);
		await open(page, `/projects/${seed.project_visible}`);

		const action = page.getByRole('region', { name: 'Your turn' });
		await expect(action).toContainText('Your turn: confirm the dates');
		await expect(action).toContainText('Layout review');
		await expect(action).not.toContainText('Modelling');
		const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
		expect(fits, 'no horizontal scrolling at 375px').toBe(true);

		// One tap (owner answer 8).
		await action.getByRole('button', { name: 'Confirm these dates' }).click();
		await expect(action).toContainText('Nothing for you right now');
		await expect(page.getByRole('region', { name: 'Steps' })).toContainText('Date');
	});
});

test('the confirm button works from the keyboard with a visible focus ring', async ({ page, playwright }) => {
	await (await leadSendsPlan(playwright)).dispose();
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}`);
	const confirm = page.getByRole('button', { name: 'Confirm these dates' });
	await confirm.focus();
	const outline = await confirm.evaluate((el) => getComputedStyle(el).outlineStyle);
	expect(outline).not.toBe('none');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('region', { name: 'Your turn' })).toContainText('Nothing for you right now');
});

test('a client declines a date change and the old date stands', async ({ page, playwright }) => {
	const lead = await leadSendsPlan(playwright);
	await clientConfirms(playwright, seed.project_visible, seed.client_email);
	const list = await (await lead.get(`/api/projects/${seed.project_visible}/milestones`)).json();
	const review = list.find((m: { name: string }) => m.name === 'Layout review');
	const asked = await lead.post(`/api/projects/${seed.project_visible}/date-changes`, {
		data: { milestone_id: review.id, to_date: '2030-03-18', reason: 'Assets arrived late' }
	});
	expect(asked.status()).toBe(201);
	await lead.dispose();

	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}`);
	const action = page.getByRole('region', { name: 'Your turn' });
	await expect(action).toContainText('move Layout review to');
	await expect(action).toContainText('Assets arrived late');
	// No opens the optional reason; its button says what stays.
	await action.getByRole('button', { name: /^No, keep/ }).click();
	await action.getByRole('button', { name: 'No, keep Thu 14 Mar 2030' }).click();
	await expect(action).toContainText('Nothing for you right now');
	await expect(page.getByRole('region', { name: 'Steps' })).toContainText('Thu 14 Mar 2030');
	await page.getByRole('link', { name: 'History' }).click();
	await expect(page.getByRole('list', { name: 'History' })).toContainText(
		// UX 11.5: the client reads her own answer as "by you".
		'New date for Layout review declined: 14 Mar 2030 to 18 Mar 2030, by you'
	);
});

test('a client never sees artist names, tasks or the dates of internal work @ci', async ({ page, playwright }) => {
	const lead = await leadSession(playwright);
	const list = await (await lead.get(`/api/projects/${seed.project_visible}/milestones`)).json();
	const review = list.find((m: { name: string }) => m.name === 'Layout review');
	const people = await (await lead.get(`/api/projects/${seed.project_visible}/assignable-people`)).json();
	const arjun = people.find((p: { name: string }) => p.name === 'Arjun');
	const made = await lead.post(`/api/projects/${seed.project_visible}/milestones/${review.id}/tasks`, {
		data: { name: 'Blocking pass', planned_start: '2030-03-09', planned_end: '2030-03-11', assignee_user_id: arjun.user_id }
	});
	expect(made.status()).toBe(201);
	await (await lead.post(`/api/projects/${seed.project_visible}/plan/send`)).ok();
	await lead.dispose();

	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}`);
	const body = page.locator('body');
	await expect(body).toContainText('Layout review');
	await expect(body).not.toContainText('Arjun');
	await expect(body).not.toContainText('Blocking pass');
	// UX 11.3: an internal milestone without a client date is not shown to the client at all (it
	// was shown by name and status, with no date).
	await expect(page.getByTestId('step').filter({ hasText: 'Modelling' })).toHaveCount(0);
});

test('a client cannot open the admin screens @ci', async ({ page }) => {
	await signInAs(page, seed.client_email);
	for (const url of ['/settings/calendar', '/settings/clients']) {
		await page.goto(url);
		await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	}
});

test('admin edits the working calendar and adds a holiday, kept until the one Save', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/calendar');
	await expect(page.getByLabel('Saturday')).toBeChecked();
	await expect(page.getByLabel('Sunday')).not.toBeChecked();
	await page.getByLabel('Saturday').uncheck();
	await pickDate(page.getByLabel('Holiday date'), '2030-12-25');
	await page.getByLabel('Holiday name').fill('Christmas');
	await page.getByRole('button', { name: 'Add holiday' }).click();
	await expect(page.getByTestId('holiday-row').filter({ hasText: 'Christmas' })).toBeVisible();
	// Nothing is kept until Save (one Save on every settings page).
	await page.getByRole('group', { name: 'Save' }).getByRole('button', { name: 'Save', exact: true }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Saved' })).toBeVisible();

	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByLabel('Saturday')).not.toBeChecked();
	await expect(page.getByTestId('holiday-row').filter({ hasText: 'Christmas' })).toBeVisible();
});

test('admin adds a client company', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/clients');
	await expect(page.getByText('Kestrel Films')).toBeVisible();
	await page.getByRole('button', { name: 'Add company' }).click();
	await page.getByRole('dialog').getByLabel('Company name').fill('Falcon Films');
	await page.getByRole('dialog').getByRole('button', { name: 'Add company' }).click();
	// The list shows it (the success toast names it too).
	await expect(page.getByTestId('company-row').filter({ hasText: 'Falcon Films' })).toBeVisible();
	// A duplicate (any letter case) is explained in plain words.
	await page.getByRole('button', { name: 'Add company' }).click();
	await page.getByRole('dialog').getByLabel('Company name').fill('falcon films');
	await page.getByRole('dialog').getByRole('button', { name: 'Add company' }).click();
	await expect(page.getByRole('dialog').getByRole('alert')).toContainText('already exists');
});

test('a client row opens the company page with its projects and who can sign in', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/clients');
	const row = page.getByTestId('company-row').filter({ hasText: 'Kestrel Films' });
	await expect(row).toContainText('project');
	await row.getByRole('link', { name: 'Kestrel Films' }).click();
	await expect(page).toHaveURL(/\/companies\/[0-9a-f-]{36}$/);
	await expect(page.getByRole('heading', { name: 'Projects' })).toBeVisible();
	await expect(page.getByTestId('company-project').getByRole('link', { name: 'Alpha' }).first()).toHaveAttribute('href', `/projects/${seed.project_visible}`);
	await expect(page.getByRole('heading', { name: 'Who can sign in' })).toBeVisible();
	await expect(page.getByTestId('sign-in-person').filter({ hasText: 'Riya' }).first()).toBeVisible();
});

// ---------------------------------------------------------------------------------------------
// QA pass (29 Nov 2026): the blockers and the most visible problems the browser testers found
// ---------------------------------------------------------------------------------------------

test('a lead takes a project with no template all the way to the client', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	await page.getByRole('combobox', { name: 'Company', exact: true }).fill('Kestrel Films');
	await page.getByLabel('Project name').fill('Hand-built plan');
	await pickDate(page.getByLabel('Delivery date'), '2030-04-10');
	await page.getByRole('group', { name: 'Plan template' }).getByRole('button', { name: 'No plan template' }).click();
	await expect(page.getByTestId('draft-row')).toHaveCount(1);
	await page.getByRole('button', { name: 'Create project' }).click();
	await expect(page.getByRole('heading', { name: 'Hand-built plan' })).toBeVisible();
	await page.locator('html[data-hydrated]').waitFor();
	// The plan is its final delivery on that day; a second one is not offered.
	await expect(rowOf(page, 'Final delivery')).toContainText('10 Apr 2030');
	await page.getByRole('button', { name: 'Add milestone' }).click();
	await newRow(page).getByLabel(/^Kind of /).click();
	await expect(page.getByRole('option', { name: 'Internal' })).toBeVisible();
	await expect(page.getByRole('option', { name: 'Final delivery' })).toHaveCount(0);
	await page.getByRole('option', { name: 'Review' }).click();
	await newRow(page).getByRole('button', { name: /^Cancel/ }).click();
	await expect(newRow(page)).toHaveCount(0);

	// No client login yet: the plan still goes (Plan 3B D8), and the page says the studio can
	// record the client's confirmation when they agree.
	const people = await openPeople(page);
	await expect(people.getByTestId('no-confirmer')).toBeVisible();
	// People is its own page now: the plan is sent from the overview.
	await page.getByTestId('project-tab-overview').click();
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(page.getByTestId('toast').filter({ hasText: 'Nobody at the client can confirm in the portal' })).toBeVisible();

	// Invite one from the project page.
	await openPeople(page);
	const invite = await openInvite(page);
	await invite.getByLabel('Name').fill('Kim Client');
	await invite.getByLabel('Email or WhatsApp number').fill('kim@kestrel.example');
	await pickOption(invite.getByLabel('Role', { exact: true }), 'Client lead');
	await invite.getByRole('button', { name: 'Send invitation' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Invitation sent to Kim Client' })).toBeVisible();
	await expect(people.getByTestId('project-person')).toContainText('Kim Client');
	await expect(people.getByTestId('project-person')).toContainText('Invited');
	// Someone at the client can now confirm the plan that waits for them.
	await expect(people.getByTestId('no-confirmer')).toHaveCount(0);
	await page.getByTestId('project-tab-overview').click();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
});

test('a lead can open the settings page for client companies', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	// UX 2.1: the page is "Client companies" (was "Clients").
	await goTo(page, 'Client companies', { area: 'Settings' });
	await expect(page).toHaveURL(/\/settings\/clients$/);
	await expect(page.getByRole('heading', { name: 'Client companies', level: 1 })).toBeVisible();
	// The old address opens Settings at the lead's first page (Clients); People stays closed to a lead.
	await page.goto('/admin');
	await expect(page).toHaveURL(/\/settings\/clients$/);
	await page.goto('/admin/people');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('an error appears next to the card that caused it and keeps what was typed', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = await openMilestone(page, 'Final delivery');
	await card.getByLabel('Name').fill('Final delivery (renamed)');
	await pickDate(card.getByLabel('Starts'), '2030-03-25');
	await pickDate(card.getByLabel('Ends'), '2030-03-21');
	await card.getByRole('button', { name: 'Save milestone' }).click();
	await expect(card.getByRole('alert')).toContainText('start date must not be after the end date');
	await expect(card.getByLabel('Name')).toHaveValue('Final delivery (renamed)');
});

test('removing a milestone asks first, and cancelling keeps it', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await chooseFrom(page, 'Modelling', 'Remove');
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Remove “Modelling”?');
	await page.keyboard.press('Escape');
	await expect(rowOf(page, 'Modelling')).toBeVisible();
	await chooseFrom(page, 'Modelling', 'Remove');
	await dialog.getByRole('button', { name: 'Remove milestone' }).click();
	await expect(rowOf(page, 'Modelling')).toHaveCount(0);
	await expect(page.getByTestId('toast').filter({ hasText: 'Milestone removed' })).toBeVisible();
});

test('a very long name never makes the page scroll sideways', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const res = await page.request.post('/api/projects', {
		data: {
			company_id: (await (await page.request.get('/api/companies')).json()).items[0].id,
			code: 'QA-LONG',
			name: 'Q'.repeat(120)
		}
	});
	expect(res.status()).toBe(201);
	const { id } = await res.json();
	for (const width of [375, 768, 1280]) {
		await page.setViewportSize({ width, height: 900 });
		for (const url of ['/', `/projects/${id}`, `/projects/${id}?open=people`, '/settings/clients']) {
			await open(page, url);
			const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
			expect(fits, `${url} at ${width}px`).toBe(true);
		}
	}
});

test('the sign-in form checks the address before claiming a code was sent', async ({ page }) => {
	await open(page, '/sign-in');
	await page.getByLabel('Email or WhatsApp number').fill('not an email');
	await page.getByRole('button', { name: 'Send me a code' }).click();
	await expect(page.getByRole('alert')).toContainText('Enter your email address');
	await expect(page).toHaveURL(/\/sign-in(\?|$)/);
	// The code page without a request goes back to sign-in.
	await page.goto('/sign-in/code');
	await expect(page).toHaveURL(/\/sign-in\?return_to=/);
});

test('a lead edits project details, archives the project and brings it back', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const details = await openSettings(page);
	await details.getByLabel('Project name').fill('Alpha renamed');
	await details.getByLabel('Review rounds included').fill('5');
	await details.getByRole('button', { name: 'Save these settings' }).click();
	await expect(page.getByRole('heading', { name: 'Alpha renamed' })).toBeVisible();
	await expect(page.getByText('Rounds used 0 of 5')).toBeVisible();

	await chooseFrom(page, 'Alpha renamed', 'Archive project');
	await page.getByRole('dialog').getByRole('button', { name: 'Archive project' }).click();
	await expect(page).toHaveURL(/\/$/);
	await expect(page.getByTestId('running').getByRole('link', { name: 'Alpha renamed' })).toHaveCount(0);
	await page.getByRole('link', { name: 'Show archived projects' }).click();
	await page.getByTestId('archived').getByRole('link', { name: 'Alpha renamed' }).click();
	await expect(page.getByText('This project is archived')).toBeVisible();
	await page.locator('html[data-hydrated]').waitFor();
	await chooseFrom(page, 'Alpha renamed', 'Bring back from the archive');
	await expect(page.getByText('This project is archived')).toHaveCount(0);
});

test('adding a client milestone to a sent plan warns first that it withdraws the plan', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	await addMilestone(page, { name: 'Colour review', kind: 'review', start: '2030-03-10', end: '2030-03-12' });
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Change the plan sent to the client?');
	// Cancelled: nothing is added and the plan stays with the client.
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	await expect(rowOf(page, 'Colour review')).toHaveCount(0);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	// What was typed is still there.
	await newRow(page).getByRole('button', { name: 'Add it' }).click();
	await dialog.getByRole('button', { name: 'Add and withdraw plan' }).click();
	await expect(rowOf(page, 'Colour review')).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Changed after it was sent');
});

test('moving a client milestone in a sent plan warns first that it withdraws the plan', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	// UX D4: rows move by hand only in the order by hand (date order sorts them itself).
	const manual = await page.request.put(`/api/projects/${seed.project_visible}/milestones/order`, { data: { order: 'manual' } });
	expect(manual.ok(), await manual.text()).toBeTruthy();
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	await chooseFrom(page, 'Layout review', 'Move up');
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Change the plan sent to the client?');
	await dialog.getByRole('button', { name: 'Save and withdraw plan' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Order saved' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Changed after it was sent');
	await expect(page.getByTestId('milestone').first()).toHaveAttribute('data-name', 'Layout review');
});

/**
 * A freelancer, Farah, who has signed in once (so her account is active): the admin invites her
 * with the Artist role and she accepts by signing in with the emailed code. Returns her user id.
 */
async function activeFreelancer(playwright: Playwright): Promise<string> {
	const email = 'farah@freelance.example';
	const admin = await playwright.request.newContext({ baseURL: WEB });
	expect((await admin.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	const roles: { id: string; builtin_key?: string }[] = await (await admin.get('/api/admin/roles')).json();
	// A freelancer holds the Freelancer role: the Artist role runs projects, which no freelancer may.
	const freelancer = roles.find((r) => r.builtin_key === 'freelancer');
	expect(freelancer, 'the built-in Freelancer role').toBeTruthy();
	const invited = await admin.post('/api/admin/invitations/studio', {
		data: { display_name: 'Farah', email, role_id: freelancer!.id, is_freelancer: true, access_ends_on: '2031-12-31' }
	});
	expect(invited.status()).toBe(201);
	await admin.dispose();

	// She signs in with a code, which accepts the invitation.
	const farah = await playwright.request.newContext({ baseURL: WEB });
	const latest = async () => {
		const res = await farah.get(`${API}/api/test/last-email`, { params: { to: email } });
		return res.ok() ? (/(\d{6})/.exec((await res.json()).text)?.[1] ?? null) : null;
	};
	const asked = await farah.post('/api/auth/code/request', { data: { identifier: email, channel: 'email' } });
	expect(asked.status()).toBe(202);
	const { challenge_id } = await asked.json();
	let code: string | null = null;
	for (let i = 0; i < 40 && !code; i++) {
		code = await latest();
		if (!code) await new Promise((r) => setTimeout(r, 250));
	}
	expect(code, 'the sign-in code was emailed').toBeTruthy();
	expect((await farah.post('/api/auth/code/verify', { data: { challenge_id, code } })).status()).toBe(204);
	const me = await (await farah.get('/api/me')).json();
	await farah.dispose();
	return me.user_id;
}

test('someone whose access ended stays visible on their work and can be taken off it', async ({ page, playwright }) => {
	const farahId = await activeFreelancer(playwright);
	const lead = await leadSession(playwright);
	const list = await (await lead.get(`/api/projects/${seed.project_visible}/milestones`)).json();
	const modelling = list.find((m: { name: string }) => m.name === 'Modelling');
	const review = list.find((m: { name: string }) => m.name === 'Layout review');
	const assigned = await lead.put(`/api/projects/${seed.project_visible}/milestones/${modelling.id}/assignees`, {
		data: { user_ids: [farahId] }
	});
	expect(assigned.status()).toBe(204);
	const made = await lead.post(`/api/projects/${seed.project_visible}/milestones/${review.id}/tasks`, {
		data: { name: 'Blocking pass', planned_start: '2030-03-09', planned_end: '2030-03-11', assignee_user_id: farahId }
	});
	expect(made.status()).toBe(201);
	await lead.dispose();
	// Farah's access ends: she can no longer be given work, but what she was given still shows.
	const ended = await playwright.request.newContext();
	const end = await ended.post(`${API}/api/test/end-access`, { data: { user_id: farahId, ends_on: '2026-01-01' } });
	expect(end.status()).toBe(204);
	await ended.dispose();

	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await expect(rowOf(page, 'Modelling')).toContainText(/Farah.*\(access ended\)/);
	// The task shows her too, instead of looking unassigned.
	const layout = await openMilestone(page, 'Layout review');
	await expect(layout.getByTestId('task')).toContainText(/Farah.*\(access ended\)/);
	await page.getByRole('button', { name: 'Close Layout review' }).click();
	// She is never offered for new work.
	await rowOf(page, 'Final delivery').getByRole('button', { name: /change People on Final delivery/ }).click();
	const offered = page.getByRole('dialog', { name: 'People on Final delivery' });
	await expect(offered.getByRole('button', { name: /Arjun/ })).toBeVisible();
	await expect(offered.getByRole('button', { name: /Farah/ })).toHaveCount(0);
	await page.keyboard.press('Escape');

	await pickPeople(page, rowOf(page, 'Modelling'), 'Modelling', [/Farah/]);
	await expect(page.getByTestId('toast').filter({ hasText: 'People saved' })).toBeVisible();
	await expect(rowOf(page, 'Modelling')).not.toContainText('Farah');
});
