/**
 * The sidebar's facts the shell tests (web/tests/e2e/shell.spec.ts) rely on, checked on the HTML
 * the components render on the server (`svelte/server`): roles, names, addresses and order.
 * What only a browser shows (the tooltip on focus, the fold keeping focus, the bar hiding) is the
 * browser suite's.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: false, dev: false, building: false, version: 't' }));
// The shell's dialogs hold the unsaved-changes guard (review 15 Dec, 1.1), which listens to SvelteKit's
// navigation; the server render never navigates.
vi.mock('$app/navigation', () => ({ afterNavigate: () => {}, beforeNavigate: () => {}, goto: async () => {} }));
import { createRawSnippet } from 'svelte';
import { render } from 'svelte/server';
import { assistant } from '$lib/assistant/instance';
import { phone, resetPhone } from '$lib/sales/calls/phone.svelte';
import { NAV_ICONS } from '$lib/ui/icons';
import { all, before, byRole, hasClass, name, parse, shown, text, type El } from '$lib/test-support/html';
import BottomBar from './BottomBar.svelte';
import MoreBody from './MoreBody.svelte';
import Sidebar from './Sidebar.svelte';
import TopStrip from './TopStrip.svelte';
import { barItems, mainGroups, settingsGroups } from './items';

const SALES_ALL = [
	'sales.use', 'sales.see_all', 'sales.assign', 'sales.import', 'sales.settings', 'sales.numbers',
	'sales.recordings_all', 'sales.calling_admin'
];
const ADMIN_CAPS = [
	'project.view', 'project.create', 'project.edit', 'project.archive', 'milestone.edit',
	'milestone.view_internal_work', 'task.edit', 'task.assign', 'plan.send', 'date_change.request',
	'client_decision.record', 'delay_flag.view', 'studio_note.post', 'work.status_own',
	'schedule.view_all', 'schedule.edit', 'version.view_internal', 'version.view_shared',
	'version.upload', 'version.share', 'comment.create', 'comment.assign', 'comment.resolve_own',
	'comment.resolve_any', 'round.mark_not_counted', 'extra_round.decide', 'watermark.manage',
	'files.view_internal', 'brief.upload', 'final.upload', 'final.download',
	'people.view_artist_names', 'people.view_client_contacts', 'client.invite', 'users.manage',
	'roles.manage', 'settings.manage', 'audit.view', 'preview_as.use', 'notify.digest',
	'alerts.receive', 'history.export', ...SALES_ALL, 'assistant.use'
];
const admin = { side: 'studio', studio_caps: ADMIN_CAPS, sales_caps: SALES_ALL };

const MAIN: [string, string, string][] = [
	['Studio', 'Home', '/'],
	['Studio', 'Projects', '/projects'],
	['Studio', 'Schedule', '/schedule'],
	['Studio', 'My work', '/my-work'],
	['My calls', 'Today', '/sales/today'],
	['My calls', 'Inbox', '/sales/inbox'],
	['My calls', 'Leads', '/sales/people'],
	['My calls', 'Companies', '/sales/companies'],
	['Sales team', 'Team board', '/sales/team'],
	['Sales team', 'Numbers', '/sales/numbers'],
	['Sales team', 'Sent emails', '/sales/emails'],
	['Sales team', 'Imports', '/sales/imports'],
	['Sales team', 'Parked', '/sales/parked']
];
const COUNTS = { home: 5, my_work: 2, inbox: 2, parked: 1, today: { called: 18, target: 50, due: 0 } };
/** The names the counts give their items (R23: "{label}, {n}" and a word). */
const NAMED: Record<string, string> = {
	Home: 'Home, 5 need you',
	'My work': 'My work, 2 open',
	Inbox: 'Inbox, 2 waiting',
	Parked: 'Parked, 1 waiting'
};

const setup = createRawSnippet(() => ({ render: () => '<a href="/settings/setup" data-testid="setup-block">Setup: 3 of 7</a>' }));
const ACCOUNT = [
	{ label: 'Help', href: '/help' },
	{ label: 'Sign out', onselect: () => {} }
];

