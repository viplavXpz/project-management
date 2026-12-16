/**
 * The new shell (UI redesign spec Part 1; plan Tasks S1, S2, S3, S5): the definition of done of
 * Parts S, F and P, written before the shell exists (Task V1). Until then every test fails at
 * its first look for the sidebar (`html[data-shell]`, the fold button, the bottom bar).
 *
 * The expected menus are the spec's sidebar table and the plan's Task S1 tests, with ruling R11
 * (a staff Artist's Settings has You and Studio: Clients). The world is `POST /api/test/ux-world`;
 * after the first page of a test, every move between items goes through the sidebar (`goTo`).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { callingOn, fakeSoftphone } from './calls';
import {
	bottomBar,
	control,
	countName,
	findButton,
	findDialog,
	goTo,
	hydrated,
	itemName,
	mainNav,
	moreButton,
	moreSheet,
	openMore,
	openSettings,
	settingsItem,
	settingsNav,
	sidebar
} from './nav';
import { reachable } from './reach';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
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
const SALES = ['Today', 'Inbox', 'Leads', 'Companies'];
const SALES_TEAM = ['Team board', 'Numbers', 'Imports', 'Parked'];
// UX 5.6: "My calls" (the person's own selling) and "Sales team" (running the team).
const MAIN_HEADINGS = ['Studio', 'My calls', 'Sales team'];
// System before Sales (UX 3.2).
const SETTINGS_HEADINGS = ['You', 'Studio', 'System', 'Sales'];

interface Shell {
	/** The first page (the person's landing page) and the item open on it. */
	start: string;
	current: string;
	groups: Groups;
	brand: 'Xperienz' | 'Xperienz Sales';
	/** Settings: every group and item where rights pin them, else the headings shown. */
	settings?: Groups;
	settingsHeadings?: string[];
}

/** You: Notifications; Studio: Clients (a person whose only settings right is project.create). */
const STUDIO_SETTINGS: Groups = [
	['You', ['Notification settings']],
	['Studio', ['Client companies']]
];

const ADMIN: Shell = {
	start: '/',
	current: 'Home',
	groups: [
		['Studio', STUDIO],
		['My calls', SALES],
		['Sales team', SALES_TEAM]
	],
	brand: 'Xperienz',
	settingsHeadings: SETTINGS_HEADINGS
};

