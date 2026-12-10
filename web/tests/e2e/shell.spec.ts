/**
 * The new shell (UI redesign spec Part 1; plan Tasks S1, S2, S3, S5): the definition of done of
 * Parts S, F and P, written before the shell exists (Task V1). Until then every test fails at
 * its first look for the sidebar (`html[data-shell]`, the fold button, the bottom bar).
 *
 * The expected menus are the spec's sidebar table and the plan's Task S1 tests, with ruling R11
 * (a staff Artist's Settings has You and Studio: Clients). The world is `POST /api/test/ux-world`;
 * after the first page of a test, every move between items goes through the sidebar (`goTo`).
 */
import { expect, test, type Locator, type Page } from '@playwright/test';
import { callingOn, fakeSoftphone } from './calls';
import {
	bottomBar,
	control,
	goTo,
	hydrated,
	itemName,
	mainNav,
	moreButton,
	moreSheet,
	openMore,
	openSettings,
	settingsItem,
	settingsNav
} from './nav';
import { reachable } from './reach';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxPerson, type UxPersonKey, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 180_000 });

const DESKTOP = { width: 1366, height: 768 };
const NARROW = { width: 1100, height: 768 };
const PHONE = { width: 390, height: 844 };

/** The spec's sidebar table: each item's address. */
const HREF: Record<string, string> = {
	Home: '/',
	Projects: '/projects',
	Schedule: '/schedule',
	'My work': '/my-work',
	Today: '/sales/today',
	Inbox: '/sales/inbox',
	People: '/sales/people',
	Companies: '/sales/companies',
	'My numbers': '/sales/numbers',
	Team: '/sales/team',
	Numbers: '/sales/numbers',
	Imports: '/sales/imports',
	Parked: '/sales/parked'
};

type Groups = [heading: string, labels: string[]][];

const STUDIO = ['Home', 'Projects', 'Schedule', 'My work'];
const SALES = ['Today', 'Inbox', 'People', 'Companies'];
const SALES_TEAM = ['Team', 'Numbers', 'Imports', 'Parked'];
const MAIN_HEADINGS = ['Studio', 'Sales', 'Sales team'];
const SETTINGS_HEADINGS = ['You', 'Studio', 'Sales', 'System'];

interface Shell {
	/** The first page (the person's landing page) and the item open on it. */
	start: string;
	current: string;
	groups: Groups;
	brand: 'Xperienz' | 'Xperienz Sales';
	/** Settings: the group headings shown, and the item labels when the plan pins them. */
	settingsHeadings?: string[];
	settingsLabels?: string[];
}

const ADMIN: Shell = {
	start: '/',
	current: 'Home',
	groups: [
		['Studio', STUDIO],
		['Sales', SALES],
		['Sales team', SALES_TEAM]
	],
	brand: 'Xperienz',
	settingsHeadings: SETTINGS_HEADINGS
};

const SHELLS: Partial<Record<UxPersonKey, Shell>> = {
	admin: ADMIN,
	admin_takes_leads: ADMIN,
	lead_artist: { start: '/', current: 'Home', groups: [['', STUDIO]], brand: 'Xperienz' },
	// Ruling R11: project.create opens Clients today, so Settings has You and Studio (Clients).
	artist: {
		start: '/',
		current: 'Home',
		groups: [['', STUDIO]],
		brand: 'Xperienz',
		settingsHeadings: ['You', 'Studio'],
		settingsLabels: ['Notifications', 'Clients']
	},
	freelancer: { start: '/my-work', current: 'My work', groups: [['', ['My work', 'Projects']]], brand: 'Xperienz' },
	sales_lead: {
		start: '/sales/today',
		current: 'Today',
		groups: [
			['Sales', SALES],
			['Sales team', SALES_TEAM]
		],
		brand: 'Xperienz Sales',
		settingsHeadings: ['You', 'Sales', 'System']
	},
	rep: {
		start: '/sales/today',
		current: 'Today',
		groups: [['', [...SALES, 'My numbers']]],
		brand: 'Xperienz Sales',
		settingsHeadings: [],
		settingsLabels: ['Notifications', 'Email and calendar']
	}
};

const labelsOf = (groups: Groups) => groups.flatMap(([, labels]) => labels);

