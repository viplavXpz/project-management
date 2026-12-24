import { describe, expect, it } from 'vitest';
import {
	HIDDEN_KEY,
	SETUP_PAGE,
	TITLES,
	block,
	copyFor,
	doneLabel,
	effectOf,
	groupItems,
	levelOf,
	titleFor,
	whoOf,
	hiddenFor,
	linkName,
	mayOpenSetup,
	normalize,
	progress,
	rereadAfter,
	shownDetail,
	title,
	visible,
	withHidden,
	type SetupItem,
	type Viewer
} from './setup';

// Items as GET /api/setup answers them (Task A3's report: the Admin's eight on the test server).
const item = (id: string, done: boolean, href: string | null, owner_only = false): SetupItem => ({
	id,
	label: id,
	done,
	detail: `${id} detail`,
	href,
	owner_only
});
const GOOGLE = (done = false) => ({ ...item('google', done, '/settings/email'), label: 'Connect your Google account' });
const CALLING_REPS = (done = false) => ({ ...item('calling_reps', done, '/settings/sales/calling'), label: 'Set up calling for each rep' });
const APOLLO = (done = true) => ({ ...item('apollo', done, null, true), label: 'Apollo is connected' });
const INVITE = (done = true) => ({ ...item('invite_team', done, '/settings/people?invite=1'), label: 'Invite your team' });
const SERVER = (id: string, done: boolean) => item(id, done, null, true);
/** The sales lead's three (google, calling_reps, apollo). */
const LEAD = [GOOGLE(), CALLING_REPS(), APOLLO()];
const ALL = () => true;
/** Whose block: the sales lead (the Setup page, not an Admin), the Admin, a rep. */
const LEAD_VIEW: Viewer = { page: true, admin: false, reachable: ALL };
const ADMIN_VIEW: Viewer = { page: true, admin: true, reachable: ALL };
const REP_VIEW: Viewer = { page: false, admin: false, reachable: (h) => h === '/settings/email' };

describe('progress (ruling 12: only what the person can fix)', () => {
	it('counts the done items the person can fix; the server\'s items are not counted', () => {
		// The lead's Apollo is the server\'s: "1 of 2", not "1 of 3".
		expect(progress(LEAD)).toEqual({ done: 0, total: 2 });
		expect(progress([GOOGLE(true), CALLING_REPS(false), APOLLO(false)])).toEqual({ done: 1, total: 2 });
		expect(progress([GOOGLE(true), CALLING_REPS(true)])).toEqual({ done: 2, total: 2 });
		expect(progress([])).toEqual({ done: 0, total: 0 });
		expect(progress([SERVER('whatsapp_real', false), SERVER('email_notices', false)])).toEqual({ done: 0, total: 0 });
	});
});

describe('visible (R43)', () => {
	it('draws the block while an item the person can fix is open and they have not hidden it', () => {
		expect(visible(LEAD, false, LEAD_VIEW)).toBe(true);
		expect(visible(LEAD, true, LEAD_VIEW)).toBe(false);
	});
	it('draws nothing with nothing open, or nothing at all', () => {
		expect(visible([GOOGLE(true), APOLLO(true)], false, LEAD_VIEW)).toBe(false);
		expect(visible([], false, ADMIN_VIEW)).toBe(false);
	});
	it("only the server's items open: an Admin still sees it, a sales lead does not", () => {
		const serverOnly = [GOOGLE(true), CALLING_REPS(true), APOLLO(false)];
		expect(visible(serverOnly, false, LEAD_VIEW)).toBe(false);
		expect(visible([...serverOnly, SERVER('whatsapp_real', false)], false, ADMIN_VIEW)).toBe(true);
		// The Admin's hide mark still counts.
		expect(visible(serverOnly, true, ADMIN_VIEW)).toBe(false);
	});
	it('an open item whose page the person may not open (I1) does not count for them', () => {
		const noCalling: Viewer = { page: true, admin: false, reachable: (h) => h !== '/settings/sales/calling' };
		expect(visible([GOOGLE(true), CALLING_REPS(false), APOLLO(false)], false, noCalling)).toBe(false);
	});
});

