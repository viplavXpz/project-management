import { describe, expect, it } from 'vitest';
import {
	HIDDEN_KEY,
	OWNER_ONLY,
	SETUP_PAGE,
	block,
	hiddenFor,
	linkName,
	mayOpenSetup,
	normalize,
	progress,
	rereadAfter,
	visible,
	withHidden,
	type SetupItem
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

describe('progress', () => {
	it('counts the done items of all of them', () => {
		expect(progress(LEAD)).toEqual({ done: 1, total: 3 });
		expect(progress([GOOGLE(true), CALLING_REPS(true)])).toEqual({ done: 2, total: 2 });
		expect(progress([])).toEqual({ done: 0, total: 0 });
	});
});

describe('visible', () => {
	it('draws the block while an item is open and the person has not hidden it', () => {
		expect(visible(LEAD, false)).toBe(true);
		expect(visible(LEAD, true)).toBe(false);
	});
	it('draws nothing with nothing open, or nothing at all', () => {
		expect(visible([GOOGLE(true), APOLLO(true)], false)).toBe(false);
		expect(visible([], false)).toBe(false);
	});
});

describe('block', () => {
	it('"Setup: {done} of {total}", opening the Setup page, with its progress', () => {
		expect(block(LEAD, false, true)).toEqual({ text: 'Setup: 1 of 3', href: SETUP_PAGE, icon: 'list-check', progress: 1 / 3 });
	});
	it('none when hidden or when everything is done', () => {
		expect(block(LEAD, true, true)).toBeNull();
		expect(block([GOOGLE(true), CALLING_REPS(true), APOLLO(true)], false, true)).toBeNull();
	});
	it('a rep (google only, no Setup page): "Connect your Google account", opening Email and calendar, no progress line', () => {
		expect(block([GOOGLE()], false, false)).toEqual({
			text: 'Connect your Google account',
			href: '/settings/email',
			icon: 'mail',
			progress: null
		});
		// Connected: nothing to do, nothing drawn.
		expect(block([GOOGLE(true)], false, false)).toBeNull();
	});
	it('without the Setup page, hiding is ignored (there is no page to show it again from)', () => {
		expect(block([GOOGLE()], true, false)?.text).toBe('Connect your Google account');
	});
	it('without the Setup page, only an item the person can act on is offered', () => {
		// google done, apollo (the server's owner's) open: nothing this person can do.
		expect(block([GOOGLE(true), APOLLO(false)], false, false)).toBeNull();
		expect(block([GOOGLE(false), APOLLO(false)], false, false)?.href).toBe('/settings/email');
	});
});

describe('linkName', () => {
	it('names the place each item is fixed in', () => {
		expect(linkName(GOOGLE())).toBe('Open Email and calendar');
		expect(linkName(CALLING_REPS())).toBe('Open Calling');
		expect(linkName(INVITE())).toBe('Open People');
	});
	it('none for what only the server owner can change', () => {
		for (const id of ['calling_server', 'whatsapp_real', 'email_notices', 'ai_helper']) expect(linkName(SERVER(id, false)), id).toBeNull();
		expect(linkName(APOLLO(false))).toBeNull();
		expect(OWNER_ONLY).toBe('Only the person who runs the server can change this.');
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
