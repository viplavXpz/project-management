import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });


let seed: { admin_email: string; client_email: string };

// A clean studio for every test: Admin Asha, client lead Riya (on project Alpha only).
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

test('admin invites a freelancer with an end date @ci', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/people');
	await page.getByRole('link', { name: 'Invite someone' }).click();
	await expect(page).toHaveURL(/\/admin\/people\/invite/);

	await page.getByLabel('Name').fill('Fay Freelance');
	await page.getByLabel('Email or WhatsApp number').fill('fay@gmail.com');
	await page.getByLabel('Role').selectOption({ label: 'Freelancer' });
	await page.getByLabel('Freelancer with an access end date').check();
	await page.getByLabel('Access ends on').fill('2027-03-31');
	await page.getByRole('button', { name: 'Send invitation' }).click();

	await expect(page).toHaveURL(/\/admin\/people$/);
	const row = page.getByRole('row', { name: /Fay Freelance/ });
	await expect(row).toContainText('fay@gmail.com');
	await expect(row).toContainText('Invited');
	// A freelancer's end date can be changed right in the list.
	await expect(row.getByLabel('Access end date for Fay Freelance')).toHaveValue('2027-03-31');
});

test('client role editor never shows locked capabilities', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/roles/new?side=client');
	await expect(page.getByRole('heading', { name: 'New client role' })).toBeVisible();
	// Something a client role may hold is offered…
	await expect(page.locator('input[type="checkbox"][value="feedback.send"]')).toHaveCount(1);
	// …and nothing a client role must never hold is even rendered.
	for (const locked of [
		'version.view_internal',
		'files.view_internal',
		'people.view_artist_names',
		'schedule.view_all'
	]) {
		await expect(page.locator(`input[type="checkbox"][value="${locked}"]`)).toHaveCount(0);
	}
});

test('last admin error is shown in plain language @ci', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/people');
	const row = page.getByRole('row', { name: /Asha/ });
	await row.getByRole('button', { name: 'Deactivate' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Deactivate Asha?');
	await dialog.getByRole('button', { name: 'Deactivate' }).click();
	await expect(page.getByRole('alert')).toContainText('At least one Admin must remain.');
});

test('preview banner shows and exit restores the admin', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/people');
	await page
		.getByRole('row', { name: /Riya/ })
		.getByRole('button', { name: 'Preview as' })
		.click();

	const banner = page.getByTestId('preview-banner');
	await expect(banner).toContainText('Viewing as Riya — read-only');
	// Exactly what Riya sees: her project, not the other one, and no Admin area.
	// (Riya has one project, so it opens directly; a client has no menu.)
	await expect(page.getByRole('heading', { level: 1, name: 'Alpha' })).toBeVisible();
	await expect(page.getByText('Beta')).toHaveCount(0);
	await expect(page.getByRole('navigation', { name: 'Main' })).toHaveCount(0);

	// The preview start reloads the page: wait until it is interactive before clicking.
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('account').click();
	await expect(page.getByRole('menuitem')).toHaveText(['Settings', 'Sign out']);
	await page.keyboard.press('Escape');
	await banner.getByRole('button', { name: 'Exit preview' }).click();
	await expect(page.getByTestId('preview-banner')).toHaveCount(0);
	await open(page, '/admin/people');
	await expect(page.getByRole('heading', { name: 'People' })).toBeVisible();
});

test('a client sees the plain not-found page at /admin/roles', async ({ page }) => {
	await signInAs(page, seed.client_email);
	await open(page, '/admin/roles');
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test.describe('at 768px', () => {
	test.use({ viewport: { width: 768, height: 1024 } });

	test('the admin screens do not scroll the whole page sideways', async ({ page }) => {
		await signInAs(page, seed.admin_email);
		for (const url of ['/admin/people', '/admin/roles', '/admin/roles?side=client']) {
			await open(page, url);
			const fits = await page.evaluate(
				() => document.documentElement.scrollWidth <= window.innerWidth
			);
			expect(fits, `${url} fits a 768px screen`).toBe(true);
		}
	});
});

test('a custom role can be created and deleted; built-in roles cannot be deleted', async ({
	page
}) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/roles');

	// Built-in roles offer Copy but never Delete.
	const admin = page.getByRole('listitem').filter({ hasText: 'Admin' }).first();
	await expect(admin.getByRole('link', { name: 'Copy' })).toBeVisible();
	await expect(admin.getByRole('button', { name: 'Delete' })).toHaveCount(0);

	await page.getByRole('link', { name: 'New studio role' }).click();
	await expect(page.getByRole('heading', { name: 'New studio role' })).toBeVisible();
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByLabel('Name', { exact: true }).fill('Review lead');
	await page.locator('input[type="checkbox"][value="project.view"]').check();
	await page.getByRole('button', { name: 'Save role' }).click();

	await expect(page).toHaveURL(/\/admin\/roles\?side=studio/);
	const card = page.getByRole('listitem').filter({ hasText: 'Review lead' });
	await expect(card).toContainText('Custom');
	await card.getByRole('button', { name: 'Delete' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
	await expect(page.getByRole('listitem').filter({ hasText: 'Review lead' })).toHaveCount(0);
});