/** The menu's items: its links, less the foot's (Settings, Notifications, Help) and in-page ones. */
const itemLinks = (scope: Locator) =>
	scope.locator('a[href]:not([href^="/settings"]):not([href^="/notifications"]):not([href^="/help"]):not([href^="#"])');

async function open(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

/** Shown group headings are exactly `shown` of `all`. */
async function expectHeadings(scope: Locator, shown: string[], all: string[]) {
	for (const h of all) {
		if (shown.includes(h)) await expect(scope.getByText(h, { exact: true }).first(), `heading ${h}`).toBeVisible();
		else await expect(scope.getByText(h, { exact: true }), `no heading ${h}`).toHaveCount(0);
	}
}

/** `a` comes before `b` in the page (document order). */
async function expectBefore(a: Locator, b: Locator, what: string) {
	const [ha, hb] = [await a.elementHandle(), await b.elementHandle()];
	expect(ha && hb, what).toBeTruthy();
	const before = await a.page().evaluate(([x, y]) => !!(x && y && x.compareDocumentPosition(y) & Node.DOCUMENT_POSITION_FOLLOWING), [ha, hb]);
	expect(before, what).toBe(true);
}

/** The foot's Notifications (its name carries the unread count when there is one). */
const notificationsItem = (page: Page) => control(page, itemName('Notifications')).first();
/** The account button: "{name}, {role}", its accessible name folded or open. */
const accountButton = (page: Page, who: UxPerson) => page.getByRole('button', { name: `${who.name}, ${who.role}`, exact: true });

/**
 * The sidebar from 768 px up: the shell, its items in order with their addresses, one open item,
 * the foot's order. `folded` (64 px, icons with the name as tooltip): the brand and the group
 * headings are not shown, every item keeps its accessible name, address and count.
 */
async function expectSidebar(page: Page, who: UxPerson, shell: Shell, opts: { current?: string; folded?: boolean } = {}) {
	const current = opts.current ?? shell.current;
	await expect(page.locator('html'), 'the studio side has the sidebar shell').toHaveAttribute('data-shell', 'sidebar');
	const nav = mainNav(page);
	await expect(nav).toHaveCount(1);
	await expect(nav).toBeVisible();
	const labels = labelsOf(shell.groups);
	const items = itemLinks(nav);
	await expect(items).toHaveCount(labels.length);
	for (const [i, label] of labels.entries()) {
		await expect(items.nth(i)).toHaveAccessibleName(itemName(label));
		await expect(items.nth(i)).toHaveAttribute('href', HREF[label]);
	}
	if (!opts.folded) await expectHeadings(nav, shell.groups.length > 1 ? shell.groups.map(([h]) => h) : [], MAIN_HEADINGS);
	const open = nav.locator('[aria-current="page"]');
	await expect(open).toHaveCount(1);
	await expect(open).toHaveAccessibleName(itemName(current));
	await expect(accountButton(page, who)).toBeVisible();
	// The foot, in its order: … Notifications, Settings, the account button.
	await expectBefore(notificationsItem(page), settingsItem(page), 'Notifications before Settings');
	await expectBefore(settingsItem(page), accountButton(page, who), 'Settings before the account button');
	if (opts.folded) return;
	await expect(page.getByText(shell.brand, { exact: true }).first()).toBeVisible();
	if (shell.brand === 'Xperienz') await expect(page.getByText('Xperienz Sales', { exact: true })).toHaveCount(0);
}

/** Settings replaces the menu; "Back to app" comes first and returns to the page it left. */
async function expectSettingsRoundTrip(page: Page, shell: Shell) {
	const before = new URL(page.url()).pathname;
	await openSettings(page);
	const nav = settingsNav(page);
	await expect(nav).toBeVisible();
	await expect(mainNav(page)).toHaveCount(0);
	const links = nav.getByRole('link');
	await expect(links.first()).toHaveAccessibleName('Back to app');
	await expect(nav.getByRole('link', { name: 'Notifications', exact: true })).toBeVisible();
	await expect(nav.locator('[aria-current="page"]')).toHaveCount(1);
	if (shell.settingsHeadings) await expectHeadings(nav, shell.settingsHeadings, SETTINGS_HEADINGS);
	if (shell.settingsLabels) {
		await expect(links).toHaveCount(shell.settingsLabels.length + 1);
		for (const [i, label] of shell.settingsLabels.entries()) await expect(links.nth(i + 1)).toHaveAccessibleName(label);
	}
	await links.first().click();
	await page.waitForURL((u) => u.pathname === before);
	await hydrated(page);
	await expect(mainNav(page)).toBeVisible();
	await expect(settingsNav(page)).toHaveCount(0);
}

/** On a phone: the bar with the first three items and More; More holds every group, Settings,
 *  Help and Sign out, and the bar cannot be pressed behind it. */
async function expectPhoneShell(page: Page, shell: Shell) {
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	const bar = bottomBar(page);
	await expect(bar).toBeVisible();
	const labels = labelsOf(shell.groups);
	// The person's first three items (fewer when they have fewer), then More.
	const shown = labels.slice(0, Math.min(3, labels.length));
	const inBar = itemLinks(bar);
	await expect(inBar).toHaveCount(shown.length);
	for (const [i, label] of shown.entries()) await expect(inBar.nth(i)).toHaveAccessibleName(itemName(label));
	await expect(moreButton(page)).toBeVisible();
	await openMore(page);
	const sheet = moreSheet(page);
	for (const label of labels) await expect(sheet.getByRole('link', { name: itemName(label) }), label).toBeVisible();
	await expectHeadings(sheet, shell.groups.length > 1 ? shell.groups.map(([h]) => h) : [], MAIN_HEADINGS);
	await expect(sheet.getByRole('link', { name: /^Settings\b/ })).toBeVisible();
	await expect(control(sheet, 'Help')).toBeVisible();
	await expect(control(sheet, 'Sign out')).toBeVisible();
	expect(await reachable(moreButton(page)), 'the bar behind the sheet').toBe(false);
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(moreButton(page)).toBeVisible();
}

let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

for (const [key, shell] of Object.entries(SHELLS) as [UxPersonKey, Shell][]) {
	test(`${key}: the sidebar, Settings and back, and the phone's bar and More`, async ({ page }) => {
		const who = world.people[key];
		await page.setViewportSize(DESKTOP);
		await signInAs(page, who.email);
		await open(page, shell.start);
		await expectSidebar(page, who, shell);
		await expectSettingsRoundTrip(page, shell);
		await expectSidebar(page, who, shell);

		await page.setViewportSize(PHONE);
		await expectPhoneShell(page, shell);
	});
}

test('folding keeps the names and the focus, survives a reload, and 1100 px folds by itself', async ({ page }) => {
	const rep = world.people.rep;
	const shell = SHELLS.rep as Shell;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, shell.start);
	await expectSidebar(page, rep, shell);
	await expect.poll(() => page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).not.toBe('true');

	await page.getByRole('button', { name: 'Fold the sidebar', exact: true }).click();
	const reopen = page.getByRole('button', { name: 'Open the sidebar', exact: true });
	await expect(reopen).toBeFocused();
	// Folded: icons only, every item keeps its name (a count stays in it: "Inbox, 2").
	await expectSidebar(page, rep, shell, { folded: true });
	await expect(mainNav(page).getByRole('link', { name: `Inbox, ${world.sales.inbox_waiting.length}`, exact: true })).toBeVisible();
	await expect.poll(() => page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).toBe('true');

	await page.reload();
	await hydrated(page);
	await expect(page.getByRole('button', { name: 'Open the sidebar', exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Open the sidebar', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Fold the sidebar', exact: true })).toBeFocused();
	await expect.poll(() => page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).not.toBe('true');

	// Under 1,200 px it folds by itself, without changing the person's choice; wider, it opens.
	await page.setViewportSize(NARROW);
	await expect(page.getByRole('button', { name: 'Open the sidebar', exact: true })).toBeVisible();
	await expectSidebar(page, rep, shell, { folded: true });
	await expect.poll(() => page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).not.toBe('true');
	await page.setViewportSize(DESKTOP);
	await expect(page.getByRole('button', { name: 'Fold the sidebar', exact: true })).toBeVisible();
});

