/**
 * Health (the redesign's one page for jobs, messages, system and backups): "All fine" or exactly
 * what is wrong, details behind a click, Admins only, and a dot on the initials when something is
 * wrong. The seed: Admin Asha, Lead Lena. `POST /api/test/ops/report` stands in for the watchdog
 * (it replaces its reports).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { hydrated, mainNav, openSettings, settingsItem, settingsNav } from './nav';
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

async function report(request: APIRequestContext, body: object) {
	const res = await request.post(`${API}/api/test/ops/report`, { data: body });
	expect(res.ok(), `ops report: ${await res.text()}`).toBeTruthy();
}

async function open(page: Page) {
	await page.goto('/settings/health');
	await page.locator('html[data-hydrated]').waitFor();
}

const FINE = {
	checks: [
		{ kind: 'watchdog', ok: true, detail: 'running' },
		{ kind: 'site', ok: true, detail: 'fine' },
		{ kind: 'disk', ok: true, detail: 'docker: 40.0 GiB free' }
	],
	disks: [{ name: 'docker', free: 40 * GIB, total: 160 * GIB }],
	backups: [{ kind: 'dump', ok: true, bytes: 5 * 1024 * 1024 }]
};

async function axeClean(page: Page, what: string) {
	const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(axe.violations, `${what}: ${JSON.stringify(axe.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))}`).toEqual([]);
}

test('when nothing is wrong the page says All fine and shows no row @ci', async ({ page, request }) => {
	await report(request, FINE);
	await signInAs(page, seed.admin_email);
	await open(page);
	await expect(page.getByRole('heading', { name: 'Health', level: 1 })).toBeVisible();
	await expect(page.getByTestId('health-verdict')).toContainText('All fine');
	await expect(page.getByTestId('problem-row')).toHaveCount(0);
	await expect(page.getByRole('link', { name: 'Health' })).toHaveAttribute('aria-current', 'page');
	await axeClean(page, 'all fine');
	// No problem count on the foot's Settings (with problems it is "Settings, 2 problems", below).
	// Inside Settings the foot is the account row alone, so it is read on an app page.
	await page.goto('/');
	await hydrated(page);
	await expect(settingsItem(page)).toHaveAccessibleName(/^Settings$/);
});

test('a problem is named in plain words, with a dot on the initials and in the menu', async ({ page, request }) => {
	await report(request, {
		...FINE,
		checks: [
			{ kind: 'watchdog', ok: true, detail: 'running' },
			{ kind: 'site', ok: false, detail: 'down since 08:55 UTC: the API does not answer' }
		],
		backups: [{ kind: 'dump', ok: false }]
	});
	await signInAs(page, seed.admin_email);
	await open(page);
	await expect(page.getByTestId('health-verdict')).toHaveText('2 things need you');
	const rows = page.getByTestId('problem-row');
	await expect(rows.filter({ hasText: 'Site (API and web) has a problem' })).toContainText('the API does not answer');
	await expect(rows.filter({ hasText: 'A backup failed' })).toBeVisible();

	await axeClean(page, 'a problem');
	// The number on Settings, in the sidebar's foot (it was the dot on the initials and the
	// account menu's "Admin, 2 problems"). Inside Settings the foot is the account row alone, so
	// it is read on an app page.
	await page.goto('/');
	await hydrated(page);
	await expect(settingsItem(page)).toHaveAccessibleName(/^Settings, 2 problems/);
});

test('details are behind a click: checks, disks, backups', async ({ page, request }) => {
	await report(request, FINE);
	await signInAs(page, seed.admin_email);
	await open(page);
	await expect(page.getByTestId('health-details')).toHaveCount(0);
	await page.getByRole('button', { name: 'Details' }).click();
	await expect(page.getByTestId('watchdog')).toContainText('The health check last ran');
	await expect(page.locator('[data-check="site"]')).toContainText('Site (API and web)');
	await expect(page.locator('[data-check="disk"]')).toContainText('OK since');
	await expect(page.locator('[data-disk="docker"]')).toContainText('40.0 GiB free of 160.0 GiB (25% free)');
	await expect(page.locator('[data-backup="dump"]')).toContainText('Nightly dump: good');
	await expect(page.locator('[data-backup="base"]')).toContainText('none recorded yet');
	await expect(page.getByTestId('archive')).toContainText('Log archiving is switched off');
	await expect(page.getByTestId('bounce-sentence')).toBeVisible();
	await expect(page.getByTestId('people-none')).toBeVisible();
	await expect(page.getByTestId('alerts-none')).toBeVisible();
	await axeClean(page, 'details');
	await page.getByRole('button', { name: 'Hide technical details' }).click();
	await expect(page.getByTestId('health-details')).toHaveCount(0);
});

test('a_silent_watchdog_is_called_out', async ({ page, request }) => {
	await report(request, {});
	await signInAs(page, seed.admin_email);
	await open(page);
	await expect(page.getByTestId('problem-row').filter({ hasText: 'Nobody is watching the system' })).toContainText('has not reported yet');
	await page.getByRole('button', { name: 'Details' }).click();
	await expect(page.getByTestId('checks-none')).toBeVisible();
});

test('admin_sends_a_test_alert', async ({ page, request }) => {
	await report(request, FINE);
	await signInAs(page, seed.admin_email);
	await open(page);
	await page.getByRole('button', { name: 'Details' }).click();
	await expect(page.getByTestId('alerts-none')).toBeVisible();
	await expect(page.getByTestId('test-left')).toContainText('You can send 3 test alerts this hour.');

	await page.getByRole('button', { name: 'Send a test alert' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Test alert sent.' })).toBeVisible();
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

test('paused email is a row with a button, and resuming asks first', async ({ page, request }) => {
	await report(request, FINE);
	const paused = await request.post(`${API}/api/test/notify/pause-email`, {
		data: { reason: '10 of 200 emails bounced in 30 days (5.0%)' }
	});
	expect(paused.ok()).toBeTruthy();

	await signInAs(page, seed.admin_email);
	await open(page);
	const row = page.getByTestId('problem-row').filter({ hasText: 'Notification email is paused' });
	await expect(row).toContainText('10 of 200 emails bounced');
	await expect(row).toContainText('Sign-in codes are not affected');

	await row.getByRole('button', { name: /Resume email/ }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Resume email' }).click();
	await expect(page.getByTestId('problem-row').filter({ hasText: 'Notification email is paused' })).toHaveCount(0);
	await expect(page.getByRole('heading', { name: 'Health', level: 1 })).toBeVisible();
	await expect(page.getByTestId('health-verdict')).toContainText('All fine');
	await page.getByRole('button', { name: 'Details' }).click();
	// The page keeps showing the people list to an Admin (users.manage).
	await expect(page.getByTestId('people-none')).toBeVisible();
});

test('a lead (no settings or users permission) gets the plain not-found page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	for (const url of ['/settings/health', '/settings/health/system', '/settings/health/notifications', '/settings/health/jobs']) {
		const res = await page.goto(url);
		expect(res?.status(), url).toBe(404);
	}
	for (const api of ['/api/admin/system', '/api/admin/notify', '/api/admin/jobs']) {
		expect((await page.request.get(api)).status(), api).toBe(404);
	}
});

test('a lead sees no dot and no Health tab', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await page.goto('/');
	await page.locator('html[data-hydrated]').waitFor();
	// No problem count on the foot's Settings, and Health is in neither menu.
	await expect(settingsItem(page)).toHaveAccessibleName(/^Settings$/);
	await expect(mainNav(page).getByRole('link', { name: 'Health' })).toHaveCount(0);
	await openSettings(page);
	await expect(settingsNav(page).getByRole('link', { name: 'Notification settings' })).toBeVisible();
	await expect(settingsNav(page).getByRole('link', { name: 'Health' })).toHaveCount(0);
});
