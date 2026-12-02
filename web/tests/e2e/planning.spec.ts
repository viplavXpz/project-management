import { expect, test, type Page, type PlaywrightWorkerArgs } from '@playwright/test';
import { API, WEB } from './stack';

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

test('lead creates a project from a template @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	await page.getByRole('link', { name: 'New project' }).click();
	await expect(page).toHaveURL(/\/projects\/new$/);
	await page.locator('html[data-hydrated]').waitFor();

	await page.getByLabel('Client company').selectOption({ index: 1 });
	await page.getByLabel('Project code').fill('KES-2030-9');
	await page.getByLabel('Project name').fill('Spring film');
	await page.getByLabel('Kind of job').fill('3D video');
	await page.getByLabel('Start from a template').selectOption({ label: '3D product video' });
	await page.getByRole('button', { name: 'Create project' }).click();

	await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
	await expect(page.getByRole('heading', { name: 'Spring film' })).toBeVisible();
});

test('a new project starts with no client company chosen', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	const company = page.getByLabel('Client company');
	await expect(company).toHaveValue('');
	await expect(company.locator('option:checked')).toHaveText('Choose a client company');
	await expect(company.locator('option:checked')).toBeDisabled();
	await page.getByLabel('Project code').fill('NO-CO-1');
	await page.getByLabel('Project name').fill('No company');
	await page.getByRole('button', { name: 'Create project' }).click();
	await expect(page.getByText('Choose or add a client company first.')).toBeVisible();
	await expect(page).toHaveURL(/\/projects\/new$/);
});

test('a new client company can be added while creating a project', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	await page.getByRole('button', { name: 'Add a client company' }).click();
	await page.getByLabel('New company name').fill('Falcon Films');
	await page.getByRole('button', { name: 'Save company' }).click();
	await expect(page.getByLabel('Client company')).toContainText('Falcon Films');
});

