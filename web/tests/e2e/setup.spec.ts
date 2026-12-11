/**
 * The setup checklist (UI redesign spec Part 3, "Setup checklist"; plan Task F2; rulings R24,
 * R42): the block in the sidebar's foot ("Setup: 0 of 3" and a thin line), the Setup page under
 * Settings > System, hiding the block and showing it again, a rep's own block ("Connect your
 * Google account"), and the block in More on a phone. The world is `POST /api/test/ux-world`;
 * Google is the API's fake (`SALES_GOOGLE_FAKE=1`), its consent page answered here (`fakeConsent`).
 *
 * What the world gives (GET /api/setup on the test server): the sales lead has google (not
 * connected), calling_reps ("0 of 4 reps are set up") and apollo (no key: the server's owner's);
 * the Admin has all eight, three done (calling_server, ai_helper, invite_team); a rep has google.
 */
import { expect, test, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { callingOn } from './calls';
import { fakeConsent } from './google-consent';
import { bottomBar, hydrated, mainNav, moreSheet, openMore, settingsNav } from './nav';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 180_000 });

const DESKTOP = { width: 1366, height: 768 };
const PHONE = { width: 390, height: 844 };

let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

/** The block: a link, wherever it is drawn (the sidebar's foot; More on a phone). */
const block = (scope: Page | Locator) => scope.getByTestId('setup-block');
const row = (page: Page, id: string) => page.locator(`[data-testid="setup-item"][data-id="${id}"]`);

/** `a` comes before `b` in the page (document order). */
async function expectBefore(a: Locator, b: Locator, what: string) {
	const before = await a.evaluate((x, y) => !!(y && x.compareDocumentPosition(y) & Node.DOCUMENT_POSITION_FOLLOWING), await b.elementHandle());
	expect(before, what).toBe(true);
}

test('a sales lead sees "Setup: 0 of 3", opens the three rows, and once Google is connected elsewhere the block says "Setup: 1 of 3" after Settings', async ({
	page,
	context
}) => {
	const lead = world.people.sales_lead;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, lead.email);
	await open(page, '/sales/today');

	// The foot's first piece, outside the menu, with its thin line.
	await expect(block(page)).toHaveAccessibleName('Setup: 0 of 3');
	await expect(block(page)).toHaveText('Setup: 0 of 3');
	await expect(block(page).getByTestId('setup-line')).toBeVisible();
	await expect(mainNav(page).getByTestId('setup-block')).toHaveCount(0);
	await expectBefore(block(page), page.getByRole('link', { name: /^Settings\b/ }).first(), 'the block before Settings');

	await block(page).click();
	await page.waitForURL((u) => u.pathname === '/settings/setup');
	await hydrated(page);
	await expect(page.getByRole('heading', { level: 1, name: 'Setup' })).toBeVisible();
	await expect(page.getByText('0 of 3 done', { exact: true })).toBeVisible();
	await expect(settingsNav(page).getByRole('link', { name: 'Setup', exact: true })).toHaveAttribute('aria-current', 'page');
	await expect(page.getByTestId('setup-item')).toHaveCount(3);
	await expect(page.getByTestId('setup-item').locator('h2')).toHaveText([
		'Connect your Google account, to do',
		'Set up calling for each rep, to do',
		'Connect Apollo, to do'
	]);
	await expect(row(page, 'google')).toContainText('Connect it so your mail and meetings with each lead show on the lead.');
	await expect(row(page, 'google').getByRole('link', { name: 'Open Email and calendar', exact: true })).toHaveAttribute('href', '/settings/email');
	await expect(row(page, 'calling_reps')).toContainText('0 of 4 reps are set up');
	await expect(row(page, 'calling_reps').getByRole('link', { name: 'Open Calling', exact: true })).toHaveAttribute('href', '/settings/sales/calling');
	// Apollo's key is the server's: said plainly, named, and no link.
	await expect(row(page, 'apollo')).toContainText('Missing on the server: APOLLO_API_KEY');
	await expect(row(page, 'apollo')).toContainText('Only the person who runs the server can change this.');
	await expect(row(page, 'apollo').getByRole('link')).toHaveCount(0);

	// Google is connected in another tab while this one stays in Settings: the block says so once
	// the person leaves Settings (no reload here).
	await page.getByRole('link', { name: 'Notifications', exact: true }).first().click();
	await page.waitForURL((u) => u.pathname === '/settings/notifications');
	const other = await context.newPage();
	await fakeConsent(other, lead.email);
	await open(other, '/settings/email');
	await other.getByTestId('google-connection').getByTestId('connect-google-button').click();
	await expect(other).toHaveURL(/\/settings\/email\?google=connected$/);
	// That page loaded again: its block read the change.
	await hydrated(other);
	await expect(block(other)).toHaveAccessibleName('Setup: 1 of 3');
	await other.close();

	await expect(block(page)).toHaveAccessibleName('Setup: 0 of 3');
	await settingsNav(page).getByRole('link', { name: 'Back to app', exact: true }).click();
	await page.waitForURL((u) => !u.pathname.startsWith('/settings'));
	await expect(block(page)).toHaveAccessibleName('Setup: 1 of 3');
	await block(page).click();
	await page.waitForURL((u) => u.pathname === '/settings/setup');
	await expect(row(page, 'google')).toHaveAttribute('data-done', 'true');
	await expect(row(page, 'google').locator('h2')).toHaveText('Your Google account is connected, done');
	// Done: the title alone (no line that only says it again, no link).
	await expect(row(page, 'google').locator('p')).toHaveCount(0);
	await expect(row(page, 'google').getByRole('link')).toHaveCount(0);
	await expect(page.getByText('1 of 3 done', { exact: true })).toBeVisible();
});