test('the review room and a client keep the top bar, with no Main navigation', async ({ page, browser }) => {
	const room = world.detail.review_room;
	await signInAs(page, world.people.admin.email);
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, `/projects/${room.project_id}/versions/${room.version_id}`);
		await expect(page.locator('html')).toHaveAttribute('data-shell', 'top');
		await expect(page.getByTestId('top-bar')).toBeVisible();
		await expect(mainNav(page)).toHaveCount(0);
		await expect(bottomBar(page)).toHaveCount(0);
	}

	const client = await browser.newContext({ baseURL: WEB });
	await localOnly(client);
	const riya = await client.newPage();
	await signInAs(riya, world.people.client.email);
	for (const size of [DESKTOP, PHONE]) {
		await riya.setViewportSize(size);
		for (const path of ['/', `/projects/${world.detail.client_project}`]) {
			await open(riya, path);
			await expect(riya.locator('html')).toHaveAttribute('data-shell', 'top');
			await expect(riya.getByTestId('top-bar')).toBeVisible();
			await expect(mainNav(riya)).toHaveCount(0);
			await expect(bottomBar(riya)).toHaveCount(0);
		}
	}
	await client.close();
});

test('a call survives People, Settings, Back to app, Find and a lead, and on a phone More', async ({ page, request }) => {
	const rep = world.people.rep;
	const lead = world.sales.called_today[0];
	const other = world.sales.inbox_waiting[0];
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, `/sales/people/${lead.id}`);
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	await expect(card).toContainText(lead.name);
	// Calling is on: the foot's phone state comes before Notifications.
	await expectBefore(control(page, /^(Phone ready|On a call|Phone offline)\b/).first(), notificationsItem(page), 'the phone before Notifications');
	const stillOn = async (where: string) => {
		await expect(card, where).toBeVisible();
		await expect(card, where).toContainText(lead.name);
	};

	await goTo(page, 'People');
	await stillOn('People');
	await openSettings(page);
	await stillOn('Settings');
	await settingsNav(page).getByRole('link', { name: 'Back to app' }).click();
	await page.waitForURL((u) => u.pathname === '/sales/people');
	await stillOn('Back to app');

	await page.getByRole('button', { name: /^Find\b/ }).first().click();
	const find = page
		.getByRole('dialog')
		.filter({ has: page.getByRole('combobox').or(page.getByRole('searchbox')).or(page.getByRole('textbox')) });
	await expect(find).toBeVisible();
	await page.keyboard.type(other.name);
	await find
		.getByRole('option', { name: new RegExp(other.name) })
		.or(find.getByRole('link', { name: new RegExp(other.name) }))
		.first()
		.click();
	await page.waitForURL((u) => u.pathname === `/sales/people/${other.id}`);
	await stillOn('a lead from Find');

	await page.setViewportSize(PHONE);
	await stillOn('a phone');
	await openMore(page);
	await page.keyboard.press('Escape');
	await expect(moreSheet(page)).toHaveCount(0);
	await stillOn('More opened and closed');
});