test('counters filter the list', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	// Send Alpha's plan: it now waits on the client.
	const sent = await apiCall(page, 'post', `/api/projects/${seed.project_visible}/plan/send`);
	expect(sent.status()).toBe(200);
	await open(page, '/');
	await expect(page.getByRole('link', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Beta' })).toBeVisible();
	await expect(page.getByRole('link', { name: /1\s+waiting on client/ })).toBeVisible();

	await page.getByRole('link', { name: /waiting on client/ }).click();
	await expect(page).toHaveURL(/filter=waiting/);
	await expect(page.getByRole('link', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Beta' })).toHaveCount(0);

	await page.getByRole('link', { name: /waiting on client/ }).click();
	await expect(page.getByRole('link', { name: 'Beta' })).toBeVisible();
});

test('board switch groups projects by stage', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/');
	await page.getByRole('link', { name: 'Board' }).click();
	await expect(page).toHaveURL(/view=board/);
	const settingUp = page.getByRole('region', { name: 'Setting up' });
	await expect(settingUp.getByRole('link', { name: 'Alpha' })).toBeVisible();
	await expect(settingUp.getByRole('link', { name: 'Beta' })).toBeVisible();
	await expect(page.getByRole('region', { name: 'In production' }).getByRole('link')).toHaveCount(0);
	await page.getByRole('link', { name: 'List' }).click();
	await expect(page).not.toHaveURL(/view=board/);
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
	await page.getByRole('button', { name: 'Send plan to client' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Send the plan to the client?');
	await dialog.getByRole('button', { name: 'Send plan' }).click();
	await expect(dialog).toBeHidden();
}

test('lead builds a plan, assigns an artist and sends it @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Draft');

	await page.getByLabel('New milestone name').fill('Rigging');
	await page.getByLabel('New milestone kind').selectOption('internal');
	await page.getByLabel('New milestone starts').fill('2030-03-02');
	await page.getByLabel('New milestone ends').fill('2030-03-05');
	await page.getByRole('button', { name: 'Add milestone' }).click();
	await expect(page.getByRole('article', { name: 'Rigging' })).toBeVisible();

	const review = page.getByRole('article', { name: 'Layout review' });
	await review.getByLabel('Arjun').check();
	await review.getByRole('button', { name: 'Save people' }).click();
	// The "Assigned to" legend is always there: check the assignment itself, after a fresh load.
	await expect(page.getByTestId('toast').filter({ hasText: 'People saved' })).toBeVisible();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('article', { name: 'Layout review' }).getByLabel('Arjun')).toBeChecked();
	await expect(page.getByRole('article', { name: 'Modelling' }).getByLabel('Arjun')).not.toBeChecked();

	// The confirmation lists the client-facing dates only, never internal work.
	await page.getByRole('button', { name: 'Send plan to client' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Send the plan to the client?');
	await expect(dialog).toContainText('Layout review:');
	await expect(dialog).not.toContainText('Modelling');
	await expect(dialog).not.toContainText('Rigging');
	await dialog.getByRole('button', { name: 'Send plan' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Plan ready for the client to confirm' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(page.getByTestId('plan-status')).toContainText('waiting for the client');
});

test('an agreed date is locked after the client confirms @ci', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await clientConfirms(playwright, seed.project_visible, seed.client_email);

	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByTestId('plan-status')).toContainText('Confirmed');
	const review = page.getByRole('article', { name: 'Layout review' });
	await expect(review.getByLabel('Agreed date')).toBeDisabled();
	await expect(review).toContainText('Locked');
	await expect(review.getByRole('button', { name: 'Ask the client to move it' })).toBeVisible();
	// The internal milestone has nothing locked.
	await expect(page.getByRole('article', { name: 'Modelling' }).getByLabel('Agreed date')).toHaveCount(0);
});

test('editing a sent plan shows the withdrawn banner', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	const review = page.getByRole('article', { name: 'Layout review' });
	await review.getByLabel('Ends').fill('2030-03-13');
	await review.getByRole('button', { name: 'Save milestone' }).click();
	// Saving a change the client sees warns first that it takes the plan back to Draft.
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Change the plan sent to the client?');
	await dialog.getByRole('button', { name: 'Save and withdraw plan' }).click();
	await expect(page.getByText('The plan changed after it was sent')).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Draft');
});

test('lead raises a date-change request', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await clientConfirms(playwright, seed.project_visible, seed.client_email);

	await open(page, `/projects/${seed.project_visible}`);
	await page
		.getByRole('article', { name: 'Layout review' })
		.getByRole('button', { name: 'Ask the client to move it' })
		.click();
	await expect(page.getByRole('combobox', { name: 'Milestone', exact: true })).not.toHaveValue('');
	await page.getByLabel('New date').fill('2030-03-18');
	await page.getByLabel('Reason for the client').fill('Assets arrived late');
	await page.getByRole('button', { name: 'Send request' }).click();

	const entry = page.getByTestId('date-change');
	await expect(entry).toContainText('Layout review');
	await expect(entry).toContainText('Waiting for the client');
	await expect(page.getByText('At risk')).toBeVisible();
});

test('the studio note saves and clears', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const field = page.getByLabel('One line the client sees on their project page');
	await field.fill('Render queue is busy this week');
	await page.getByRole('button', { name: 'Save note' }).click();
	// Reload only once the save has answered (a reload before that would cancel it).
	await expect(page.getByTestId('toast').filter({ hasText: 'Note saved' })).toBeVisible();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(field).toHaveValue('Render queue is busy this week');
	await page.getByRole('button', { name: 'Clear' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Note cleared' })).toBeVisible();
	await expect(field).toHaveValue('');
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(field).toHaveValue('');
});

test('a client delay can be recorded and is listed', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByLabel('Expected on').fill('2030-03-04');
	await page.getByLabel('Arrived on').fill('2030-03-06');
	await page.getByLabel('Note', { exact: true }).fill('Feedback two days late');
	await page.getByRole('button', { name: 'Record delay' }).click();
	await expect(page.getByTestId('delay-flag')).toContainText('2 days late');
});

test('an artist sees the project but cannot change the plan', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await expect(page.getByRole('article', { name: 'Layout review' })).toBeVisible();
	await expect(page.getByRole('button', { name: 'Send plan to client' })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Save milestone' })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Add milestone' })).toHaveCount(0);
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

		const action = page.getByRole('region', { name: 'Your action' });
		await expect(action).toContainText('Please confirm the plan');
		await expect(action).toContainText('Layout review');
		await expect(action).not.toContainText('Modelling');
		const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
		expect(fits, 'no horizontal scrolling at 375px').toBe(true);

		await action.getByRole('button', { name: 'Confirm plan' }).click();
		// A binding decision asks once more.
		await page.getByRole('dialog').getByRole('button', { name: 'Confirm plan' }).click();
		await expect(action).toContainText('Nothing is waiting for you');
		await expect(page.getByRole('region', { name: 'Where things stand' })).toContainText('Agreed');
	});
});