test('folded, the block keeps its name and shows it on keyboard focus', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.sales_lead.email);
	await open(page, '/sales/today');
	await page.getByRole('button', { name: 'Fold the sidebar', exact: true }).click();
	await expect(block(page)).toHaveAccessibleName('Setup: 0 of 3');
	// Folded: the icon alone (the words stay as its name, never display:none).
	await expect.poll(async () => (await block(page).boundingBox())?.width ?? 999).toBeLessThan(64);
	await block(page).focus();
	await expect(page.getByRole('tooltip').filter({ hasText: 'Setup: 0 of 3' }).filter({ visible: true })).toHaveCount(1);
});

test('hiding removes the block; the page then offers "Show in the sidebar", which brings it back', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.sales_lead.email);
	await open(page, '/settings/setup');
	await expect(block(page)).toBeVisible();
	await page.getByRole('button', { name: 'More for Setup', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Hide from the sidebar', exact: true }).click();
	await expect(block(page)).toHaveCount(0);
	const show = page.getByRole('button', { name: 'Show in the sidebar', exact: true });
	await expect(show).toBeVisible();
	await expect.poll(() => page.evaluate(() => localStorage.getItem('xp.setup.hidden'))).toBe(JSON.stringify([world.people.sales_lead.id]));

	// It stays hidden on every page and after a reload; the list itself stays under Settings.
	await page.reload();
	await hydrated(page);
	await expect(show).toBeVisible();
	await expect(page.getByTestId('setup-item')).toHaveCount(3);
	await open(page, '/sales/today');
	await expect(mainNav(page)).toBeVisible();
	await expect(block(page)).toHaveCount(0);

	await open(page, '/settings/setup');
	await show.click();
	await expect(block(page)).toHaveAccessibleName('Setup: 0 of 3');
	await expect(show).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'More for Setup', exact: true })).toBeFocused();
});

test("a rep's block is their Google account; connected, there is none; the Setup page is Not found for them", async ({ page }) => {
	const rep = world.people.rep;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, '/sales/today');
	await expect(block(page)).toHaveAccessibleName('Connect your Google account');
	await expect(block(page)).toHaveAttribute('href', '/settings/email');
	await expect(block(page).getByTestId('setup-line')).toHaveCount(0);

	await fakeConsent(page, rep.email);
	await block(page).click();
	await page.waitForURL((u) => u.pathname === '/settings/email');
	await hydrated(page);
	await page.getByTestId('google-connection').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(/\/settings\/email\?google=connected$/);
	await hydrated(page);
	await expect(settingsNav(page)).toBeVisible();
	await expect(block(page)).toHaveCount(0);
	await open(page, '/sales/today');
	await expect(mainNav(page)).toBeVisible();
	await expect(block(page)).toHaveCount(0);

	// R24: no Setup in their Settings, and its address is Not found.
	await open(page, '/settings/setup');
	await expect(page.getByRole('heading', { level: 1, name: 'Not found' })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Setup', exact: true })).toHaveCount(0);
});