const SHELLS: Partial<Record<UxPersonKey, Shell>> = {
	admin: ADMIN,
	admin_takes_leads: ADMIN,
	// The Lead Artist's rights (adminAccess): project.create opens Clients; no users.manage,
	// roles.manage, settings.manage, audit.view or sales caps, so nothing else.
	lead_artist: { start: '/', current: 'Home', groups: [['', STUDIO]], brand: 'Xperienz', settings: STUDIO_SETTINGS },
	// Ruling R11: project.create opens Clients today, so Settings has You and Studio (Clients).
	artist: { start: '/', current: 'Home', groups: [['', STUDIO]], brand: 'Xperienz', settings: STUDIO_SETTINGS },
	freelancer: {
		start: '/my-work',
		current: 'My work',
		groups: [['', ['My work', 'Projects']]],
		brand: 'Xperienz',
		settings: [['', ['Notification settings']]]
	},
	sales_lead: {
		start: '/sales/today',
		current: 'Today',
		groups: [
			['My calls', SALES],
			['Sales team', SALES_TEAM]
		],
		brand: 'Xperienz Sales',
		settingsHeadings: ['You', 'System', 'Sales']
	},
	rep: {
		start: '/sales/today',
		current: 'Today',
		groups: [['', [...SALES, 'My numbers']]],
		brand: 'Xperienz Sales',
		settings: [['', ['Notification settings', 'Email and calendar']]]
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
		if (shown.includes(h)) {
			const head = scope.getByText(h, { exact: true }).first();
			// A menu longer than the window shows a heading only with its first item (scrollHintY):
			// its group is brought into view first (the setup block in the foot, Task F2, takes room).
			await head.evaluate((el) => el.nextElementSibling?.scrollIntoView({ block: 'nearest' }));
			await expect(head, `heading ${h}`).toBeVisible();
		}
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

/**
 * The groups of a menu: the headings shown (only with more than one group), in order, each with
 * its own items under it, before the next heading.
 */
async function expectGroups(scope: Locator, groups: Groups, all: string[], item: (label: string) => Locator) {
	const multi = groups.length > 1;
	await expectHeadings(scope, multi ? groups.map(([h]) => h) : [], all);
	if (!multi) return;
	for (const [g, [heading, labels]] of groups.entries()) {
		const head = scope.getByText(heading, { exact: true }).first();
		await expectBefore(head, item(labels[0]), `${labels[0]} under ${heading}`);
		const next = groups[g + 1];
		if (next) await expectBefore(item(labels[labels.length - 1]), scope.getByText(next[0], { exact: true }).first(), `${labels[labels.length - 1]} before ${next[0]}`);
	}
}

/** The element itself or an ancestor that is position: fixed or sticky (null when none). */
async function stuckBy(l: Locator): Promise<string | null> {
	return l.evaluate((el) => {
		for (let e: Element | null = el; e && e !== document.documentElement; e = e.parentElement) {
			const p = getComputedStyle(e).position;
			if (p === 'fixed' || p === 'sticky') return `${e.tagName.toLowerCase()} ${p}`;
		}
		return null;
	});
}

/** The element itself or an ancestor that is a live region (aria-live, or a role that implies it). */
async function liveAncestor(l: Locator): Promise<string | null> {
	return l.evaluate((el) => {
		for (let e: Element | null = el; e; e = e.parentElement) {
			const live = e.getAttribute('aria-live');
			const role = e.getAttribute('role') ?? '';
			if ((live && live !== 'off') || ['status', 'alert', 'log', 'marquee'].includes(role)) return e.outerHTML.slice(0, 160);
		}
		return null;
	});
}

/** Press Tab until `target` has the focus (at most `max` presses). */
async function tabTo(page: Page, target: Locator, max = 20) {
	for (let i = 0; i < max; i++) {
		if (await target.evaluate((el) => el === document.activeElement)) return;
		await page.keyboard.press('Tab');
	}
	await expect(target).toBeFocused();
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
	// A11Y-1: a real <nav>, its items real <a href> links; <main id="main"> kept.
	expect(await nav.evaluate((el) => el.tagName)).toBe('NAV');
	await expect(page.locator('main#main')).toHaveCount(1);
	const labels = labelsOf(shell.groups);
	const items = itemLinks(nav);
	await expect(items).toHaveCount(labels.length);
	for (const [i, label] of labels.entries()) {
		await expect(items.nth(i)).toHaveAccessibleName(itemName(label));
		await expect(items.nth(i)).toHaveAttribute('href', HREF[label]);
	}
	await expect(nav.getByRole('link')).toHaveCount(await nav.locator('a[href]').count());
	if (!opts.folded) await expectGroups(nav, shell.groups, MAIN_HEADINGS, (l) => nav.getByRole('link', { name: itemName(l) }).first());
	const open = nav.locator('[aria-current="page"]');
	await expect(open).toHaveCount(1);
	await expect(open).toHaveAccessibleName(itemName(current));
	await expect(accountButton(page, who)).toBeVisible();
	// The foot, in its order (ruling 8): one account row, the account button first, then the two
	// icon buttons beside it: Notifications, then Settings.
	await expectBefore(accountButton(page, who), notificationsItem(page), 'the account button before Notifications');
	await expectBefore(notificationsItem(page), settingsItem(page), 'Notifications before Settings');
	if (opts.folded) return;
	const side = sidebar(page);
	await expect(side.getByText(shell.brand, { exact: true }).first()).toBeVisible();
	if (shell.brand === 'Xperienz') await expect(side.getByText('Xperienz Sales', { exact: true })).toHaveCount(0);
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
	// UX 3.2: in Settings every group but the open page's folds; its heading opens it.
	const toggles = nav.getByTestId('settings-group-toggle');
	for (let i = 0; i < (await toggles.count()); i++) {
		if ((await toggles.nth(i).getAttribute('aria-expanded')) === 'false') await toggles.nth(i).click();
	}
	await expect(nav.getByRole('link', { name: 'Notification settings', exact: true })).toBeVisible();
	await expect(nav.locator('[aria-current="page"]')).toHaveCount(1);
	if (shell.settingsHeadings) {
		await expectHeadings(nav, shell.settingsHeadings, SETTINGS_HEADINGS);
		for (const [i, h] of shell.settingsHeadings.slice(1).entries()) {
			await expectBefore(nav.getByText(shell.settingsHeadings[i], { exact: true }).first(), nav.getByText(h, { exact: true }).first(), `${shell.settingsHeadings[i]} before ${h}`);
		}
	}
	if (shell.settings) {
		const labels = labelsOf(shell.settings);
		await expect(links).toHaveCount(labels.length + 1);
		for (const [i, label] of labels.entries()) await expect(links.nth(i + 1)).toHaveAccessibleName(label);
		await expectGroups(nav, shell.settings, SETTINGS_HEADINGS, (l) => nav.getByRole('link', { name: l, exact: true }));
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
	// A11Y-3: the bottom bar is a <nav>.
	expect(await bar.evaluate((el) => el.tagName)).toBe('NAV');
	const labels = labelsOf(shell.groups);
	// The person's first three items (fewer when they have fewer), then More.
	const shown = labels.slice(0, Math.min(3, labels.length));
	// UX 5.6: someone who takes leads always has Today on the bar, in the third place when the studio's items come first.
	if (shown.length === 3 && labels.includes('Today') && !shown.includes('Today')) shown[2] = 'Today';
	const inBar = itemLinks(bar);
	await expect(inBar).toHaveCount(shown.length);
	for (const [i, label] of shown.entries()) await expect(inBar.nth(i)).toHaveAccessibleName(itemName(label));
	await expect(moreButton(page)).toBeVisible();
	await openMore(page);
	const sheet = moreSheet(page);
	// The sheet starts with what the bar does NOT show (ruling R28): the bar's three are not repeated.
	const rest = labels.filter((l) => !shown.includes(l));
	for (const label of shown) await expect(sheet.getByRole('link', { name: itemName(label) }), `${label} is on the bar, not in More`).toHaveCount(0);
	for (const label of rest) await expect(sheet.getByRole('link', { name: itemName(label) }), label).toBeVisible();
	const sheetGroups = shell.groups
		.map(([h, ls]): [string, string[]] => [h, ls.filter((l) => rest.includes(l))])
		.filter(([, ls]) => ls.length > 0);
	await expectGroups(sheet, sheetGroups, MAIN_HEADINGS, (l) => sheet.getByRole('link', { name: itemName(l) }).first());
	await expect(sheet.getByRole('link', { name: /^Settings\b/ })).toBeVisible();
	await expect(control(sheet, 'Help')).toBeVisible();
	await expect(control(sheet, 'Sign out')).toBeVisible();
	// Ruling R8: a sheet marks the page; nothing behind it can be pressed.
	await expect(page.locator('html')).toHaveAttribute('data-dialog-open', /.*/);
	expect(await reachable(moreButton(page)), 'the bar behind the sheet').toBe(false);
	// A11Y-3: a real dialog: Tab stays inside it; Escape closes it and gives the focus back to More.
	for (let i = 0; i < 25; i++) {
		await page.keyboard.press('Tab');
		expect(await sheet.evaluate((el) => el.contains(document.activeElement)), `Tab ${i + 1} stays in More`).toBe(true);
	}
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(moreButton(page)).toBeVisible();
	await expect(moreButton(page)).toBeFocused();
	await expect(page.locator('html')).not.toHaveAttribute('data-dialog-open', /.*/);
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
	// Folded: icons only, every item keeps its name (a count stays in it, with words: R23).
	await expectSidebar(page, rep, shell, { folded: true });
	const inbox = mainNav(page).getByRole('link', { name: itemName('Inbox') });
	await expect(inbox).toHaveAccessibleName(countName('Inbox', world.sales.inbox_waiting.length));
	await expect.poll(() => page.evaluate(() => localStorage.getItem('xp.sidebar.folded'))).toBe('true');
	// A11Y-2: the names are not carried by a title alone: without any title they stay.
	await mainNav(page).evaluate((nav) => nav.querySelectorAll('[title]').forEach((e) => e.removeAttribute('title')));
	await expectSidebar(page, rep, shell, { folded: true });
	await expect(inbox).toHaveAccessibleName(countName('Inbox', world.sales.inbox_waiting.length));
	// A11Y-2: the name shows on keyboard focus too (a role=tooltip first; else any element with the
	// name that becomes visible on focus). Tab from a known start: the skip link, the first stop.
	const shownName = page.getByText(/^Inbox\b/).filter({ visible: true });
	const tooltip = page.getByRole('tooltip').filter({ hasText: 'Inbox' }).filter({ visible: true });
	const shownBefore = await shownName.count();
	await page.getByRole('link', { name: 'Skip to content', exact: true }).focus();
	await tabTo(page, inbox, 40);
	await expect
		.poll(async () => (await tooltip.count()) > 0 || (await shownName.count()) > shownBefore, { message: 'the name shows on focus' })
		.toBe(true);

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
	// Nothing under the top bar draws the menu's counts, so they are never asked for there.
	const asked: string[] = [];
	page.on('request', (r) => {
		if (r.url().includes('/api/me/nav-counts')) asked.push(r.url());
	});
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, `/projects/${room.project_id}/versions/${room.version_id}`);
		await expect(page.locator('html')).toHaveAttribute('data-shell', 'top');
		await expect(page.getByTestId('top-bar')).toBeVisible();
		await expect(mainNav(page)).toHaveCount(0);
		await expect(bottomBar(page)).toHaveCount(0);
	}
	expect(asked, 'no counts asked for in the review room').toEqual([]);

	const client = await browser.newContext({ baseURL: WEB });
	await localOnly(client);
	const riya = await client.newPage();
	riya.on('request', (r) => {
		if (r.url().includes('/api/me/nav-counts')) asked.push(r.url());
	});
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
	expect(asked, 'no counts asked for by a client').toEqual([]);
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

	await goTo(page, 'Leads');
	await stillOn('Leads');
	await openSettings(page);
	await stillOn('Settings');
	await settingsNav(page).getByRole('link', { name: 'Back to app' }).click();
	await page.waitForURL((u) => u.pathname === '/sales/people');
	await stillOn('Back to app');

	await findButton(page).click();
	const find = findDialog(page);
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
	// On a phone the lead's own bar (Call · Log outcome · …) stands where the app's menu does: Back
	// leads out of the lead, to the menu and its More.
	await expect(page.getByTestId('lead-bar')).toBeVisible();
	await expect(bottomBar(page)).toHaveCount(0);
	await page.getByTestId('back-link').click();
	await hydrated(page);
	await expect(bottomBar(page)).toBeVisible();
	await stillOn('Back from a lead on a phone');
	await openMore(page);
	await page.keyboard.press('Escape');
	await expect(moreSheet(page)).toHaveCount(0);
	await stillOn('More opened and closed');
});

