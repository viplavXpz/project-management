/**
 * Fix round 7, web side: times in the viewer's own zone with a label (SPEC-5), preview as a role
 * (SPEC-6), the invite form for freelancers (STUDIO-4/5), roles with no permissions (STUDIO-7)
 * and the unsubscribe page for a tampered link (CLIENT-11).
 */
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

interface Seed {
	admin_email: string;
	lead_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

test.describe('in Los Angeles', () => {
	test.use({ timezoneId: 'America/Los_Angeles' });
	test('instants_read_in_the_browser_zone_with_its_label', async ({ page }) => {
		await signInAs(page, seed.lead_email);
		const fx = await page.request.post(`${API}/api/test/decisions-fixture`, {
			data: { project_id: seed.project_visible, state: 'sent' }
		});
		expect(fx.ok()).toBeTruthy();
		await open(page, `/projects/${seed.project_visible}`);
		await expect(page.getByTestId('plan-status')).toContainText(/\d{2}:\d{2} P[SD]T/);
	});
});

test('preview_as_a_role_shows_the_role_banner_and_exits', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/roles');
	await page.getByRole('button', { name: /^Preview as Artist/ }).click();
	await page.waitForURL(/\/my-work$/);
	await expect(page.getByTestId('preview-banner')).toContainText('Viewing as the Artist role');
	// The banner is there before its button works.
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: 'Exit preview' }).click();
	await page.waitForURL(/\/admin\/people/);
});

test('a_freelancer_is_offered_only_roles_limited_to_assigned_projects', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/people/invite');
	const roles = page.locator('#role option');
	const before = await roles.allTextContents();
	expect(before).toContain('Admin');
	await page.getByLabel('Freelancer with an access end date').check();
	const after = await roles.allTextContents();
	expect(after).not.toContain('Admin');
	expect(after).not.toContain('Lead');
	// A phone number can only be a freelancer, so the box ticks itself.
	await page.getByLabel('Freelancer with an access end date').uncheck();
	await page.getByLabel('Email or WhatsApp number').fill('+919876543210');
	await expect(page.getByLabel('Freelancer with an access end date')).toBeChecked();
});

test('a_role_with_no_permissions_asks_first', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/roles/new?side=studio');
	await page.locator('#role-name').fill('Nothing yet');
	await expect(page.getByTestId('no-permissions')).toBeVisible();
	await page.getByRole('button', { name: 'Save role' }).click();
	await expect(page.getByRole('dialog')).toContainText('no permissions');
	await page.getByRole('button', { name: 'Cancel' }).last().click();
});

test('a_tampered_unsubscribe_link_says_so_before_the_button', async ({ page }) => {
	await open(page, '/unsubscribe?u=00000000-0000-0000-0000-000000000001&c=reviews&ch=email&t=tampered');
	await expect(page.getByTestId('unsub-invalid')).toBeVisible();
});