for (const key of ['rep', 'artist'] as const) {
	for (const [width, size] of [
		['laptop', DESKTOP],
		['phone', PHONE]
	] as const) {
		test(`a preview of the ${key} shows their shell, and Leave the preview works (${width})`, async ({ page }) => {
			const who = world.people[key];
			const shell = SHELLS[key] as Shell;
			await page.setViewportSize(size);
			await signInAs(page, world.people.admin.email);
			const started = await page.request.post(`/api/admin/preview/${who.id}`);
			expect(started.status(), await started.text()).toBe(204);
			await open(page, shell.start);
			await expect(page.getByTestId('preview-banner')).toBeVisible();
			if (size === DESKTOP) {
				await expectSidebar(page, who, shell);
				await page.getByRole('button', { name: `${who.name}, ${who.role}`, exact: true }).click();
				await control(page, 'Leave the preview').click();
			} else {
				await expectPhoneShell(page, shell);
				await openMore(page);
				const leave = control(moreSheet(page), 'Leave the preview');
				if (!(await leave.isVisible())) await moreSheet(page).getByRole('button', { name: `${who.name}, ${who.role}`, exact: true }).click();
				await leave.click();
			}
			// The Admin again, in her own shell (wherever leaving lands her).
			await expect(page.getByTestId('preview-banner')).toHaveCount(0);
			await hydrated(page);
			const me = (await (await page.request.get('/api/me')).json()) as { user_id: string; preview_of: unknown };
			expect(me.user_id).toBe(world.people.admin.id);
			expect(me.preview_of).toBeNull();
			await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
			if (size === DESKTOP) {
				const admin = world.people.admin;
				await expect(page.getByRole('button', { name: `${admin.name}, ${admin.role}`, exact: true })).toBeVisible();
			} else {
				await expect(bottomBar(page)).toBeVisible();
			}
		});
	}
}

