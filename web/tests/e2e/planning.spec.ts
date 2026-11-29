import { expect, test, type Page } from '@playwright/test';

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