test('axe: Home with the sidebar open and folded, and on a phone, has no violations (the Find button is named by its word)', async ({ page }) => {
	const admin = world.people.admin;
	await signInAs(page, admin.email);
	for (const [size, fold] of [
		[DESKTOP, false],
		[DESKTOP, true],
		[PHONE, false]
	] as const) {
		await page.setViewportSize(size);
		await open(page, '/');
		await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
		if (fold) await page.getByRole('button', { name: 'Fold the sidebar' }).click();
		// label-content-name-mismatch is off by default in axe (experimental): switched on here.
		const r = await new AxeBuilder({ page })
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.options({ rules: { 'label-content-name-mismatch': { enabled: true } } })
			.analyze();
		expect(r.violations, `Home at ${size.width}${fold ? ', folded' : ''}`).toEqual([]);
		if (fold) await page.getByRole('button', { name: 'Open the sidebar' }).click();
	}
	// The Find button: its visible word is its name, its shortcut is given as one.
	await page.setViewportSize(DESKTOP);
	await open(page, '/');
	const find = sidebar(page).getByRole('button', { name: 'Find', exact: true });
	await expect(find).toBeVisible();
	await expect(find).toHaveAttribute('aria-keyshortcuts', 'Control+K');
	await expect(find).toContainText('Ctrl K');
});

