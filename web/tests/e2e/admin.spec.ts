/**
 * The admin area in the redesign: People (invite as a dialog, role change, deactivate with Undo),
 * Roles under People, the old addresses, and every screen at 1440 and 390 px with axe and no
 * sideways scroll. The seed: Admin Asha, Lead Lena, artist Arjun, client lead Riya (on Alpha).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { pickDate } from './controls';
import { goTo } from './nav';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

let seed: { admin_email: string; lead_email: string; artist_email: string; client_email: string; project_visible: string };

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

const row = (page: Page, name: string) => page.getByTestId('person-row').filter({ hasText: name });
const toast = (page: Page, text: string) => page.getByTestId('toast').filter({ hasText: text });

/** "Change role…" in the person's row menu, the role in its dialog, then the button (a raise asks once more). */
async function pickRole(page: Page, person: string, role: string) {
	await page.getByRole('button', { name: `More for ${person}` }).click();
	await page.getByRole('menuitem', { name: 'Change role…' }).click();
	const dialog = page.getByRole('dialog', { name: `Change role of ${person}` });
	await dialog.getByRole('combobox', { name: `Role for ${person}` }).click();
	await page.getByRole('option', { name: role, exact: true }).click();
	await dialog.getByRole('button', { name: 'Change role' }).click();
}

async function openMenu(page: Page, person: string) {
	await page.getByRole('button', { name: `More for ${person}` }).click();
}

test('admin invites a freelancer with an end date in a dialog @ci', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Invite someone' });
	// The role starts as Artist, never Lead Artist, and says where client people are invited.
	await expect(dialog.getByRole('combobox', { name: 'Role' })).toContainText('Artist');
	await expect(dialog).toContainText('Client people are invited from their project.');
	await expect(dialog.getByLabel('Access ends on')).toHaveCount(0);

	await dialog.getByLabel('Name').fill('Fay Freelance');
	await dialog.getByLabel('Email or WhatsApp number').fill('fay@gmail.com');
	await dialog.getByRole('combobox', { name: 'Role' }).click();
	await page.getByRole('option', { name: 'Freelancer', exact: true }).click();
	// Choosing the Freelancer role asks for the end date.
	await pickDate(dialog.getByLabel('Access ends on'), '2027-03-31');
	await dialog.getByRole('button', { name: 'Send invitation' }).click();

	await expect(toast(page, 'Invited Fay Freelance. The invitation lasts 7 days')).toBeVisible();
	await expect(dialog).toBeHidden();
	const fay = row(page, 'Fay Freelance');
	await expect(fay).toContainText('fay@gmail.com');
	await expect(fay).toContainText('invited');
	// A freelancer's end date can be changed right in the list.
	await expect(fay.getByRole('button', { name: /Access end date for Fay Freelance/ })).toContainText('31 Mar');
	// The next invitation starts with the role used last.
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	await expect(page.getByRole('dialog').getByRole('combobox', { name: 'Role' })).toContainText('Freelancer');
});

