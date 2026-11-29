import { expect, test, type Page, type PlaywrightWorkerArgs } from '@playwright/test';

type Playwright = PlaywrightWorkerArgs['playwright'];

const API = 'http://127.0.0.1:8080';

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

test('lead creates a project from a template', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	await page.getByRole('link', { name: 'New project' }).click();
	await expect(page).toHaveURL(/\/projects\/new$/);
	await page.locator('html[data-hydrated]').waitFor();

	await page.getByLabel('Project code').fill('KES-2030-9');
	await page.getByLabel('Project name').fill('Spring film');
	await page.getByLabel('Kind of job').fill('3D video');
	await page.getByLabel('Start from a template').selectOption({ label: '3D product video' });
	await page.getByRole('button', { name: 'Create project' }).click();

	await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
	await expect(page.getByRole('heading', { name: 'Spring film' })).toBeVisible();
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
	const ctx = await playwright.request.newContext({ baseURL: 'http://localhost:5173' });
	const signedIn = await ctx.post('/api/test/sign-in-as', { data: { email } });
	expect(signedIn.status()).toBe(204);
	const res = await ctx.post(`/api/projects/${projectId}/plan/confirm`, { data: { version } });
	expect(res.status(), 'the client must be able to confirm').toBe(200);
	await ctx.dispose();
}

test('lead builds a plan, assigns an artist and sends it', async ({ page }) => {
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
	await expect(page.getByRole('article', { name: 'Layout review' })).toContainText('Assigned to');

	await page.getByRole('button', { name: 'Send plan to client' }).click();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(page.getByTestId('plan-status')).toContainText('waiting for the client');
});

test('an agreed date is locked after the client confirms', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByRole('button', { name: 'Send plan to client' }).click();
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
	await page.getByRole('button', { name: 'Send plan to client' }).click();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');

	const review = page.getByRole('article', { name: 'Layout review' });
	await review.getByLabel('Ends').fill('2030-03-13');
	await review.getByRole('button', { name: 'Save milestone' }).click();
	await expect(page.getByText('The plan changed after it was sent')).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Draft');
});

test('lead raises a date-change request', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByRole('button', { name: 'Send plan to client' }).click();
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
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(field).toHaveValue('Render queue is busy this week');
	await page.getByRole('button', { name: 'Clear' }).click();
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