test('the confirm button works from the keyboard with a visible focus ring', async ({ page, playwright }) => {
	await (await leadSendsPlan(playwright)).dispose();
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}`);
	const confirm = page.getByRole('button', { name: 'Confirm plan' });
	await confirm.focus();
	const outline = await confirm.evaluate((el) => getComputedStyle(el).outlineStyle);
	expect(outline).not.toBe('none');
	await page.keyboard.press('Enter');
	// The confirmation dialog opens with Cancel focused; Tab to Confirm and press Enter.
	await expect(page.getByRole('dialog')).toBeVisible();
	await page.keyboard.press('Tab');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('region', { name: 'Your action' })).toContainText('Nothing is waiting for you');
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
	const action = page.getByRole('region', { name: 'Your action' });
	await expect(action).toContainText('The studio asks to move a date');
	await expect(action).toContainText('Assets arrived late');
	await action.getByRole('button', { name: 'Decline' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Decline' }).click();
	await expect(action).toContainText('Nothing is waiting for you');
	const progress = page.getByRole('region', { name: 'Where things stand' });
	await expect(progress).toContainText('Thu, 14 Mar 2030');
	// Decisions are in the client's History (Plan 3B): the 'Date changes' list is gone.
	await expect(page.getByRole('region', { name: 'History' })).toContainText('New date for Layout review declined: 14 Mar 2030 → 18 Mar 2030 · by Riya');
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
	// The internal milestone shows by name and status only: no date next to it.
	await expect(page.getByRole('region', { name: 'Where things stand' }).getByRole('listitem').filter({ hasText: 'Modelling' })).not.toContainText('2030');
});

test('a client cannot open the admin screens @ci', async ({ page }) => {
	await signInAs(page, seed.client_email);
	for (const url of ['/admin/calendar', '/admin/clients']) {
		await page.goto(url);
		await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
	}
});

test('admin edits the working calendar and adds a holiday, each change saving by itself', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/calendar');
	await expect(page.getByLabel('Saturday')).toBeChecked();
	await expect(page.getByLabel('Sunday')).not.toBeChecked();
	await page.getByLabel('Saturday').uncheck();
	await expect(page.getByTestId('toast').filter({ hasText: 'Working days saved' })).toBeVisible();
	await page.getByLabel('Holiday date').fill('2030-12-25');
	await page.getByLabel('Holiday name').fill('Christmas');
	await page.getByRole('button', { name: 'Add holiday' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Christmas added' })).toBeVisible();

	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByLabel('Saturday')).not.toBeChecked();
	await expect(page.getByTestId('holiday-row').filter({ hasText: 'Christmas' })).toBeVisible();
});

test('admin adds a client company', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/clients');
	await expect(page.getByText('Kestrel Films')).toBeVisible();
	await page.getByRole('button', { name: 'Add client' }).click();
	await page.getByRole('dialog').getByLabel('Company name').fill('Falcon Films');
	await page.getByRole('dialog').getByRole('button', { name: 'Add client' }).click();
	// The list shows it (the success toast names it too).
	await expect(page.getByTestId('company-row').filter({ hasText: 'Falcon Films' })).toBeVisible();
	// A duplicate (any letter case) is explained in plain words.
	await page.getByRole('button', { name: 'Add client' }).click();
	await page.getByRole('dialog').getByLabel('Company name').fill('falcon films');
	await page.getByRole('dialog').getByRole('button', { name: 'Add client' }).click();
	await expect(page.getByRole('dialog').getByRole('alert')).toContainText('already exists');
});

test('a client row opens its projects and people', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/clients');
	const row = page.getByTestId('company-row').filter({ hasText: 'Kestrel Films' });
	await expect(row).toContainText('project');
	await row.getByRole('button', { name: 'Kestrel Films' }).click();
	const panel = page.getByTestId('side-panel');
	await expect(panel.getByRole('link', { name: 'Alpha' })).toHaveAttribute('href', `/projects/${seed.project_visible}`);
	await expect(panel.getByTestId('company-people')).toContainText('Riya');
	await expect(page).toHaveURL(/open=/);
});

// ---------------------------------------------------------------------------------------------
// QA pass (29 Nov 2026): the blockers and the most visible problems the browser testers found
// ---------------------------------------------------------------------------------------------

test('a lead takes a project with no template all the way to the client', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	await page.getByLabel('Client company').selectOption({ index: 1 });
	await page.getByLabel('Project code').fill('QA-FLOW-1');
	await page.getByLabel('Project name').fill('Hand-built plan');
	await page.getByRole('button', { name: 'Create project' }).click();
	await expect(page.getByRole('heading', { name: 'Hand-built plan' })).toBeVisible();
	await page.locator('html[data-hydrated]').waitFor();

	// The final delivery can be added by hand (it used to be missing from the list).
	await expect(page.getByLabel('New milestone kind')).toContainText('Final delivery');
	await page.getByLabel('New milestone name').fill('Final delivery');
	await page.getByLabel('New milestone kind').selectOption('delivery');
	await page.getByLabel('New milestone starts').fill('2030-04-01');
	await page.getByLabel('New milestone ends').fill('2030-04-10');
	await page.getByRole('button', { name: 'Add milestone' }).click();
	await expect(page.getByRole('article', { name: 'Final delivery' })).toBeVisible();
	await expect(page.getByLabel('New milestone kind')).not.toContainText('Final delivery');

	// No client login yet: the plan still goes (Plan 3B D8), and the page says the studio can
	// record the client's confirmation when they agree.
	const people = page.getByRole('region', { name: 'Client people on this project' });
	await expect(people.getByTestId('no-confirmer')).toBeVisible();
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(page.getByRole('region', { name: 'Plan' }).getByTestId('send-notice')).toContainText(
		'Nobody at the client can confirm in the portal'
	);

	// Invite one from the project page.
	await people.getByLabel('Name').fill('Kim Client');
	await people.getByLabel('Email or WhatsApp number').fill('kim@kestrel.example');
	await people.getByLabel('Role').selectOption({ label: 'Client lead' });
	await people.getByRole('button', { name: 'Send invitation' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Invitation sent to Kim Client' })).toBeVisible();
	await expect(people.getByTestId('project-person')).toContainText('Kim Client');
	await expect(people.getByTestId('project-person')).toContainText('Invited');
	// Someone at the client can now confirm the plan that waits for them.
	await expect(people.getByTestId('no-confirmer')).toHaveCount(0);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
});

test('a lead can open the admin area for client companies', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	await page.getByTestId('account').click();
	await page.getByRole('menuitem', { name: 'Admin' }).click();
	await expect(page).toHaveURL(/\/admin\/clients$/);
	await expect(page.getByRole('heading', { name: 'Clients' })).toBeVisible();
	await page.goto('/admin');
	await expect(page).toHaveURL(/\/admin\/clients$/);
	await page.goto('/admin/people');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('an error appears next to the card that caused it and keeps what was typed', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByRole('article', { name: 'Final delivery' });
	await card.getByLabel('Name').fill('Final delivery (renamed)');
	await card.getByLabel('Starts').fill('2030-03-25');
	await card.getByLabel('Ends').fill('2030-03-21');
	await card.getByRole('button', { name: 'Save milestone' }).click();
	await expect(card.getByRole('alert')).toContainText('start date must not be after the end date');
	await expect(card.getByLabel('Name')).toHaveValue('Final delivery (renamed)');
});

test('removing a milestone asks first, and cancelling keeps it', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByRole('article', { name: 'Modelling' }).getByRole('button', { name: 'Remove' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Remove “Modelling”?');
	await page.keyboard.press('Escape');
	await expect(page.getByRole('article', { name: 'Modelling' })).toBeVisible();
	await page.getByRole('article', { name: 'Modelling' }).getByRole('button', { name: 'Remove' }).click();
	await dialog.getByRole('button', { name: 'Remove milestone' }).click();
	await expect(page.getByRole('article', { name: 'Modelling' })).toHaveCount(0);
	await expect(page.getByTestId('toast').filter({ hasText: 'Milestone removed' })).toBeVisible();
});

test('a very long name never makes the page scroll sideways', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const res = await page.request.post('/api/projects', {
		data: {
			company_id: (await (await page.request.get('/api/companies')).json())[0].id,
			code: 'QA-LONG',
			name: 'Q'.repeat(120)
		}
	});
	expect(res.status()).toBe(201);
	const { id } = await res.json();
	for (const width of [375, 768, 1280]) {
		await page.setViewportSize({ width, height: 900 });
		for (const url of ['/', '/?view=board', `/projects/${id}`, '/admin/clients']) {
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
	const details = page.getByRole('region', { name: 'Project details' });
	await details.getByRole('button', { name: 'Edit details' }).click();
	await details.getByLabel('Project name').fill('Alpha renamed');
	await details.getByLabel('Review rounds included').fill('5');
	await details.getByRole('button', { name: 'Save details' }).click();
	await expect(page.getByRole('heading', { name: 'Alpha renamed' })).toBeVisible();
	await expect(page.getByText('Rounds used 0 of 5')).toBeVisible();

	await details.getByRole('button', { name: 'Archive project' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Archive project' }).click();
	await expect(page).toHaveURL(/\/$/);
	await expect(page.getByRole('link', { name: 'Alpha renamed' })).toHaveCount(0);
	await page.getByRole('link', { name: 'Show archived projects too' }).click();
	await expect(page.getByRole('link', { name: 'Alpha renamed' })).toBeVisible();
	await page.getByRole('link', { name: 'Alpha renamed' }).click();
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: 'Bring back from the archive' }).click();
	await expect(page.getByText('This project is archived')).toHaveCount(0);
});

test('adding a client milestone to a sent plan warns first that it withdraws the plan', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	await page.getByLabel('New milestone name').fill('Colour review');
	await page.getByLabel('New milestone kind').selectOption('review');
	await page.getByLabel('New milestone starts').fill('2030-03-10');
	await page.getByLabel('New milestone ends').fill('2030-03-12');
	await page.getByRole('button', { name: 'Add milestone' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Change the plan sent to the client?');
	// Cancelled: nothing is added and the plan stays with the client.
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	await expect(page.getByRole('article', { name: 'Colour review' })).toHaveCount(0);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	await page.getByRole('button', { name: 'Add milestone' }).click();
	await dialog.getByRole('button', { name: 'Add and withdraw plan' }).click();
	await expect(page.getByRole('article', { name: 'Colour review' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Draft');
	await expect(page.getByText('The plan changed after it was sent')).toBeVisible();
});

test('moving a client milestone in a sent plan warns first that it withdraws the plan', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await sendPlan(page);
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	await page.getByRole('button', { name: 'Move Layout review up' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Change the plan sent to the client?');
	await dialog.getByRole('button', { name: 'Save and withdraw plan' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Order saved' })).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Draft');
	await expect(page.getByTestId('milestone').first()).toHaveAttribute('aria-label', 'Layout review');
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
	const artist = roles.find((r) => r.builtin_key === 'artist');
	expect(artist, 'the built-in Artist role').toBeTruthy();
	const invited = await admin.post('/api/admin/invitations/studio', {
		data: { display_name: 'Farah', email, role_id: artist!.id, is_freelancer: true, access_ends_on: '2031-12-31' }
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
	const card = page.getByRole('article', { name: 'Modelling' });
	const endedBox = card.getByRole('checkbox', { name: /Farah.*\(access ended\)/ });
	await expect(endedBox).toBeChecked();
	// The task's artist select shows her too, instead of looking unassigned.
	const task = page.getByRole('article', { name: 'Layout review' }).getByTestId('task');
	await expect(task.getByLabel('Task artist')).toHaveValue(farahId);
	// She is never offered for new work.
	const delivery = page.getByRole('article', { name: 'Final delivery' });
	await delivery.getByRole('button', { name: 'Split into tasks' }).click();
	await expect(delivery.getByLabel('Task artist').locator('option', { hasText: 'Farah' })).toHaveCount(0);

	await endedBox.uncheck();
	await card.getByRole('button', { name: 'Save people' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'People saved' })).toBeVisible();
	await expect(card.getByRole('checkbox', { name: /Farah/ })).toHaveCount(0);
});