test('A11Y-1: the skip link is the first tab stop, the menu is a nav of real links, main#main is kept', async ({ page }) => {
	const admin = world.people.admin;
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await signInAs(page, admin.email);
		await open(page, '/');
		await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
		await page.keyboard.press('Tab');
		const skip = page.getByRole('link', { name: 'Skip to content', exact: true });
		await expect(skip).toBeFocused();
		await expect(skip).toHaveAttribute('href', '#main');
		await expect(page.locator('main#main')).toHaveCount(1);
		if (size === DESKTOP) await expectSidebar(page, admin, ADMIN);
		else await expect(page.locator('nav[data-bottom-bar]')).toBeVisible();
	}
});

test('A11Y-3: at a short window the top strip, the bottom bar and the Save bar do not stick', async ({ page }) => {
	await signInAs(page, world.people.sales_lead.email);
	// A phone held upright: the top strip (with the Find magnifier) and the bar stick.
	await page.setViewportSize(PHONE);
	await open(page, '/sales/today');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	await expect(findButton(page)).toBeVisible();
	expect(await stuckBy(findButton(page)), 'the top strip at 390x844').not.toBeNull();
	expect(await stuckBy(bottomBar(page)), 'the bottom bar at 390x844').not.toBeNull();
	// On its side (or at 400 % zoom), under 480 px high: nothing sticks, as the ActionBar rule.
	await page.setViewportSize({ width: 390, height: 420 });
	expect(await stuckBy(findButton(page)), 'the top strip at 390x420').toBeNull();
	expect(await stuckBy(bottomBar(page)), 'the bottom bar at 390x420').toBeNull();
	// A short laptop window: the settings Save bar does not stick either.
	await page.setViewportSize({ width: 1366, height: 440 });
	await goTo(page, 'The day', { area: 'Settings' });
	const save = page.getByRole('button', { name: /^Save\b/ }).first();
	await expect(save).toBeAttached();
	expect(await stuckBy(save), 'the Save bar at 1366x440').toBeNull();
});

