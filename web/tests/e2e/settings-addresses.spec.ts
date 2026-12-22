/**
 * Settings at its own addresses (UI redesign spec Part 1, "Settings at its own addresses"; plan
 * Task S4, Review Focus 1). Every old address (`/admin…`, `/sales/settings…`) answers 308 with its
 * sub-path and query string, for good, and lands on its new page for someone allowed; someone who
 * is not gets Not found with the sidebar and a way out. Rulings: R2 (a person coming back from
 * Google), R3 (Health is one page; its old parts are anchors), R14 (a client keeps the top bar on
 * Notifications). The world is `POST /api/test/ux-world`.
 */
import { expect, test, type Page } from '@playwright/test';
import { hydrated, mainNav, settingsNav } from './nav';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 180_000 });

let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

/** The address as the browser shows it: path, query and fragment. */
const here = (page: Page) => {
	const u = new URL(page.url());
	return u.pathname + u.search + u.hash;
};

/**
 * [old address, the 308's Location, where the person lands, the page's heading]. A bare `/admin`
 * (R32) opens the person's first admin page at its new address (People for the Admin) with a 307,
 * as before: it depends on the person; `/settings` opens the first settings page (Notifications).
 */
const MOVES: [old: string, hop: string, lands: string, heading: string][] = [
	['/admin', '/settings/people', '/settings/people', 'Staff'],
	['/admin/people', '/settings/people', '/settings/people', 'Staff'],
	['/admin/roles', '/settings/roles', '/settings/roles', 'Roles'],
	['/admin/roles/new?side=studio', '/settings/roles/new?side=studio', '/settings/roles/new?side=studio', 'New studio role'],
	['/admin/clients', '/settings/clients', '/settings/clients', 'Client companies'],
	['/admin/calendar', '/settings/calendar', '/settings/calendar', 'Working days and holidays'],
	['/admin/health', '/settings/health', '/settings/health', 'Health'],
	['/admin/audit?action=user.invited', '/settings/audit?action=user.invited', '/settings/audit?action=user.invited', 'Audit'],
	// R3: Health is one page; its old parts land on it, at their section.
	['/admin/jobs', '/settings/health/jobs', '/settings/health#jobs', 'Health'],
	['/admin/notifications', '/settings/health/notifications', '/settings/health#notifications', 'Health'],
	['/admin/system', '/settings/health/system', '/settings/health#system', 'Health'],
	// The invite address opens the dialog over Staff (which then drops `?invite=1`).
	['/admin/people/invite', '/settings/people/invite', '/settings/people', 'Staff'],
	['/sales/settings', '/settings/sales', '/settings/sales/statuses', 'Statuses'],
	['/sales/settings/day', '/settings/sales/day', '/settings/sales/day', 'The day'],
	['/sales/settings/team', '/settings/sales/team', '/settings/sales/team', 'Sales team'],
	['/sales/settings/email', '/settings/sales/email', '/settings/sales/email', 'Email templates'],
	// R2: coming back from Google mid-release: the connection lives at /settings/email now.
	['/sales/settings/email?connected=1', '/settings/email?connected=1', '/settings/email?connected=1', 'Email and calendar'],
	['/sales/settings/email?google=connected', '/settings/email?google=connected', '/settings/email?google=connected', 'Email and calendar']
];

/** The 308 itself, without following it: the old address answers for good, query kept. */
async function expectHop(page: Page, old: string, hop: string) {
	const res = await page.request.get(old, { maxRedirects: 0 });
	// A bare `/admin` depends on the person (R32), so it is not permanent; `/settings` neither.
	const status = old === '/admin' || old === '/settings' ? 307 : 308;
	expect(res.status(), `${old} answers ${status}`).toBe(status);
	expect(res.headers()['location'], `${old} → ${hop}`).toBe(hop);
}

test('old settings addresses land on the new ones', async ({ page }) => {
	// About twenty first-time page loads on a dev server: long on a busy machine.
	test.setTimeout(420_000);
	await signInAs(page, world.people.admin.email);
	const moves: typeof MOVES = [
		...MOVES,
		[`/admin/roles/${world.detail.role}`, `/settings/roles/${world.detail.role}`, `/settings/roles/${world.detail.role}`, 'Edit role: Artist'],
		[
			`/admin/people/${world.detail.studio_person}/data`,
			`/settings/people/${world.detail.studio_person}/data`,
			`/settings/people/${world.detail.studio_person}/data`,
			'Meera'
		]
	];
	for (const [old, hop, lands, heading] of moves) {
		await expectHop(page, old, hop);
		await page.goto(old);
		await hydrated(page);
		expect(here(page), old).toBe(lands);
		await expect(page.getByRole('heading', { level: 1, name: heading }), `${old}: ${heading}`).toBeVisible();
		// Settings' own menu, not the main one.
		await expect(settingsNav(page), old).toBeVisible();
	}
	// `/settings` itself opens the first settings page: Notifications (headed "Settings").
	await expectHop(page, '/settings', '/settings/notifications');
	// The invite address, second hop, and its dialog.
	await expectHop(page, '/settings/people/invite', '/settings/people?invite=1');
	await page.goto('/admin/people/invite');
	await hydrated(page);
	await expect(page.getByRole('dialog', { name: 'Invite someone' })).toBeVisible();
	await page.keyboard.press('Escape');
	// Health's parts, second hop: an anchor on Health, query kept.
	await expectHop(page, '/settings/health/jobs?x=1', '/settings/health?x=1#jobs');
	// Coming back from Google: the outcome is said on the connection's page.
	await page.goto('/sales/settings/email?google=connected');
	await hydrated(page);
	await expect(page.getByTestId('google-outcome')).toHaveText('Google is connected. Email and meetings now use your own account.');
	await expect(page.getByTestId('connect-google')).toBeVisible();
	// The old Health parts open the details at their section.
	await page.goto('/admin/notifications');
	await hydrated(page);
	await expect(page.getByTestId('health-details')).toBeVisible();
	await expect(page.locator('#notifications')).toBeInViewport();
	// The AI helper has its own page now; Health no longer shows it.
	await expect(page.getByRole('heading', { name: 'AI helper' })).toHaveCount(0);
	await page.goto('/settings/ai-helper');
	await hydrated(page);
	await expect(page.getByRole('heading', { level: 1, name: 'AI helper' })).toBeVisible();
	await expect(page.getByRole('switch').first()).toBeVisible();
});