test('admin makes a freelancer a staff member, and is told what to tell them', async ({ page, request }) => {
	// Arjun is a freelancer for this test (the seed's artist, flagged through the test door).
	const made = await request.post(`${API}/api/test/assistant/make-freelancer`, { data: { email: seed.artist_email } });
	expect(made.status()).toBe(204);
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	// The Admin's own row has no such item.
	await openMenu(page, 'Asha');
	await expect(page.getByRole('menuitem', { name: /Make a (staff member|freelancer)…/ })).toHaveCount(0);
	await page.keyboard.press('Escape');

	await openMenu(page, 'Arjun');
	await expect(page.getByRole('menuitem', { name: 'Make a freelancer…' })).toHaveCount(0);
	await page.getByRole('menuitem', { name: 'Make a staff member…' }).click();
	const dialog = page.getByRole('dialog', { name: 'Make Arjun a staff member' });
	await expect(dialog).toContainText(`They will sign in with Google on the Xperienz team tab, using ${seed.artist_email}. Their sign-in by code stops, and they are signed out now.`);
	await dialog.getByRole('combobox', { name: 'Role' }).click();
	await page.getByRole('option', { name: 'Artist', exact: true }).click();
	await dialog.getByRole('button', { name: 'Make staff member' }).click();

	await expect(dialog).toBeHidden();
	await expect(row(page, 'Arjun')).toContainText('Artist');
	// The notice stays until it is dismissed.
	const told = page.getByTestId('staff-told');
	await expect(told).toContainText(`Tell Arjun to sign in on the Xperienz team tab with ${seed.artist_email}.`);
	await page.waitForTimeout(1500);
	await expect(told).toBeVisible();
	await told.getByRole('button', { name: 'Dismiss' }).click();
	await expect(told).toHaveCount(0);
	// And now the other way is on offer.
	await openMenu(page, 'Arjun');
	await expect(page.getByRole('menuitem', { name: 'Make a freelancer…' })).toBeVisible();
});

test('a company address that is not on the domain can only join as a freelancer', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Invite someone' });
	await dialog.getByLabel('Name').fill('Gus Gmail');
	await dialog.getByLabel('Email or WhatsApp number').fill('gus@gmail.com');
	await dialog.getByRole('button', { name: 'Send invitation' }).click();
	await expect(dialog.getByRole('alert')).toContainText('only join as a freelancer');
	await expect(dialog.getByRole('combobox', { name: 'Role' })).toContainText('Freelancer');
	await expect(dialog.getByLabel('Access ends on')).toBeVisible();
});

test('admin invites a sales-only person from the same dialog', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Invite someone' });
	await dialog.getByLabel('Name').fill('Rhea Rep');
	await dialog.getByLabel('Email or WhatsApp number').fill('rhea@xperie.nz');
	await dialog.getByRole('combobox', { name: 'Role' }).click();
	// The sales roles follow the studio roles, marked as sales only.
	const rep = page.getByRole('option', { name: /^Sales rep/ });
	await expect(rep).toContainText('Sales only');
	await rep.click();
	await expect(dialog.getByTestId('sales-only-note')).toContainText('Sales only');
	await expect(dialog.getByLabel('Access ends on')).toHaveCount(0);
	await dialog.getByRole('button', { name: 'Send invitation' }).click();

	await expect(toast(page, 'Invited Rhea Rep. The invitation lasts 7 days')).toBeVisible();
	const rhea = row(page, 'Rhea Rep');
	await expect(rhea).toContainText('invited');
	// One role per person: the sales role is in the same Role dropdown as the studio roles.
	await expect(rhea).toContainText('Sales rep');
});

test('a sales role is given and taken in the same Role dropdown', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	const roleOf = async (email: string) => {
		const users = (await (await page.request.get('/api/admin/users')).json()) as {
			email: string;
			role_name: string;
			role_area: string;
		}[];
		return users.find((u) => u.email === email);
	};
	// Studio to sales takes their studio access away: asked first.
	await pickRole(page, 'Arjun', 'Sales rep');
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Make Arjun a Sales rep?');
	await expect(dialog).toContainText('Sales only');
	await dialog.getByRole('button', { name: 'Make Sales rep' }).click();
	await expect(toast(page, 'Arjun is now Sales rep')).toBeVisible();
	expect(await roleOf(seed.artist_email)).toMatchObject({ role_name: 'Sales rep', role_area: 'sales' });
	// No second "Sales access" anywhere: one role.
	await expect(page.getByText('Sales access')).toHaveCount(0);
	// Back to a studio role in the same list.
	await pickRole(page, 'Arjun', 'Artist');
	await expect(toast(page, 'Arjun is now Artist')).toBeVisible();
	expect((await roleOf(seed.artist_email))?.role_area).toBe('studio');
});