test('A11Y-4: the call state in the foot announces changes, never the ticking time', async ({ page, request }) => {
	const rep = world.people.rep;
	const lead = world.sales.called_today[0];
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, `/sales/people/${lead.id}`);
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	await expect(page.getByTestId('call-card')).toBeVisible();
	// Exotel rings our own leg: the phone answers it by itself, and the call is on.
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	const side = sidebar(page);
	const timer = side.getByText(/On a call \d{1,2}:\d{2}/).or(control(side, /^On a call \d{1,2}:\d{2}/)).first();
	await expect(timer).toBeVisible();
	expect(await liveAncestor(timer), 'the ticking timer sits outside any live region').toBeNull();
	// The change itself is announced once, without the time.
	const announced = page.locator('[aria-live]:not([aria-live="off"]), [role="status"], [role="alert"]').filter({ hasText: /On a call/ });
	await expect(announced.first()).toBeAttached();
	await expect(announced.first()).not.toHaveText(/\d{1,2}:\d{2}/);
});

test('A11Y-6: Ctrl K opens Find from the page, never from a text field; the count of results is announced', async ({ page }) => {
	const rep = world.people.rep;
	const name = world.sales.inbox_waiting[0].name;
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, '/sales/today');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	// The visible Find button stays in the sidebar.
	await expect(sidebar(page).getByRole('button', { name: /^Find\b/ })).toBeVisible();
	await goTo(page, 'Leads');

	// From the page: Ctrl K opens Find; Escape closes it.
	await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
	await page.keyboard.press('Control+k');
	await expect(findDialog(page)).toBeVisible();
	// Two letters: the number of results is announced.
	await page.keyboard.type(name.slice(0, 2));
	const live = '[role="status"], [aria-live]:not([aria-live="off"])';
	const announced = findDialog(page).locator(live).or(page.locator(live).filter({ hasText: /result/i }));
	await expect(announced.filter({ hasText: /\d/ }).first()).toBeAttached();
	await page.keyboard.press('Escape');
	await expect(findDialog(page)).toHaveCount(0);

	// With the caret in People's search box, Ctrl K is the field's, not Find's.
	const search = page.getByTestId('people-search');
	await search.click();
	await page.keyboard.press('Control+k');
	await page.waitForTimeout(500);
	await expect(findDialog(page)).toHaveCount(0);
	await expect(search).toBeFocused();

	// On a phone the magnifier stays in the top strip.
	await page.setViewportSize(PHONE);
	await expect(findButton(page)).toBeVisible();
	expect(await bottomBar(page).evaluate((bar, find) => bar.contains(find), await findButton(page).elementHandle())).toBe(false);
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
				// "Leave the preview" sits in More, or behind the account button there.
				const leave = control(moreSheet(page), 'Leave the preview');
				const account = moreSheet(page).getByRole('button', { name: `${who.name}, ${who.role}`, exact: true });
				await expect(leave.or(account).first()).toBeVisible();
				if ((await leave.count()) === 0) await account.click();
				await expect(leave).toBeVisible();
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
	await expect(mainNav(page).getByRole('link', { name: itemName('Home') })).toHaveAccessibleName(countName('Home', n));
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
		await expect(mainNav(page).getByRole('link', { name: itemName('My work') })).toHaveAccessibleName(countName('My work', n));
	});
}

test("Today's count is the page's called of target", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	await expect(page.locator('html')).toHaveAttribute('data-shell', 'sidebar');
	const line = await page.getByTestId('today-progress').innerText();
	// UX 8.5: "Goal: 50 calls · 3 called".
	const [, target, called] = /Goal: (\d+) calls? · (\d+) called/.exec(line) ?? [];
	expect(Number(called), line).toBe(world.sales.called_today.length);
	// Ruling 9: the menu carries no progress; Today's row is just "Today" (a number only for follow-ups due).
	await expect(mainNav(page).getByRole('link', { name: itemName('Today') })).not.toHaveAccessibleName(/ of \d+ called|\d+\/\d+/);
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
	await expect(inbox).toHaveAccessibleName(countName('Inbox', waiting.length));

	await rows.filter({ hasText: waiting[0].name }).click();
	await page.getByTestId('wa-text').fill('Yes, sending it in a minute.');
	await page.getByTestId('wa-text').press('Enter');
	await expect(page.getByTestId('wa-thread')).toContainText('Yes, sending it in a minute.');
	await expect(rows).toHaveCount(waiting.length - 1);
	await expect(inbox).toHaveAccessibleName(countName('Inbox', waiting.length - 1));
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
	await expect(item).toHaveAccessibleName(countName('Parked', parked.length));

	await page.getByRole('checkbox', { name: `Select ${parked[0].name}` }).check();
	await page.getByTestId('parked-bring-back').click();
	await expect(rows).toHaveCount(parked.length - 1);
	await expect(item).toHaveAccessibleName(countName('Parked', parked.length - 1));
});