test('a bare /admin opens the first admin page the person had (R32)', async ({ page }) => {
	// A Lead Artist's only admin page was Clients (project.create).
	await signInAs(page, world.people.lead_artist.email);
	await expectHop(page, '/admin', '/settings/clients');
	await page.goto('/admin?from=bookmark');
	await hydrated(page);
	expect(here(page)).toBe('/settings/clients?from=bookmark');
	await expect(page.getByRole('heading', { level: 1, name: 'Client companies' })).toBeVisible();
	// Someone with no admin page (a rep) goes to /settings, then their first settings page.
	await signInAs(page, world.people.rep.email);
	await expectHop(page, '/admin', '/settings');
	await page.goto('/admin');
	await hydrated(page);
	expect(here(page)).toBe('/settings/notifications');
});

test('someone without the right gets Not found, with the sidebar and a way out', async ({ page }) => {
	const cases: [who: 'rep' | 'sales_lead', old: string, lands: string][] = [
		['rep', '/admin/people', '/settings/people'],
		['rep', '/settings/people', '/settings/people'],
		['sales_lead', '/admin/roles', '/settings/roles'],
		['sales_lead', `/admin/roles/${world.detail.role}`, `/settings/roles/${world.detail.role}`],
		['rep', '/sales/settings/day', '/settings/sales/day'],
		['rep', `/admin/people/${world.detail.studio_person}/data`, `/settings/people/${world.detail.studio_person}/data`]
	];
	for (const [who, old, lands] of cases) {
		await signInAs(page, world.people[who].email);
		// The redirect is for everyone; the new page decides.
		const res = await page.goto(old);
		await hydrated(page);
		expect(res?.status(), `${who} on ${old}`).toBe(404);
		expect(here(page), old).toBe(lands);
		await expect(page.getByRole('heading', { level: 1, name: 'Not found' }), `${who} on ${old}`).toBeVisible();
		await expect(mainNav(page), `${who} on ${old}: the sidebar`).toBeVisible();
		await page.getByRole('link', { name: 'Go to Today' }).click();
		await page.waitForURL((u) => u.pathname === '/sales/today');
		await hydrated(page);
	}
});

test('a client keeps the top bar on Notifications, and /admin and /settings open it', async ({ page }) => {
	await signInAs(page, world.people.client.email);
	for (const address of ['/settings/notifications', '/settings', '/admin']) {
		await page.goto(address);
		await hydrated(page);
		expect(here(page), address).toBe('/settings/notifications');
		await expect(page.getByRole('heading', { level: 1, name: 'Notification settings' })).toBeVisible();
		await expect(page.locator('div[data-shell="top"]')).toBeVisible();
		await expect(mainNav(page)).toHaveCount(0);
		await expect(settingsNav(page)).toHaveCount(0);
	}
	// Anything else in Settings is Not found for a client, as the admin area was.
	await page.goto('/admin/people');
	await hydrated(page);
	await expect(page.getByRole('heading', { level: 1, name: 'Not found' })).toBeVisible();
});

/** Same-origin links on the page that point at an old settings address. */
const oldLinks = (page: Page) =>
	page.evaluate(() =>
		Array.from(document.querySelectorAll('a[href]'))
			.map((a) => new URL((a as HTMLAnchorElement).href, location.href))
			.filter((u) => u.origin === location.origin)
			.map((u) => u.pathname + u.search)
			.filter((p) => /^\/(admin|sales\/settings)(\/|$|\?)/.test(p))
	);

test('no page links to an old settings address', async ({ page }) => {
	const pages: Record<'admin' | 'sales_lead', string[]> = {
		admin: [
			'/',
			'/settings/notifications',
			'/settings/email',
			'/settings/people',
			'/settings/roles',
			'/settings/roles?side=client',
			`/settings/roles/${world.detail.role}`,
			'/settings/roles/new?side=studio',
			`/settings/people/${world.detail.studio_person}/data`,
			'/settings/clients',
			'/settings/calendar',
			'/settings/health',
			'/settings/ai-helper',
			'/settings/audit',
			'/help/correcting-recorded-decisions',
			...['statuses', 'day', 'team', 'calling', 'whatsapp', 'email', 'reminders', 'board', 'reasons'].map((s) => `/settings/sales/${s}`)
		],
		sales_lead: ['/sales/today', '/settings/notifications', '/settings/email', '/settings/sales/team', '/settings/sales/email']
	};
	for (const [who, addresses] of Object.entries(pages) as [keyof typeof pages, string[]][]) {
		await signInAs(page, world.people[who].email);
		for (const address of addresses) {
			const res = await page.goto(address);
			await hydrated(page);
			expect(res?.status(), `${who} on ${address}`).toBe(200);
			// Health's details hold links too.
			const details = page.getByRole('button', { name: 'Details' });
			if (await details.isVisible()) await details.click();
			expect(await oldLinks(page), `${who} on ${address}`).toEqual([]);
		}
	}
});