describe('block', () => {
	it('"Setup: {done} of {total}" (what the person can fix), opening the Setup page, with its progress', () => {
		expect(block(LEAD, false, LEAD_VIEW)).toEqual({ text: 'Setup: 0 of 2', href: SETUP_PAGE, icon: 'list-check', progress: 0 });
		expect(block([GOOGLE(true), CALLING_REPS(false), APOLLO(false)], false, LEAD_VIEW)?.text).toBe('Setup: 1 of 2');
	});
	it('only the server\'s items left (an Admin): says what waits for the server person, not "2 of 2"', () => {
		const serverOnly = [GOOGLE(true), CALLING_REPS(true), APOLLO(false), SERVER('whatsapp_real', false)];
		expect(block(serverOnly, false, ADMIN_VIEW)).toEqual({ text: 'Setup: 2 left for your server person', href: SETUP_PAGE, icon: 'list-check', progress: null });
	});
	it('none when hidden or when everything is done', () => {
		expect(block(LEAD, true, LEAD_VIEW)).toBeNull();
		expect(block([GOOGLE(true), CALLING_REPS(true), APOLLO(true)], false, LEAD_VIEW)).toBeNull();
	});
	it('a rep (google only, no Setup page): "Connect your Google account", opening Email and calendar, no progress line', () => {
		expect(block([GOOGLE()], false, REP_VIEW)).toEqual({
			text: 'Connect your Google account',
			href: '/settings/email',
			icon: 'mail',
			progress: null
		});
		// Connected: nothing to do, nothing drawn.
		expect(block([GOOGLE(true)], false, REP_VIEW)).toBeNull();
	});
	it('without the Setup page, hiding is ignored (there is no page to show it again from)', () => {
		expect(block([GOOGLE()], true, REP_VIEW)?.text).toBe('Connect your Google account');
	});
	it('without the Setup page, only an item the person can act on is offered', () => {
		expect(block([GOOGLE(true), APOLLO(false)], false, REP_VIEW)).toBeNull();
		expect(block([GOOGLE(false), APOLLO(false)], false, REP_VIEW)?.href).toBe('/settings/email');
	});
	it('I1: never a block that opens a page the person may not open', () => {
		// A custom role with sales.calling_admin but not the Calling page.
		const calling: Viewer = { page: false, admin: false, reachable: () => false };
		expect(block([CALLING_REPS()], false, calling)).toBeNull();
	});
});

describe('linkName', () => {
	it('names the place each item is fixed in', () => {
		expect(linkName(GOOGLE(), ALL)).toBe('Open Email and calendar');
		expect(linkName(CALLING_REPS(), ALL)).toBe('Open Calling');
		expect(linkName(INVITE(), ALL)).toBe('Open Staff');
	});
	it('none for what only the server owner can change', () => {
		for (const id of ['calling_server', 'whatsapp_real', 'email_notices', 'ai_helper']) expect(linkName(SERVER(id, false), ALL), id).toBeNull();
		expect(linkName(APOLLO(false), ALL)).toBeNull();
	});
	it('I1: none for a page the person may not open (its path is not in their Settings menu)', () => {
		const people = (h: string) => h.startsWith('/settings/people');
		expect(linkName(CALLING_REPS(), people)).toBeNull();
		expect(linkName(INVITE(), people)).toBe('Open Staff');
	});
});