// ---- S-fix2: the shell items found in Part S's screenshots ----

type Span = { top: number; bottom: number };
const menuOf = (page: Page) => page.getByTestId('sidebar-menu');

/** The menu's visible part and each item's place against it. */
async function menuView(page: Page) {
	return menuOf(page).evaluate((nav) => {
		const r = nav.getBoundingClientRect();
		const view = { top: r.top, bottom: r.top + nav.clientHeight };
		const items = [...nav.querySelectorAll('a[data-nav-item]')].map((a) => {
			const b = a.getBoundingClientRect();
			return { name: a.getAttribute('aria-label') ?? '', top: b.top, bottom: b.bottom, marked: a.hasAttribute('data-marked') };
		});
		return { view, items, scroll: nav.scrollHeight - nav.clientHeight };
	});
}
const inView = (b: Span, v: Span) => b.top >= v.top - 1 && b.bottom <= v.bottom + 1;

test("#5: at 1366x768 the Admin's whole main menu fits with the setup block hidden; with it, the fade; the Settings menu says there is more, points at a count below, keeps the open item in view and never shows a heading alone", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	// The foot as S-fix2 measured it: the setup block (Task F2; the Admin has 5 of 8 open) hidden
	// by the person. With it drawn, the menu says there is more (below).
	const admin = world.people.admin;
	await open(page, '/');
	await page.evaluate((id) => localStorage.setItem('xp.setup.hidden', JSON.stringify([id])), admin.id);
	await open(page, '/');
	await expect(page.getByTestId('setup-block')).toHaveCount(0);
	const main = await menuView(page);
	expect(main.scroll, 'the main menu needs no scrolling').toBeLessThanOrEqual(0);
	for (const i of main.items) expect(inView(i, main.view), `${i.name} is in full view`).toBe(true);
	await expect(menuOf(page)).not.toHaveAttribute('data-more-bottom');
	await page.evaluate(() => localStorage.removeItem('xp.setup.hidden'));
	await open(page, '/');
	await expect(page.getByTestId('setup-block')).toBeVisible();
	const withBlock = await menuView(page);
	expect(withBlock.scroll, 'at most the block\'s own row more').toBeLessThanOrEqual(36);
	if (withBlock.scroll > 0) await expect(menuOf(page)).toHaveAttribute('data-more-bottom', '');

	// Settings (UX 3.2): every group but the open page's folds, so the menu fits the window with no
	// fade; a folded group that holds a number (Health's problem, in System) says so on its heading.
	await open(page, '/settings/notifications');
	const menu = menuOf(page);
	await expect(menu).not.toHaveAttribute('data-more-bottom');
	const s = await menuView(page);
	expect(s.scroll, 'the folded Settings menu fits').toBeLessThanOrEqual(0);
	const system = settingsNav(page).getByTestId('settings-group-toggle').filter({ hasText: 'System' });
	await expect(system).toHaveAttribute('aria-expanded', 'false');
	await expect(system).toHaveAccessibleName(/^System ?, something waits inside$/);

	// Scrolled through: wherever the cut falls, a shown heading has its first item in full view.
	for (let top = 0; top <= s.scroll; top += 6) {
		const alone = await menu.evaluate((nav, t) => {
			nav.scrollTop = t;
			nav.dispatchEvent(new Event('scroll'));
			const r = nav.getBoundingClientRect();
			const bottom = r.top + nav.clientHeight;
			for (const h of nav.querySelectorAll<HTMLElement>('[data-keep-with-next]')) {
				const hb = h.getBoundingClientRect();
				const first = h.nextElementSibling?.querySelector('li')?.getBoundingClientRect();
				const shows = getComputedStyle(h).visibility !== 'hidden' && hb.bottom > r.top && hb.top < bottom;
				if (shows && first && first.bottom > bottom + 1) return h.textContent;
			}
			return null;
		}, top);
		expect(alone, `scrolled to ${top}: a heading shown without its first item`).toBeNull();
	}
	// Opened, the group shows Health with its mark, and the mark on the heading goes.
	await system.click();
	await expect(system).toHaveAttribute('aria-expanded', 'true');
	await expect(system).toHaveAccessibleName('System');
	const opened = await menuView(page);
	expect(opened.items.find((i) => i.name.startsWith('Health'))?.marked, 'Health carries a mark').toBe(true);

	// An open item past the fold (Audit) is scrolled into view on load.
	await open(page, '/settings/audit');
	const a = await menuView(page);
	const audit = a.items.find((i) => i.name === 'Audit');
	expect(audit && inView(audit, a.view), 'the open item, Audit, is in view').toBe(true);
	// And clear of the fade at the cut edge (36 px deep).
	expect(audit!.bottom, 'Audit is clear of the fade below').toBeLessThanOrEqual(a.view.bottom - 36);
	expect(await page.evaluate(() => window.scrollY), 'the page itself did not move').toBe(0);
});