test("Home's count is the number of things that need you", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	const title = (await page.getByRole('heading', { level: 1 }).innerText()).trim();
	const n = /^Nothing/.test(title) ? 0 : Number(/^(\d+)/.exec(title)?.[1] ?? NaN);
	expect(n, title).toBeGreaterThan(0);
	await expect(mainNav(page).getByRole('link', { name: itemName('Home') })).toHaveAccessibleName(`Home, ${n}`);
});

for (const key of ['freelancer', 'artist'] as const) {
	test(`My work's count is the page's number of open items (${key})`, async ({ page }) => {
		const who = world.people[key];
		const shell = SHELLS[key] as Shell;
		await page.setViewportSize(DESKTOP);
		await signInAs(page, who.email);
		await open(page, shell.start);
		await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
		if (shell.current !== 'My work') await goTo(page, 'My work');
		await expect(page.getByRole('heading', { level: 1, name: 'My work' })).toBeVisible();
		// WorkList's own total: work items in every group, client fixes, drafts to check, own drafts.
		const n = await page
			.locator('[data-work-group] li.row, [data-work-fix], [data-testid="work-check"], [data-testid="work-draft"]')
			.count();
		expect(n).toBeGreaterThan(0);
		await expect(mainNav(page).getByRole('link', { name: itemName('My work') })).toHaveAccessibleName(`My work, ${n}`);
	});
}

test("Today's count is the page's called of target", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	const line = await page.getByTestId('today-progress').innerText();
	const [, called, target] = /(\d+) of (\d+) called/.exec(line) ?? [];
	expect(Number(called), line).toBe(world.sales.called_today.length);
	await expect(mainNav(page).getByRole('link', { name: itemName('Today') })).toHaveAccessibleName(
		new RegExp(`^Today\\b.*\\b${called}\\s*(?:/|of)\\s*${target}\\b`)
	);
});

test("the Inbox's count is its waiting threads, and a reply takes one off", async ({ page }) => {
	const waiting = world.sales.inbox_waiting;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	await goTo(page, 'Inbox');
	const rows = page.getByTestId('inbox-row');
	await expect(rows).toHaveCount(waiting.length);
	const inbox = mainNav(page).getByRole('link', { name: itemName('Inbox') });
	await expect(inbox).toHaveAccessibleName(`Inbox, ${waiting.length}`);

	await rows.filter({ hasText: waiting[0].name }).click();
	await page.getByTestId('wa-text').fill('Yes, sending it in a minute.');
	await page.getByTestId('wa-text').press('Enter');
	await expect(page.getByTestId('wa-thread')).toContainText('Yes, sending it in a minute.');
	await expect(rows).toHaveCount(waiting.length - 1);
	await expect(inbox).toHaveAccessibleName(`Inbox, ${waiting.length - 1}`);
});

test("Parked's count is its list's length, and bringing a lead back takes one off", async ({ page }) => {
	const parked = world.sales.parked;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.sales_lead.email);
	await open(page, '/sales/today');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	await goTo(page, 'Parked');
	const rows = page.getByTestId('parked-row');
	await expect(rows).toHaveCount(parked.length);
	const item = mainNav(page).getByRole('link', { name: itemName('Parked') });
	await expect(item).toHaveAccessibleName(`Parked, ${parked.length}`);

	await page.getByRole('checkbox', { name: `Select ${parked[0].name}` }).check();
	await page.getByTestId('parked-bring-back').click();
	await expect(rows).toHaveCount(parked.length - 1);
	await expect(item).toHaveAccessibleName(`Parked, ${parked.length - 1}`);
});