describe('titles, lines and the owner sentence', () => {
	const IDS = ['google', 'calling_reps', 'calling_server', 'whatsapp_real', 'email_notices', 'apollo', 'ai_helper', 'invite_team'];
	it('every id has a title to do and a title done', () => {
		expect(Object.keys(TITLES).sort()).toEqual([...IDS].sort());
		for (const id of IDS) {
			expect(TITLES[id].todo, id).toBeTruthy();
			expect(TITLES[id].done, id).toBeTruthy();
			expect(TITLES[id].todo, id).not.toBe(TITLES[id].done);
		}
	});
	it('open: what to do; done: what is true', () => {
		expect(title(SERVER('email_notices', false))).toBe('Turn on email notices');
		expect(title(SERVER('email_notices', true))).toBe('Email notices are on');
		expect(title(APOLLO(false))).toBe('Connect Apollo');
		expect(title(APOLLO(true))).toBe('Apollo is connected');
		expect(title(SERVER('whatsapp_real', false))).toBe('Switch WhatsApp from test mode to real messages');
		expect(title(SERVER('ai_helper', false))).toBe('Give the AI helper its key');
		expect(title(SERVER('calling_server', false))).toBe('Connect the calling service');
		expect(title(SERVER('calling_server', true))).toBe('The calling service is connected');
		expect(title(CALLING_REPS(false))).toBe('Give each rep a calling number');
		expect(title(GOOGLE())).toBe('Connect your Google account');
		expect(title(item('unknown', false, null))).toBe('unknown');
	});
	it('a done item shows its title alone, unless its line adds a fact', () => {
		expect(shownDetail(GOOGLE(false))).toBe('google detail');
		expect(shownDetail(APOLLO(true))).toBeNull();
		expect(shownDetail(SERVER('ai_helper', true))).toBeNull();
		expect(shownDetail(INVITE(true))).toBe('invite_team detail');
		expect(shownDetail(CALLING_REPS(true))).toBe('calling_reps detail');
	});
	it('a sales lead is told to ask the owner; an Admin is told what to do', () => {
		expect(titleFor(APOLLO(false), false)).toBe('Ask the owner to connect Apollo (needed to fill lists)');
		expect(titleFor(APOLLO(false), true)).toBe('Connect Apollo');
		expect(titleFor(SERVER('email_notices', false), false)).toBe('Ask the owner: turn on email notices');
		expect(titleFor(GOOGLE(), false)).toBe('Connect your Google account');
	});
	it('groups: what you can do, what is the server\'s, what is done', () => {
		const g = groupItems([GOOGLE(), CALLING_REPS(true), APOLLO(false), SERVER('email_notices', false), INVITE(true)]);
		expect(g.you.map((i) => i.id)).toEqual(['google']);
		expect(g.server.map((i) => i.id)).toEqual(['apollo', 'email_notices']);
		expect(g.done.map((i) => i.id)).toEqual(['calling_reps', 'invite_team']);
	});
	it('"Done (n)" counts what "1 of 3 done" counts; the server\'s done items stand apart', () => {
		const items = [GOOGLE(true), CALLING_REPS(false), INVITE(false), SERVER('email_notices', true), SERVER('ai_helper', true)];
		const g = groupItems(items);
		expect(g.done.map((i) => i.id)).toEqual(['google']);
		expect(g.serverDone.map((i) => i.id)).toEqual(['email_notices', 'ai_helper']);
		expect(g.done.length).toBe(progress(items).done);
		expect(doneLabel(1, 2)).toBe('Done (1), and 2 on the server');
		expect(doneLabel(1, 0)).toBe('Done (1)');
		expect(doneLabel(0, 2)).toBe('Done on the server (2)');
	});
	it('every item says how serious it is and who fixes it, and the page text never carries a setting name', () => {
		const detail = 'WhatsApp runs on the stand-in, so no message reaches anyone. Set on the server: WHATSAPP_PROVIDER';
		const wa = { ...SERVER('whatsapp_real', false), detail };
		expect(levelOf(wa)).toBe('soon');
		expect(levelOf(SERVER('email_notices', false))).toBe('now');
		expect(levelOf(APOLLO(false))).toBe('fyi');
		expect(effectOf(wa)).toBe('WhatsApp messages are not really being sent: the portal is in test mode, so nobody receives them.');
		expect(effectOf(wa)).not.toMatch(/WHATSAPP_PROVIDER|stand-in/);
		expect(whoOf(wa, true)).toBe('Whoever runs your server');
		expect(whoOf(wa, false)).toBe('The owner');
		expect(whoOf(GOOGLE(), false)).toBe('You');
	});
	it('the message to copy may name the setting, and is plain first', () => {
		const wa = { ...SERVER('whatsapp_real', false), detail: 'WhatsApp runs on the stand-in. Set on the server: WHATSAPP_PROVIDER' };
		const text = copyFor(wa, true);
		expect(text).toContain('Settings concerned: WHATSAPP_PROVIDER');
		expect(text).toContain('What to do: Switch WhatsApp from test mode to the real provider.');
		expect(text.indexOf('not really being sent')).toBeLessThan(text.indexOf('WHATSAPP_PROVIDER'));
		expect(copyFor(wa, false)).toContain('only you can ask for');
	});
});