function sidebar(opts: { folded?: boolean; mode?: 'main' | 'settings'; path?: string; calling?: boolean; ask?: boolean } = {}): El {
	resetPhone();
	if (opts.calling) phone.set({ calling: true, dock: 'ready' });
	assistant.available = opts.ask ?? false;
	const settings = opts.mode === 'settings';
	const path = opts.path ?? (settings ? '/settings/people' : '/');
	const { body } = render(Sidebar, {
		props: {
			groups: settings ? settingsGroups(admin, path) : mainGroups(admin, path, false),
			mode: opts.mode ?? 'main',
			brand: 'Xperienz',
			person: 'Asha Rao',
			role: 'Admin',
			account: ACCOUNT,
			folded: opts.folded ?? false,
			onfold: () => {},
			backHref: '/sales/people',
			counts: COUNTS,
			settingsHref: '/settings',
			problems: 2,
			setup
		}
	});
	return parse(body);
}

// What a test sets on the tab's phone and helper does not reach the next one.
afterEach(() => {
	resetPhone();
	assistant.available = false;
});

const linksIn = (nav: El) => all(nav, (e) => e.tag === 'a' && 'href' in e.attrs);

describe('the sidebar (the Admin)', () => {
	for (const folded of [false, true]) {
		const how = folded ? 'folded' : 'open';

		it(`${how}: one nav named Main, every item a link with its name, address and count`, () => {
			const doc = sidebar({ folded });
			const navs = byRole(doc, 'navigation');
			expect(navs.map((n) => name(n, doc))).toEqual(['Main']);
			const links = linksIn(navs[0]);
			expect(links.map((l) => l.attrs.href)).toEqual(MAIN.map(([, , href]) => href));
			expect(links.map((l) => name(l, doc))).toEqual(MAIN.map(([, label]) => NAMED[label] ?? label));
			// The names never hang on a title alone.
			expect(links.every((l) => l.attrs.title === undefined)).toBe(true);
		});

		it(`${how}: exactly one item is the open page`, () => {
			const doc = sidebar({ folded, path: '/sales/inbox/abc' });
			const open = all(byRole(doc, 'navigation')[0], (e) => e.attrs['aria-current'] === 'page');
			expect(open.map((e) => name(e, doc))).toEqual(['Inbox, 2 waiting']);
		});

		it(`${how}: the fold button says what it does`, () => {
			const doc = sidebar({ folded });
			expect(byRole(doc, 'button', folded ? 'Open the sidebar' : 'Fold the sidebar')).toHaveLength(1);
			expect(byRole(doc, 'button', folded ? 'Fold the sidebar' : 'Open the sidebar')).toHaveLength(0);
		});

		it(`${how}: the foot in its order: setup, phone, Ask, then one row: the account, Notifications, Settings`, () => {
			const doc = sidebar({ folded, calling: true, ask: true });
			const setupBlock = all(doc, (e) => e.attrs['data-testid'] === 'setup-block')[0];
			const ph = byRole(doc, 'button', /^Phone ready\b/)[0];
			const ask = byRole(doc, 'button', 'Ask')[0];
			const bell = byRole(doc, 'button', /^Notifications\b/)[0];
			const settings = byRole(doc, 'link', /^Settings\b/)[0];
			const account = byRole(doc, 'button', 'Asha Rao, Admin')[0];
			for (const [what, el] of Object.entries({ setupBlock, ph, ask, bell, settings, account })) expect(el, what).toBeDefined();
			expect(before(doc, setupBlock, ph)).toBe(true);
			expect(before(doc, ph, ask)).toBe(true);
			expect(before(doc, ask, account)).toBe(true);
			expect(before(doc, account, bell)).toBe(true);
			expect(before(doc, bell, settings)).toBe(true);
			// Ruling 8: one account row; Notifications and Settings are icon buttons, no longer rows.
			expect(all(doc, (e) => hasClass(e, 'ui-navrow') && /^Notifications|^Settings/.test(name(e, doc)))).toHaveLength(0);
			// The foot is not part of the menu's nav.
			const nav = byRole(doc, 'navigation')[0];
			expect(linksIn(nav).some((l) => l.attrs.href === '/settings')).toBe(false);
			// The Admin's problems mark is in Settings' name.
			expect(name(settings, doc)).toBe('Settings, 2 problems');
			expect(settings.attrs.href).toBe('/settings');
		});

		it(`${how}: no phone without calling, no Ask without the helper`, () => {
			const doc = sidebar({ folded });
			expect(byRole(doc, 'button', /^(Phone|On a call)/)).toHaveLength(0);
			expect(byRole(doc, 'button', 'Ask')).toHaveLength(0);
			expect(byRole(doc, 'button', /^Notifications\b/)).toHaveLength(1);
		});

		it(`${how}: Find is a button named Find`, () => {
			const doc = sidebar({ folded });
			const find = byRole(doc, 'button', /^Find\b/);
			expect(find).toHaveLength(1);
			expect(find[0].attrs['aria-keyshortcuts']).toBe('Control+K');
		});

		it(`${how}: Settings mode: the foot is the account row and the bell, no Settings button, no setup block or Ask`, () => {
			const doc = sidebar({ folded, mode: 'settings', ask: true });
			expect(byRole(doc, 'button', /^Notifications\b/)).toHaveLength(1);
			expect(byRole(doc, 'button', 'Asha Rao, Admin')).toHaveLength(1);
			expect(all(doc, (e) => e.tag === 'a' && e.attrs.href === '/settings')).toHaveLength(0);
			expect(all(doc, (e) => e.attrs['data-testid'] === 'setup-block')).toHaveLength(0);
			expect(byRole(doc, 'button', 'Ask')).toHaveLength(0);
		});

		it(`${how}: Settings mode starts with Back to app`, () => {
			const doc = sidebar({ folded, mode: 'settings' });
			const navs = byRole(doc, 'navigation');
			expect(navs.map((n) => name(n, doc))).toEqual(['Settings']);
			const links = linksIn(navs[0]);
			expect(name(links[0], doc)).toBe('Back to app');
			expect(links[0].attrs.href).toBe('/sales/people');
			// Health carries the problems mark the foot's Settings carries ("Health, 2 problems").
			expect(links.slice(1).map((l) => name(l, doc))).toEqual(
				settingsGroups(admin, '/settings/people').flatMap((g) => g.items.map((i) => (i.id === 'health' ? 'Health, 2 problems' : i.label)))
			);
			expect(all(navs[0], (e) => e.attrs['aria-current'] === 'page').map((e) => name(e, doc))).toEqual(['Staff']);
			// Inside Settings the foot has no Settings button (ruling 8); the page item is the one "page".
			expect(all(doc, (e) => e.attrs['aria-current'] === 'page').map((e) => name(e, doc))).toEqual(['Staff']);
		});

		it(`${how}: outside Settings the foot's Settings is an icon button named with its problems`, () => {
			const doc = sidebar({ folded });
			const foot = all(doc, (e) => e.tag === 'a' && e.attrs.href === '/settings');
			expect(foot.map((e) => [name(e, doc), e.attrs['aria-current']])).toEqual([['Settings, 2 problems', undefined]]);
		});
	}

	it('open: the group headings show, each before its own items; the brand is shown', () => {
		const doc = sidebar();
		const nav = byRole(doc, 'navigation')[0];
		const heads = all(nav, (e) => hasClass(e, 'grp'));
		// Review 5.6: "My calls" and "Sales team", not "Sales" and "Sales team".
		expect(heads.map((h) => text(h))).toEqual(['Studio', 'My calls', 'Sales team']);
		const links = linksIn(nav);
		for (const [i, [group, label]] of MAIN.entries()) {
			const head = heads.find((h) => text(h) === group)!;
			expect(before(doc, head, links[i]), `${label} under ${group}`).toBe(true);
			const next = heads[heads.indexOf(head) + 1];
			if (next) expect(before(doc, links[i], next), `${label} before ${text(next)}`).toBe(true);
		}
		expect(all(doc, (e) => hasClass(e, 'brand-name')).map((e) => text(e))).toEqual(['Xperienz']);
	});

	it('open: counts are chips with numbers only, never "(n)"', () => {
		const doc = sidebar();
		// The number is drawn from data-chip (label in name: the item's visible text is its label).
		const chips = all(doc, (e) => hasClass(e, 'ui-navrow__chip')).map((e) => (e.attrs['data-chip'] ?? '').trim());
		// Today's 18/50 is progress, on the Today page; Settings' problems are a dot on its icon.
		expect(chips).toEqual(['5', '2', '2', '1']);
		expect(chips.join(' ')).not.toMatch(/\(/);
	});

	it('folded: the headings give way to separators, counts to dots, the brand to its mark', () => {
		const doc = sidebar({ folded: true });
		const nav = byRole(doc, 'navigation')[0];
		// Group names stay for screen readers only, a line between groups is drawn.
		expect(all(nav, (e) => hasClass(e, 'grp')).every((h) => hasClass(h, 'sr-only'))).toBe(true);
		expect(all(nav, (e) => hasClass(e, 'sep'))).toHaveLength(2);
		expect(all(doc, (e) => hasClass(e, 'ui-navrow__chip'))).toHaveLength(0);
		expect(all(nav, (e) => hasClass(e, 'ui-navrow__dot'))).toHaveLength(4);
		expect(all(doc, (e) => hasClass(e, 'brand-name'))).toHaveLength(0);
		expect(all(doc, (e) => e.tag === 'img' && e.attrs.src === '/brand/logo.png')).toHaveLength(1);
	});

	it('every icon the menus name is drawn', () => {
		const names = [...mainGroups(admin, '/', true), ...settingsGroups(admin, '/settings')].flatMap((g) => g.items.map((i) => i.icon));
		for (const icon of names) expect(NAV_ICONS[icon], icon).toMatch(/^M/);
	});
});

describe('the phone bar', () => {
	const groups = mainGroups(admin, '/sales/inbox', false);

	// Review 5.6: an Admin who takes leads has Today in the third place, not two taps away.
	it('is a nav with data-bottom-bar: the first three items with their counts, then More', () => {
		const { body } = render(BottomBar, { props: { items: barItems(groups), counts: COUNTS, onmore: () => {} } });
		const doc = parse(body);
		const bar = all(doc, (e) => 'data-bottom-bar' in e.attrs);
		expect(bar).toHaveLength(1);
		expect(bar[0].tag).toBe('nav');
		const links = linksIn(bar[0]);
		expect(links.map((l) => name(l, doc))).toEqual(['Home, 5 need you', 'Projects', 'Today']);
		expect(links.map((l) => l.attrs.href)).toEqual(['/', '/projects', '/sales/today']);
		const more = byRole(bar[0], 'button', /^More\b/);
		expect(more).toHaveLength(1);
		expect(more[0].attrs['aria-haspopup']).toBe('dialog');
		expect(before(doc, links[2], more[0])).toBe(true);
	});

	it('marks the open item', () => {
		const rep = { side: 'studio', studio_caps: [], sales_caps: ['sales.use'] };
		const { body } = render(BottomBar, { props: { items: barItems(mainGroups(rep, '/sales/inbox', false)), counts: COUNTS, onmore: () => {} } });
		const doc = parse(body);
		expect(all(doc, (e) => e.attrs['aria-current'] === 'page').map((e) => name(e, doc))).toEqual(['Inbox, 2 waiting']);
	});

	it('More carries a dot and the words of the counts inside it; none without', () => {
		const marked = parse(render(BottomBar, { props: { items: barItems(groups), counts: COUNTS, onmore: () => {}, more: { words: 'Parked 1 waiting', accent: false } } }).body);
		expect(byRole(marked, 'button', /^More\b/).map((b) => name(b, marked))).toEqual(['More, Parked 1 waiting']);
		expect(all(marked, (e) => e.attrs['data-testid'] === 'more-dot')).toHaveLength(1);
		const plain = parse(render(BottomBar, { props: { items: barItems(groups), counts: COUNTS, onmore: () => {} } }).body);
		expect(byRole(plain, 'button', /^More\b/).map((b) => name(b, plain))).toEqual(['More']);
		expect(all(plain, (e) => e.attrs['data-testid'] === 'more-dot')).toHaveLength(0);
	});
});

describe('the top strip', () => {
	it('has the brand, the Find magnifier and the bell', () => {
		const { body } = render(TopStrip, { props: { brand: 'Xperienz Sales' } });
		const doc = parse(body);
		expect(all(doc, (e) => hasClass(e, 'brand-name')).map((e) => text(e))).toEqual(['Xperienz Sales']);
		const find = byRole(doc, 'button', 'Find');
		expect(find).toHaveLength(1);
		const bell = byRole(doc, 'button', /^Notifications\b/);
		expect(bell).toHaveLength(1);
		expect(before(doc, find[0], bell[0])).toBe(true);
	});
});

describe('the More sheet (R28)', () => {
	const rep = { side: 'studio', studio_caps: [], sales_caps: ['sales.use'] };
	const account = [
		{ label: 'Help', href: '/help' },
		{ label: 'Sign out', onselect: () => {} },
		{ label: 'Leave the preview', onselect: () => {} }
	];
	function more(opts: { calling?: boolean; ask?: boolean; setup?: boolean }): El {
		resetPhone();
		if (opts.calling) phone.set({ calling: true, dock: 'offline', problem: 'The microphone is blocked.' });
		assistant.available = opts.ask ?? false;
		const block = createRawSnippet(() => ({ render: () => '<a href="/settings/email" data-testid="setup-block">Connect your Google account</a>' }));
		const { body } = render(MoreBody, {
			props: {
				groups: mainGroups(rep, '/sales/today', false),
				settings: '/settings/notifications',
				account,
				person: 'Ravi Kumar',
				role: 'Sales rep',
				counts: COUNTS,
				setup: opts.setup ? block : undefined,
				onclose: () => {}
			}
		});
		return parse(body);
	}
	const controls = (doc: El) => all(doc, (e) => e.tag === 'button' || (e.tag === 'a' && 'href' in e.attrs)).map((e) => name(e, doc));

	it('starts with Close (top right), then the groups, the status block, and the pinned foot: Ask, Settings, Help, Sign out, Leave the preview', () => {
		expect(controls(more({ calling: true, ask: true }))).toEqual([
			'Close',
			'Today',
			'Inbox, 2 waiting',
			'Leads',
			'Companies',
			'My numbers',
			'Phone offline, there is a problem',
			'Ask',
			'Settings',
			'Help',
			'Sign out',
			'Leave the preview'
		]);
	});

	it('the status block (phone, setup) is a box of its own after the groups, before the pinned foot', () => {
		const doc = more({ calling: true, ask: true, setup: true });
		expect(controls(doc).slice(5, 9)).toEqual(['My numbers', 'Phone offline, there is a problem', 'Connect your Google account', 'Ask']);
		expect(all(doc, (e) => e.attrs['data-testid'] === 'more-status')).toHaveLength(1);
		expect(all(doc, (e) => e.attrs['data-testid'] === 'more-foot')).toHaveLength(1);
	});

	it('has no status block without calling or setup, and no Ask without the helper', () => {
		const none = more({});
		expect(controls(none)[1]).toBe('Today');
		expect(all(none, (e) => e.attrs['data-testid'] === 'more-status')).toHaveLength(0);
		expect(controls(more({ ask: true })).slice(-5)).toEqual(['Ask', 'Settings', 'Help', 'Sign out', 'Leave the preview']);
	});

	it('does not repeat what the bottom bar shows (review 1, no. 2)', () => {
		const { body } = render(MoreBody, {
			props: {
				groups: mainGroups(rep, '/sales/today', false),
				settings: '/settings/notifications',
				account,
				person: 'Ravi Kumar',
				role: 'Sales rep',
				counts: COUNTS,
				bar: ['/sales/today', '/sales/inbox', '/sales/people'],
				onclose: () => {}
			}
		});
		expect(controls(parse(body)).slice(0, 3)).toEqual(['Close', 'Companies', 'My numbers']);
	});

	it('in Settings: Close, then "Back to app", the settings menu with Health marked, Settings current', () => {
		const { body } = render(MoreBody, {
			props: {
				groups: settingsGroups(admin, '/settings/people'),
				settings: '/settings/health',
				account,
				person: 'Asha Rao',
				role: 'Admin',
				counts: COUNTS,
				problems: 1,
				mode: 'settings',
				backHref: '/projects',
				onclose: () => {}
			}
		});
		const doc = parse(body);
		const names = controls(doc);
		expect(names.slice(0, 2)).toEqual(['Close', 'Back to app']);
		expect(all(doc, (e) => e.tag === 'a' && e.attrs.href === '/projects').map((e) => name(e, doc))).toEqual(['Back to app']);
		expect(names).toContain('Health, 1 problem');
		expect(all(doc, (e) => e.attrs['aria-current'] === 'page').map((e) => name(e, doc))).toEqual(['Staff']);
		expect(all(doc, (e) => e.attrs['aria-current'] === 'true').map((e) => name(e, doc))).toEqual(['Settings, 1 problem']);
	});
});