test('#6, A, B, #7: in Settings Health carries the problems mark, the foot Settings is the current place, the two Notifications are told apart, and the way back is the menu', async ({ page, request }) => {
	const admin = world.people.admin;
	const seeded = await request.post(`${API}/api/test/notify/notice`, { data: { email: admin.email, title: 'A notice for the bell' } });
	expect(seeded.ok(), await seeded.text()).toBeTruthy();
	await page.setViewportSize(DESKTOP);
	await signInAs(page, admin.email);
	// The foot's Settings (the one link named "Settings…": the menu's are its pages), seen from
	// outside Settings: inside Settings the foot is the account row and the bell only (ruling 8).
	await open(page, '/');
	await expect(settingsItem(page)).toHaveAttribute('aria-label', /^Settings, \d+ problems?$/);
	const footName = (await settingsItem(page).getAttribute('aria-label')) ?? '';
	const n = /^Settings, (\d+) problems?$/.exec(footName)?.[1];
	expect(n, `the foot's Settings carries the problems (${footName})`).toBeTruthy();
	await open(page, '/settings/notifications');
	const nav = settingsNav(page);
	// #6: Health, the same number (its System group opened first: UX 3.2 folds it).
	const system = nav.getByTestId('settings-group-toggle').filter({ hasText: 'System' });
	if ((await system.getAttribute('aria-expanded')) === 'false') await system.click();
	await expect(nav.getByRole('link', { name: /^Health\b/ })).toHaveAccessibleName(`Health, ${n} ${n === '1' ? 'problem' : 'problems'}`);
	// A: inside Settings the foot has no Settings button (the person is there); the page item is the
	// one "page" in the whole document.
	await expect(sidebar(page).getByTestId('foot-settings')).toHaveCount(0);
	await expect(page.locator('[aria-current="page"]')).toHaveCount(1);
	await expect(nav.locator('[aria-current="page"]')).toHaveCount(1);
	await expect(nav.locator('[aria-current="page"]')).toHaveAccessibleName('Notification settings');
	// B (ruling 7): the menu's page is "Notification settings", in the list named by its "You"
	// heading; the foot's bell stays "Notifications" with its unread count.
	await expect(nav.getByRole('list', { name: 'You', exact: true }).getByRole('link', { name: 'Notification settings', exact: true })).toBeVisible();
	await expect(sidebar(page).getByRole('button', { name: /^Notifications, \d+ unread$/ })).toBeVisible();
	// #7: no page-level "Back to Home" inside Settings; "Back to app" leads the menu.
	await expect(page.getByTestId('back-link')).toHaveCount(0);
	await expect(nav.getByRole('link').first()).toHaveAccessibleName('Back to app');
	// Outside Settings the foot's Settings is not current.
	await nav.getByRole('link', { name: 'Back to app' }).click();
	await page.waitForURL((u) => !u.pathname.startsWith('/settings'));
	await hydrated(page);
	await expect(settingsItem(page)).not.toHaveAttribute('aria-current');

	// The phone: More in Settings starts with Close and "Back to app"; Settings current there too.
	await page.setViewportSize(PHONE);
	await open(page, '/settings/notifications');
	await expect(page.getByTestId('back-link')).toHaveCount(0);
	await openMore(page);
	const sheet = moreSheet(page);
	const controls = sheet.locator('a[href], button');
	await expect(controls.nth(0)).toHaveAccessibleName('Close');
	await expect(controls.nth(1)).toHaveAccessibleName('Back to app');
	await expect(sheet.getByRole('link', { name: /^Health\b/ })).toHaveAccessibleName(`Health, ${n} ${n === '1' ? 'problem' : 'problems'}`);
	await expect(sheet.getByRole('link', { name: /^Settings\b/ })).toHaveAttribute('aria-current', 'true');
	await controls.nth(1).click();
	await page.waitForURL((u) => !u.pathname.startsWith('/settings'));
});