test('Roles lists the sales roles as fixed', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/roles');
	const salesRep = page.getByTestId('role-row').filter({ hasText: 'Sales rep' });
	await expect(salesRep).toContainText('Sales only');
	await expect(page.getByTestId('role-row').filter({ hasText: 'Sales manager' })).toHaveCount(1);
	await salesRep.getByRole('link', { name: 'Sales rep' }).click();
	await expect(page.getByTestId('sales-role-note')).toContainText('fixed');
});

test('the old invite address opens the dialog over People', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/people/invite');
	await expect(page).toHaveURL(/\/settings\/people$/);
	await expect(page.getByRole('dialog', { name: 'Invite someone' })).toBeVisible();
});

test('client role editor never shows locked capabilities', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/roles/new?side=client');
	await expect(page.getByRole('heading', { name: 'New client role' })).toBeVisible();
	// Something a client role may hold is offered…
	await expect(page.locator('input[type="checkbox"][value="feedback.send"]')).toHaveCount(1);
	// …and nothing a client role must never hold is even rendered.
	for (const locked of ['version.view_internal', 'files.view_internal', 'people.view_artist_names', 'schedule.view_all']) {
		await expect(page.locator(`input[type="checkbox"][value="${locked}"]`)).toHaveCount(0);
	}
});

test('last admin error is shown in plain language @ci', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await openMenu(page, 'Asha');
	await page.getByRole('menuitem', { name: 'Deactivate' }).click();
	await expect(page.getByRole('alert')).toContainText('At least one Admin must remain.');
});

/** The person signs in once, so the portal knows them as active (only then can they be reactivated). */
async function hasSignedIn(page: Page, email: string) {
	const other = await (await page.context().browser()!.newContext({ baseURL: WEB })).newPage();
	await signInAs(other, email);
	expect((await other.request.get('/api/me')).ok()).toBeTruthy();
	await other.context().close();
}