test('the Admin sees "Setup: 3 of 8"; WhatsApp is the server owner\'s, said plainly and named, with no link', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	await expect(block(page)).toHaveAccessibleName('Setup: 3 of 8');
	await block(page).click();
	await page.waitForURL((u) => u.pathname === '/settings/setup');
	await expect(page.getByTestId('setup-item')).toHaveCount(8);
	const wa = row(page, 'whatsapp_real');
	await expect(wa.locator('h2')).toHaveText('Switch WhatsApp to real messages, to do');
	await expect(wa).toContainText('Set on the server: WHATSAPP_PROVIDER');
	await expect(wa).toContainText('Only the person who runs the server can change this.');
	await expect(wa.getByRole('link')).toHaveCount(0);
	// Done: what is true; a line only when it adds a fact; the owner's sentence only while open.
	const team = row(page, 'invite_team');
	await expect(team).toHaveAttribute('data-done', 'true');
	await expect(team.locator('h2')).toHaveText('Your team is invited, done');
	await expect(team).toContainText('14 people are active in the studio.');
	await expect(team.getByRole('link')).toHaveCount(0);
	const server = row(page, 'calling_server');
	await expect(server.locator('h2')).toHaveText('Calling is set up on the server, done');
	await expect(server.locator('p')).toHaveCount(0);
});

test('R42: at 390 the block is in More, before the groups; it opens Setup and More closes', async ({ page }) => {
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.sales_lead.email);
	await open(page, '/sales/today');
	await expect(bottomBar(page)).toBeVisible();
	await openMore(page);
	const sheet = moreSheet(page);
	await expect(block(sheet)).toHaveAccessibleName('Setup: 0 of 3');
	await expectBefore(block(sheet), sheet.getByRole('link', { name: /^Today\b/ }), 'the block before the groups');
	const box = await block(sheet).boundingBox();
	// A 44 px row (sub-pixel layout gives 43.999996).
	expect(Math.round(box?.height ?? 0), 'a 44 px row').toBeGreaterThanOrEqual(44);
	await block(sheet).click();
	await page.waitForURL((u) => u.pathname === '/settings/setup');
	await expect(sheet).toHaveCount(0);
	await expect(page.getByTestId('setup-item')).toHaveCount(3);
});

test('in a preview: the same rules as the previewed person, read-only (nothing to hide), any hide mark ignored', async ({ page }) => {
	// A preview holds no right that changes things (`can()`), so /api/me and /api/setup answer
	// without sales.settings and settings.manage's items: the Admin who takes leads keeps the page
	// (users.manage, settings.manage in the role) with one item, google.
	const who = world.people.admin_takes_leads;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	// M3: a hide mark (the Admin's own, or one for that person) is ignored in a preview.
	await open(page, '/');
	await page.evaluate((ids) => localStorage.setItem('xp.setup.hidden', JSON.stringify(ids)), [world.people.admin.id, who.id]);
	const started = await page.request.post(`/api/admin/preview/${who.id}`);
	expect(started.status(), await started.text()).toBe(204);
	await open(page, '/settings/setup');
	await expect(page.getByTestId('preview-banner')).toBeVisible();
	await expect(block(page)).toHaveAccessibleName('Setup: 0 of 1');
	await expect(page.getByTestId('setup-item')).toHaveCount(1);
	await expect(row(page, 'google')).toBeVisible();
	await expect(page.getByRole('button', { name: 'More for Setup', exact: true })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Show in the sidebar', exact: true })).toHaveCount(0);
});

/** Connect the signed-in person's Google from Settings > Email and calendar (the fake consent). */
async function connectGoogle(page: Page, email: string) {
	await fakeConsent(page, email);
	await open(page, '/settings/email');
	await page.getByTestId('google-connection').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(/\/settings\/email\?google=connected$/);
	await hydrated(page);
}

/** Every rep (the four of "0 of 4 reps are set up") gets a phone at the fake provider. */
async function everyRepSetUp(request: APIRequestContext) {
	for (const key of ['rep', 'rep_b', 'sales_lead', 'admin_takes_leads'] as const) await callingOn(request, world.people[key].id);
}

test("R43: with only the server's items open, a sales lead's block goes away (the page still lists them); an Admin's stays", async ({ page, context, request }) => {
	await everyRepSetUp(request);
	await page.setViewportSize(DESKTOP);
	const lead = world.people.sales_lead;
	await signInAs(page, lead.email);
	await connectGoogle(page, lead.email);
	await open(page, '/sales/today');
	await expect(mainNav(page)).toBeVisible();
	await expect(block(page)).toHaveCount(0);
	await open(page, '/settings/setup');
	await expect(page.getByText('2 of 3 done', { exact: true })).toBeVisible();
	await expect(row(page, 'apollo').locator('h2')).toHaveText('Connect Apollo, to do');
	await expect(row(page, 'apollo')).toContainText('Only the person who runs the server can change this.');
	await expect(block(page)).toHaveCount(0);

	await context.clearCookies();
	const admin = world.people.admin;
	await signInAs(page, admin.email);
	await connectGoogle(page, admin.email);
	await open(page, '/');
	// google, calling_reps, calling_server, ai_helper, invite_team done; WhatsApp, email, Apollo open.
	await expect(block(page)).toHaveAccessibleName('Setup: 5 of 8');
});