describe('normalize', () => {
	it('a missing href is null', () => {
		const { href: _, ...noHref } = GOOGLE();
		expect(normalize(noHref).href).toBeNull();
		expect(normalize(GOOGLE()).href).toBe('/settings/email');
	});
});

describe('mayOpenSetup (R24)', () => {
	const studio = (studio_caps: string[], sales_caps: string[] = []) => ({ side: 'studio', studio_caps, sales_caps });
	it('holders of sales.settings, users.manage or settings.manage', () => {
		expect(mayOpenSetup(studio([], ['sales.use', 'sales.settings']))).toBe(true);
		expect(mayOpenSetup(studio(['users.manage']))).toBe(true);
		expect(mayOpenSetup(studio(['settings.manage']))).toBe(true);
	});
	it('nobody else: a rep, an Artist, a client', () => {
		expect(mayOpenSetup(studio([], ['sales.use']))).toBe(false);
		expect(mayOpenSetup(studio(['project.create', 'project.view']))).toBe(false);
		expect(mayOpenSetup({ side: 'client', studio_caps: [], sales_caps: ['sales.settings'] })).toBe(false);
	});
});

describe('the hidden mark (localStorage xp.setup.hidden)', () => {
	it('is kept per person, so one person hiding it never hides it for the next on this browser', () => {
		expect(HIDDEN_KEY).toBe('xp.setup.hidden');
		const a = withHidden(null, 'a', true);
		expect(hiddenFor(a, 'a')).toBe(true);
		expect(hiddenFor(a, 'b')).toBe(false);
		const both = withHidden(a, 'b', true);
		expect(hiddenFor(both, 'b')).toBe(true);
		expect(hiddenFor(withHidden(both, 'a', false), 'a')).toBe(false);
		expect(hiddenFor(withHidden(both, 'a', false), 'b')).toBe(true);
	});
	it('a value it cannot read hides nothing', () => {
		expect(hiddenFor(null, 'a')).toBe(false);
		expect(hiddenFor('true', 'a')).toBe(false);
		expect(hiddenFor('{"a":1}', 'a')).toBe(false);
		expect(hiddenFor(withHidden('not json', 'a', true), 'a')).toBe(true);
	});
	it('in a preview (no person) it hides nothing (M3)', () => {
		expect(hiddenFor(withHidden(null, 'a', true), null)).toBe(false);
	});
});

describe('rereadAfter', () => {
	it('reads again after leaving a Settings page (where every item is fixed), except into Setup, which reads its own', () => {
		expect(rereadAfter('/settings/email', '/sales/today')).toBe(true);
		expect(rereadAfter('/settings/sales/calling', '/settings/notifications')).toBe(true);
		expect(rereadAfter('/settings/people', '/settings/setup')).toBe(false);
	});
	it('not between pages outside Settings, not on the same page, not on the first load', () => {
		expect(rereadAfter('/sales/today', '/sales/inbox')).toBe(false);
		expect(rereadAfter('/settings/email', '/settings/email')).toBe(false);
		expect(rereadAfter(null, '/sales/today')).toBe(false);
	});
});