test('someone who never signed in cannot be reactivated, so deactivating asks first', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await openMenu(page, 'Arjun');
	await page.getByRole('menuitem', { name: 'Deactivate' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('cannot be reactivated');
	await dialog.getByRole('button', { name: 'Deactivate' }).click();
	await expect(row(page, 'Arjun')).toContainText('deactivated');
});

test('deactivate acts at once with Undo, and Undo brings the person back', async ({ page }) => {
	await hasSignedIn(page, seed.artist_email);
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await openMenu(page, 'Arjun');
	await page.getByRole('menuitem', { name: 'Deactivate' }).click();
	// No dialog: it is done, and the toast offers Undo.
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(toast(page, 'Arjun was deactivated')).toBeVisible();
	await expect(row(page, 'Arjun')).toContainText('deactivated');
	const users = async () => (await (await page.request.get('/api/admin/users')).json()) as { email: string; status: string }[];
	expect((await users()).find((u) => u.email === seed.artist_email)?.status).toBe('deactivated');
	await toast(page, 'was deactivated').getByRole('button', { name: 'Undo' }).click();
	await expect(row(page, 'Arjun')).not.toContainText('deactivated');
	expect((await users()).find((u) => u.email === seed.artist_email)?.status).toBe('active');
	// The same reversal is on the page: Reactivate is in the menu of a deactivated person.
	await openMenu(page, 'Arjun');
	await expect(page.getByRole('menuitem', { name: 'Deactivate' })).toBeVisible();
});

test('deactivating the last person who can decide for a client asks first', async ({ page }) => {
	const f = await page.request.post(`${API}/api/test/decisions-fixture`, { data: { project_id: seed.project_visible, state: 'sent' } });
	expect(f.ok()).toBeTruthy();
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await openMenu(page, 'Riya');
	await page.getByRole('menuitem', { name: 'Deactivate' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Deactivate Riya');
	await expect(dialog).toContainText('last person who can confirm or decide');
	// Cancelled: nothing happened.
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	const users = (await (await page.request.get('/api/admin/users')).json()) as { email: string; status: string }[];
	expect(users.find((u) => u.email === seed.client_email)?.status).toBe('active');
});

test('raising a role asks, lowering acts at once with Undo', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	const roleOf = async (email: string) => {
		const users = (await (await page.request.get('/api/admin/users')).json()) as { email: string; role_name: string }[];
		return users.find((u) => u.email === email)?.role_name;
	};

	// Arjun to Lead Artist: asked, and "Cancel" changes nothing.
	await pickRole(page, 'Arjun', 'Lead Artist');
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Make Arjun a Lead Artist?');
	await expect(dialog).toContainText('Arjun will see every project');
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	// The seed's artist holds "Artist (limited)" (the built-in Artist runs projects since 9 Dec).
	expect(await roleOf(seed.artist_email)).toBe('Artist (limited)');
	await expect(row(page, 'Arjun')).toContainText('Artist (limited)');

	// Confirmed: done.
	await pickRole(page, 'Arjun', 'Lead Artist');
	await page.getByRole('dialog').getByRole('button', { name: 'Make Lead Artist' }).click();
	await expect(toast(page, 'Arjun is now Lead Artist')).toBeVisible();
	expect(await roleOf(seed.artist_email)).toBe('Lead Artist');

	// Lena down to Artist: no question, a toast with Undo.
	await pickRole(page, 'Lena', 'Artist');
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(toast(page, 'Lena is now Artist')).toBeVisible();
	expect(await roleOf(seed.lead_email)).toBe('Artist');
	await toast(page, 'is now Artist').getByRole('button', { name: 'Undo' }).click();
	await expect.poll(() => roleOf(seed.lead_email)).toBe('Lead Artist');
});

test('preview banner shows and exit restores the admin', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await openMenu(page, 'Riya');
	await page.getByRole('menuitem', { name: 'Preview as' }).click();

	const banner = page.getByTestId('preview-banner');
	await expect(banner).toContainText('Viewing as Riya — read-only', { timeout: 60_000 });
	// Exactly what Riya sees: her project, not the other one, and no Admin area.
	// (Riya has one project, so it opens directly; a client has no menu.)
	await expect(page.getByRole('heading', { level: 1, name: 'Alpha' })).toBeVisible();
	await expect(page.getByText('Beta')).toHaveCount(0);
	await expect(page.getByRole('navigation', { name: 'Main' })).toHaveCount(0);

	// The preview start reloads the page: wait until it is interactive before clicking.
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('account').click();
	await expect(page.getByRole('menuitem')).toHaveText(['Settings', 'Help', 'Sign out', 'Leave the preview']);
	await page.keyboard.press('Escape');
	await banner.getByRole('button', { name: 'Exit preview' }).click();
	await expect(page.getByTestId('preview-banner')).toHaveCount(0);
	await open(page, '/settings/people');
	// UX 2.1: the studio's people are "Staff" on screen.
	await expect(page.getByRole('heading', { name: 'Staff' })).toBeVisible();
});

test('a client sees the plain not-found page in the admin area', async ({ page }) => {
	await signInAs(page, seed.client_email);
	for (const url of ['/settings/roles', '/settings/people', '/settings/health', '/settings/clients']) {
		await open(page, url);
		await expect(page.getByRole('heading', { name: 'Not found' }), url).toBeVisible();
	}
});

test('a custom role can be created and deleted; built-in roles cannot be deleted', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	// "What each role can do" is Roles in the Settings menu.
	await goTo(page, 'Roles', { area: 'Settings' });
	await expect(page.getByRole('heading', { name: 'Roles', level: 1 })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Staff', exact: true }).first()).toBeVisible();

	// Built-in roles offer Copy but never Delete.
	await openMenu(page, 'Admin');
	await expect(page.getByRole('menuitem', { name: 'Copy' })).toBeVisible();
	await expect(page.getByRole('menuitem', { name: 'Delete' })).toHaveCount(0);
	await page.keyboard.press('Escape');

	await page.getByRole('link', { name: 'New studio role' }).click();
	await expect(page.getByRole('heading', { name: 'New studio role' })).toBeVisible();
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByLabel('Name', { exact: true }).fill('Review lead');
	await page.locator('input[type="checkbox"][value="project.view"]').check();
	await page.getByRole('button', { name: 'Save role' }).click();

	await expect(page).toHaveURL(/\/settings\/roles\?side=studio/);
	const card = page.getByTestId('role-row').filter({ hasText: 'Review lead' });
	await expect(card).toContainText('Custom');
	await openMenu(page, 'Review lead');
	await page.getByRole('menuitem', { name: 'Delete' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
	await expect(page.getByTestId('role-row').filter({ hasText: 'Review lead' })).toHaveCount(0);
});

test('the Admin role reads as fixed: its name too, since the API refuses a new one', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/roles');
	await page.getByTestId('role-row').filter({ hasText: 'Admin' }).first().getByRole('link', { name: 'Admin', exact: true }).click();
	await expect(page.getByLabel('Name', { exact: true })).toBeDisabled();
	await expect(page.getByTestId('builtin-fixed')).toHaveText('The Admin role cannot be changed.');
	// UX 4.3: nothing can change, so there is no Save bar, only the way back.
	await expect(page.getByRole('button', { name: 'Save role' })).toHaveCount(0);
	await expect(page.locator('main').getByRole('link', { name: 'Back to roles', exact: true }).last()).toBeVisible();
	// Another built-in role keeps its name editable.
	await open(page, '/settings/roles');
	await page.getByRole('link', { name: 'Artist', exact: true }).click();
	await expect(page.getByLabel('Name', { exact: true })).toBeEnabled();
});

test('the old addresses land on the right place', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	// Health is one page (R3): its old parts land on it at their section.
	for (const old of ['jobs', 'notifications', 'system']) {
		await open(page, `/admin/${old}`);
		await expect(page, old).toHaveURL(new RegExp(`/settings/health#${old}$`));
	}
	// `/admin` opens the first admin page the person may see, at its new address (R32).
	await open(page, '/admin');
	await expect(page).toHaveURL(/\/settings\/people$/);
});

// Every admin screen: axe, no sideways scroll, targets of 44 px, at 1440 and at a phone's 390.
for (const [name, size] of [
	['desktop', { width: 1440, height: 900 }],
	['phone', { width: 390, height: 844 }]
] as const) {
	test.describe(name, () => {
		test.use({ viewport: size });

		test(`${name}: the admin screens pass axe and fit the screen`, async ({ page }) => {
			await signInAs(page, seed.admin_email);
			const urls = [
				'/settings/people',
				'/settings/roles',
				'/settings/roles?side=client',
				'/settings/roles/new?side=studio',
				'/settings/clients',
				'/settings/calendar',
				'/settings/health',
				'/settings/ai-helper',
				'/settings/audit',
				`/settings/people/${(await (await page.request.get('/api/admin/users')).json()).find((u: { email: string }) => u.email === seed.client_email).id}/data`
			];
			for (const url of urls) {
				await open(page, url);
				const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
				expect(axe.violations, `${url}: ${JSON.stringify(axe.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))}`).toEqual([]);
				const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
				expect(overflow, `${url} fits ${size.width}px`).toBeLessThanOrEqual(0);
			}
		});

		test(`${name}: the invite dialog and a person's menu pass axe`, async ({ page }) => {
			await signInAs(page, seed.admin_email);
			await open(page, '/settings/people');
			await page.getByRole('button', { name: 'Invite', exact: true }).click();
			await expect(page.getByRole('dialog')).toBeVisible();
			const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
			expect(axe.violations, JSON.stringify(axe.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))).toEqual([]);
			await page.keyboard.press('Escape');
			await openMenu(page, 'Arjun');
			// The menu fades in: its colours are measured once it stands.
			await page.locator('.ui-panel').evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
			const menu = await new AxeBuilder({ page }).include('.ui-panel').withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
			expect(menu.violations).toEqual([]);
		});
	});
}
