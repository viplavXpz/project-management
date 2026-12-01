/**
 * Plan 8 H7: the Admin System page (`/admin/system`): what the watchdog saw (checks, disks,
 * backups), the latest alerts, and "Send a test alert". The seed: Admin Asha, Lead Lena.
 * `POST /api/test/ops/report` stands in for the watchdog (it replaces its reports).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

interface Seed {
	admin_email: string;
	lead_email: string;
}
let seed: Seed;

const GIB = 1024 ** 3;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function report(request: import('@playwright/test').APIRequestContext, body: object) {
	const res = await request.post(`${API}/api/test/ops/report`, { data: body });
	expect(res.ok(), `ops report: ${await res.text()}`).toBeTruthy();
}

async function open(page: Page) {
	await page.goto('/admin/system');
	await page.locator('html[data-hydrated]').waitFor();
}

test('admin_sees_checks_disks_and_backups', async ({ page, request }) => {
	await report(request, {
		checks: [
			{ kind: 'watchdog', ok: true, detail: 'running' },
			{ kind: 'site', ok: false, detail: 'down since 08:55 UTC: the API does not answer' },
			{ kind: 'disk', ok: true, detail: 'docker: 40.0 GiB free' }
		],
		disks: [{ name: 'docker', free: 40 * GIB, total: 160 * GIB }],
		backups: [{ kind: 'dump', ok: true, bytes: 5 * 1024 * 1024 }]
	});
	await signInAs(page, seed.admin_email);
	await open(page);

	await expect(page.getByRole('heading', { name: 'System', level: 1 })).toBeVisible();
	await expect(page.getByTestId('watchdog')).toContainText('The watchdog checked in');
	await expect(page.getByTestId('problems')).toContainText('1 problem');
	await expect(page.getByTestId('problems')).toContainText('the API does not answer');
	const site = page.locator('[data-check="site"]');
	await expect(site).toContainText('Site (API and web)');
	await expect(site).toContainText('Problem since');
	await expect(page.locator('[data-check="disk"]')).toContainText('OK since');
	await expect(page.locator('[data-disk="docker"]')).toContainText('40.0 GiB free of 160.0 GiB (25% free)');
	await expect(page.locator('[data-backup="dump"]')).toContainText('Nightly dump: good');
	await expect(page.locator('[data-backup="base"]')).toContainText('none recorded yet');
	await expect(page.getByTestId('archive')).toContainText('WAL archiving is switched off');
	await expect(page.getByRole('link', { name: 'System' })).toHaveAttribute('aria-current', 'page');

	const axe = await new AxeBuilder({ page }).analyze();
	expect(axe.violations, JSON.stringify(axe.violations.map((v) => v.id))).toEqual([]);
});

test('a_silent_watchdog_is_called_out', async ({ page, request }) => {
	await report(request, {});
	await signInAs(page, seed.admin_email);
	await open(page);
	await expect(page.getByTestId('watchdog')).toContainText('has not reported yet');
	await expect(page.getByTestId('checks-none')).toBeVisible();
});

test('admin_sends_a_test_alert', async ({ page, request }) => {
	await report(request, { checks: [{ kind: 'watchdog', ok: true, detail: 'running' }] });
	await signInAs(page, seed.admin_email);
	await open(page);
	await expect(page.getByTestId('alerts-none')).toBeVisible();
	await expect(page.getByTestId('test-left')).toContainText('You can send 3 test alerts this hour.');

	await page.getByRole('button', { name: 'Send a test alert' }).click();
	await expect(page.getByText('Test alert sent.')).toBeVisible();
	await expect(page.getByTestId('test-left')).toContainText('You can send 2 test alerts this hour.');
	await expect(page.getByTestId('alerts-list')).toContainText('Test alert from the System page');

	for (let i = 0; i < 2; i++) {
		// The button ignores clicks while the previous send is still being saved.
		const button = page.getByRole('button', { name: 'Send a test alert' });
		await expect(button).not.toHaveAttribute('aria-disabled', 'true');
		await button.click();
		await expect(page.getByTestId('test-left')).toContainText(
			i === 0 ? 'You can send 1 test alert this hour.' : 'You have sent all 3 test alerts'
		);
	}
});

test('lead_cannot_open_the_system_page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const res = await page.goto('/admin/system');
	expect(res?.status()).toBe(404);
});