test('C: the More sheet has a Close at its top right, at least 44 px, that closes it and gives the focus back to More', async ({ page }) => {
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	await openMore(page);
	const sheet = moreSheet(page);
	const close = sheet.getByRole('button', { name: 'Close', exact: true });
	await expect(close).toHaveCount(1);
	// It is the first control: the sheet opens with the focus on it.
	await expect(close).toBeFocused();
	// Bits animates the sheet in (a scale): measure once two reads agree (it has settled).
	let c = (await close.boundingBox())!;
	await expect
		.poll(async () => {
			const next = (await close.boundingBox())!;
			const same = next.x === c.x && next.y === c.y && next.width === c.width && next.height === c.height;
			c = next;
			return same;
		})
		.toBe(true);
	const d = (await sheet.boundingBox())!;
	expect(c.width, 'Close is at least 44 px wide').toBeGreaterThanOrEqual(44 - 0.01);
	expect(c.height, 'Close is at least 44 px high').toBeGreaterThanOrEqual(44 - 0.01);
	expect(d.x + d.width - (c.x + c.width), 'at the right').toBeLessThanOrEqual(24);
	expect(c.y - d.y, 'at the top').toBeLessThanOrEqual(24);
	expect(await reachable(close), 'Close can be pressed').toBe(true);
	await close.click();
	await expect(sheet).toHaveCount(0);
	await expect(moreButton(page)).toBeFocused();
});

test("#9, #13: the bar's count chips stand beside their icons, not on them; More shows a dot and says which counts are inside", async ({ page }) => {
	await page.setViewportSize(PHONE);
	// The rep: Inbox 2 on the bar (ruling 9: Today's "called of target" is progress, not a mark, so
	// Today has no chip); nothing with a count inside More.
	await signInAs(page, world.people.rep.email);
	await open(page, '/sales/today');
	const bar = bottomBar(page);
	await expect(bar.locator('[data-chip]')).toHaveCount(1);
	await expect(bar.getByRole('link', { name: /^Inbox, 2\b/ }).locator('[data-chip]')).toHaveCount(1);
	await expect(bar.getByRole('link', { name: /^Today\b/ }).locator('[data-chip]')).toHaveCount(0);
	const overlaps = await bar.evaluate((nav) => {
		const hit = (a: DOMRect, b: DOMRect) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
		const tabs = [...nav.querySelectorAll('.tab')];
		const out: string[] = [];
		for (const [i, tab] of tabs.entries()) {
			const chip = tab.querySelector('[data-chip]');
			if (!chip) continue;
			const c = chip.getBoundingClientRect();
			for (const [j, other] of tabs.entries()) {
				for (const part of other.querySelectorAll('svg, .word')) {
					if (hit(c, part.getBoundingClientRect())) out.push(`tab ${i + 1}'s chip on tab ${j + 1}'s ${part.tagName}`);
				}
			}
			const b = nav.getBoundingClientRect();
			if (c.top < b.top - 1 || c.right > b.right + 1) out.push(`tab ${i + 1}'s chip leaves the bar`);
		}
		return out;
	});
	expect(overlaps).toEqual([]);
	await expect(moreButton(page)).toHaveAccessibleName('More');
	await expect(page.getByTestId('more-dot')).toHaveCount(0);

	// The staff Artist: My work (a count) lives in More.
	await signInAs(page, world.people.artist.email);
	await open(page, '/');
	await expect(moreButton(page)).toHaveAccessibleName(/^More, My work \d+ open$/);
	await expect(page.getByTestId('more-dot')).toBeVisible();
});

test('#11: on a phone, open More starts below the preview banner, which stays in view', async ({ page }) => {
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.admin.email);
	const started = await page.request.post(`/api/admin/preview/${world.people.rep.id}`);
	expect(started.status(), await started.text()).toBe(204);
	await open(page, '/sales/today');
	const banner = page.getByTestId('preview-banner');
	await expect(banner).toBeVisible();
	await openMore(page);
	await page.waitForTimeout(300);
	const b = (await banner.boundingBox())!;
	const s = (await moreSheet(page).boundingBox())!;
	expect(b.y, 'the banner stays at the top').toBeLessThanOrEqual(1);
	expect(s.y, 'the sheet starts below the banner').toBeGreaterThanOrEqual(b.y + b.height - 1);
	const covered = await banner.evaluate((el) => {
		const r = el.getBoundingClientRect();
		const overlay = document.querySelector('.ui-overlay.more-sheet');
		return overlay ? overlay.getBoundingClientRect().top < r.bottom - 1 : false;
	});
	expect(covered, 'the dimmed page starts below the banner too').toBe(false);
	await expect(moreSheet(page).getByRole('button', { name: 'Leave the preview' })).toBeVisible();
	await page.request.post('/api/admin/preview/exit');
});
