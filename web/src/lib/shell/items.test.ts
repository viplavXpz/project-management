import { describe, expect, test } from 'vitest';
import {
	menuPath,
	ownPlace,
	backFromSettings,
	barItems,
	brandName,
	inSettings,
	mainGroups,
	oldSettingsAddress,
	settingsGroups,
	settingsPlace,
	type NavGroup
} from './items';

// The built-in roles' capabilities (crates/db/src/roles.rs; domain capability.rs), as /api/me
// sends them: studio_caps are the studio role's keys, sales_caps every sales key the person holds.
const SALES_ALL = [
	'sales.use', 'sales.see_all', 'sales.assign', 'sales.import', 'sales.settings', 'sales.numbers',
	'sales.recordings_all', 'sales.calling_admin'
];
// Every studio-offerable capability (StudioOnly + Both): the Admin role.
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
// Lead Artist: every studio capability but these six, and no sales ones.
const LEAD_OUT = ['users.manage', 'roles.manage', 'settings.manage', 'audit.view', 'preview_as.use', 'alerts.receive'];
const LEAD_CAPS = ADMIN_CAPS.filter((c) => !c.startsWith('sales.') && !LEAD_OUT.includes(c));
// ARTIST_CAPS (roles.rs:59): since 9 Dec an Artist runs their own projects.
const ARTIST_CAPS = [
	'project.view', 'project.create', 'project.edit', 'project.archive', 'milestone.edit', 'task.edit',
	'task.assign', 'plan.send', 'date_change.request', 'client_decision.record', 'delay_flag.view',
	'studio_note.post', 'schedule.view_all', 'version.share', 'comment.assign', 'comment.resolve_any',
	'round.mark_not_counted', 'extra_round.decide', 'watermark.manage', 'people.view_client_contacts',
	'client.invite', 'history.export', 'milestone.view_internal_work', 'version.view_internal',
	'version.view_shared', 'version.upload', 'comment.create', 'comment.resolve_own',
	'files.view_internal', 'brief.upload', 'final.download', 'final.upload', 'people.view_artist_names',
	'work.status_own', 'assistant.use'
];
const FREELANCER_CAPS = [
	'project.view', 'milestone.view_internal_work', 'version.view_internal', 'version.view_shared',
	'version.upload', 'comment.create', 'comment.resolve_own', 'files.view_internal', 'brief.upload',
	'final.download', 'final.upload', 'people.view_artist_names', 'work.status_own'
];
const SALES_LEAD = [
	'sales.use', 'sales.see_all', 'sales.assign', 'sales.import', 'sales.settings', 'sales.numbers',
	'sales.recordings_all', 'sales.calling_admin'
];

const admin = { side: 'studio', studio_caps: ADMIN_CAPS, sales_caps: SALES_ALL };
// An Admin who takes leads also holds a sales grant: the same capabilities.
const adminTakingLeads = { side: 'studio', studio_caps: ADMIN_CAPS, sales_caps: [...SALES_ALL] };
const leadArtist = { side: 'studio', studio_caps: LEAD_CAPS, sales_caps: [] };
const artist = { side: 'studio', studio_caps: ARTIST_CAPS, sales_caps: [] };
const freelancer = { side: 'studio', studio_caps: FREELANCER_CAPS, sales_caps: [] };
const rep = { side: 'studio', studio_caps: [], sales_caps: ['sales.use'] };
const salesLead = { side: 'studio', studio_caps: [], sales_caps: SALES_LEAD };
const client = { side: 'client', studio_caps: [], sales_caps: [] };

const labels = (g: NavGroup[]) => g.flatMap((x) => x.items.map((i) => i.label));
const headings = (g: NavGroup[]) => g.map((x) => x.heading);
const current = (g: NavGroup[]) => g.flatMap((x) => x.items.filter((i) => i.current).map((i) => i.href));

describe('the brief', () => {
	test('a rep: five items, no heading, Xperienz Sales', () => {
		const g = mainGroups(rep, '/sales/today', false);
		expect(g.map((x) => x.heading)).toEqual(['']);
		expect(labels(g)).toEqual(['Today', 'Inbox', 'Leads', 'Companies', 'My numbers']);
		expect(brandName(g)).toBe('Xperienz Sales');
	});
	test('a staff Artist: Home, Projects, Schedule, My work', () =>
		expect(labels(mainGroups(artist, '/', true))).toEqual(['Home', 'Projects', 'Schedule', 'My work']));
	test('a Freelancer: My work, Projects', () =>
		expect(labels(mainGroups(freelancer, '/my-work', true))).toEqual(['My work', 'Projects']));
	// Review 5.6: "My calls" (the person's own selling) and "Sales team" (running the team).
	test('an Admin: Studio, My calls, Sales team', () =>
		expect(mainGroups(admin, '/', false).map((x) => x.heading)).toEqual(['Studio', 'My calls', 'Sales team']));
	test('a sales lead: sales group without a heading is not allowed when there are two', () =>
		expect(mainGroups(salesLead, '/sales/today', false).map((x) => x.heading)).toEqual(['My calls', 'Sales team']));
	test('settings groups by person', () => {
		// R11: a staff Artist holds project.create, which opens Clients today (the brief had ['']).
		expect(headings(settingsGroups(artist, '/settings/notifications'))).toEqual(['You', 'Studio']);
		expect(labels(settingsGroups(rep, '/settings/email'))).toEqual(['Notification settings', 'Email and calendar']);
		expect(headings(settingsGroups(salesLead, '/settings/sales/statuses'))).toEqual(['You', 'System', 'Sales']); // System: Setup only; System before Sales (review 3.2)
		expect(headings(settingsGroups(admin, '/settings/people'))).toEqual(['You', 'Studio', 'System', 'Sales']);
	});
	test('a preview has no Client companies (its page is read by a changing right, so it would say Not found)', () => {
		expect(labels(settingsGroups(artist, '/settings/notifications'))).toContain('Client companies');
		expect(labels(settingsGroups({ ...artist, preview_of: 'u1' }, '/settings/notifications'))).not.toContain('Client companies');
	});
	test('the open item is the longest match', () => {
		expect(current(mainGroups(admin, '/projects/abc/versions', false))).toEqual(['/projects']);
		expect(current(mainGroups(admin, '/sales/people/abc', false))).toEqual(['/sales/people']);
		expect(current(settingsGroups(admin, '/settings/roles/abc'))).toEqual(['/settings/roles']);
	});
	test('every old settings address has its new one', () => {
		expect(oldSettingsAddress('/admin/people')).toBe('/settings/people');
		expect(oldSettingsAddress('/admin/people/abc/data')).toBe('/settings/people/abc/data');
		expect(oldSettingsAddress('/admin/roles/abc')).toBe('/settings/roles/abc');
		expect(oldSettingsAddress('/admin/jobs')).toBe('/settings/health/jobs');
		expect(oldSettingsAddress('/admin')).toBe('/settings');
		expect(oldSettingsAddress('/sales/settings')).toBe('/settings/sales');
		expect(oldSettingsAddress('/sales/settings/day')).toBe('/settings/sales/day');
		expect(oldSettingsAddress('/sales/settings/email')).toBe('/settings/sales/email');
		expect(oldSettingsAddress('/sales/today')).toBeNull();
	});
	test('a back link names the person\'s own place', () => {
		expect(ownPlace(admin)).toEqual({ label: 'Home', href: '/' });
		expect(ownPlace(freelancer)).toEqual({ label: 'My work', href: '/my-work' });
		expect(ownPlace(rep)).toEqual({ label: 'Today', href: '/sales/today' });
	});
	test('back from settings', () => {
		expect(backFromSettings('/sales/people', rep)).toBe('/sales/people');
		expect(backFromSettings(null, rep)).toBe('/sales/today');
		expect(backFromSettings('/settings/roles', admin)).toBe('/');
	});
});

describe('each person', () => {
	test('a client: no menu, Settings is Notifications alone (R14)', () => {
		expect(mainGroups(client, '/', true)).toEqual([]);
		const s = settingsGroups(client, '/settings/notifications');
		expect(headings(s)).toEqual(['']);
		expect(labels(s)).toEqual(['Notification settings']);
		expect(current(s)).toEqual(['/settings/notifications']);
		expect(mainGroups({ ...client, sales_caps: ['sales.use'] }, '/', true)).toEqual([]);
	});

	test('a Lead Artist: Home, Projects, Schedule, My work; Settings You and Studio (Clients)', () => {
		const g = mainGroups(leadArtist, '/', false);
		expect(headings(g)).toEqual(['']);
		expect(labels(g)).toEqual(['Home', 'Projects', 'Schedule', 'My work']);
		const s = settingsGroups(leadArtist, '/settings/clients');
		expect(headings(s)).toEqual(['You', 'Studio']);
		expect(labels(s)).toEqual(['Notification settings', 'Client companies']);
		expect(brandName(g)).toBe('Xperienz');
	});

	test('a staff Artist: Settings You (Notifications) and Studio (Clients) (R11)', () => {
		expect(labels(settingsGroups(artist, '/settings/notifications'))).toEqual(['Notification settings', 'Client companies']);
	});

	test('a Freelancer: Settings is Notifications alone', () => {
		const s = settingsGroups(freelancer, '/settings/notifications');
		expect(headings(s)).toEqual(['']);
		expect(labels(s)).toEqual(['Notification settings']);
	});

	test('an Admin: every item, in order, with counts and icons', () => {
		const g = mainGroups(admin, '/', false);
		expect(g.map((x) => [x.heading, x.items.map((i) => i.label)])).toEqual([
			['Studio', ['Home', 'Projects', 'Schedule', 'My work']],
			['My calls', ['Today', 'Inbox', 'Leads', 'Companies']],
			['Sales team', ['Team board', 'Numbers', 'Sent emails', 'Imports', 'Parked']]
		]);
		const items = g.flatMap((x) => x.items);
		expect(items.map((i) => i.href)).toEqual([
			'/', '/projects', '/schedule', '/my-work', '/sales/today', '/sales/inbox', '/sales/people',
			'/sales/companies', '/sales/team', '/sales/numbers', '/sales/emails', '/sales/imports', '/sales/parked'
		]);
		expect(Object.fromEntries(items.filter((i) => i.count).map((i) => [i.label, i.count]))).toEqual({
			Home: 'home', 'My work': 'my_work', Today: 'today', Inbox: 'inbox', Parked: 'parked'
		});
		expect(items.every((i) => i.icon.length > 0)).toBe(true);
		expect(new Set(items.map((i) => i.id)).size).toBe(items.length);
		expect(brandName(g)).toBe('Xperienz');
	});

	test('an Admin who takes leads sees what an Admin sees', () => {
		expect(mainGroups(adminTakingLeads, '/', false)).toEqual(mainGroups(admin, '/', false));
		expect(settingsGroups(adminTakingLeads, '/settings')).toEqual(settingsGroups(admin, '/settings'));
	});

	test("the Admin's settings: every row of the settings table, in order", () => {
		const s = settingsGroups(admin, '/settings/people');
		expect(s.map((x) => [x.heading, x.items.map((i) => [i.label, i.href])])).toEqual([
			['You', [['Notification settings', '/settings/notifications'], ['Email and calendar', '/settings/email']]],
			// Short labels so the menu fits a laptop; System before Sales (review 3.2); glossary names (2.1).
			['Studio', [
				['Staff', '/settings/people'], ['Roles', '/settings/roles'], ['Client companies', '/settings/clients'],
				['Holidays', '/settings/calendar']
			]],
			['System', [
				['Health', '/settings/health'], ['AI helper', '/settings/ai-helper'], ['Audit', '/settings/audit'],
				['Setup', '/settings/setup']
			]],
			['Sales', [
				['Statuses', '/settings/sales/statuses'], ['The day', '/settings/sales/day'],
				['Sales team', '/settings/sales/team'], ['Calling', '/settings/sales/calling'],
				['WhatsApp', '/settings/sales/whatsapp'], ['Email templates', '/settings/sales/email'],
				['Meeting reminders', '/settings/sales/reminders'], ['Flags and warnings', '/settings/sales/board'], ['Waiting for', '/settings/sales/reasons']
			]]
		]);
		const items = s.flatMap((x) => x.items);
		expect(new Set(items.map((i) => i.id)).size).toBe(items.length);
		expect(items.every((i) => i.icon.length > 0)).toBe(true);
	});

	test("a sales lead's Settings: Email and calendar, Sales without Calling only if not calling admin, System is Setup only", () => {
		const s = settingsGroups(salesLead, '/settings/sales/statuses');
		expect(s.map((x) => [x.heading, x.items.map((i) => i.label)])).toEqual([
			['You', ['Notification settings', 'Email and calendar']],
			['System', ['Setup']],
			['Sales', ['Statuses', 'The day', 'Sales team', 'Calling', 'WhatsApp', 'Email templates', 'Meeting reminders', 'Flags and warnings', 'Waiting for']]
		]);
		const noCalling = { ...salesLead, sales_caps: SALES_LEAD.filter((c) => c !== 'sales.calling_admin') };
		expect(labels(settingsGroups(noCalling, '/settings'))).not.toContain('Calling');
	});

	test('a sales lead: My calls, then Sales team with the team numbers', () => {
		const g = mainGroups(salesLead, '/sales/today', false);
		expect(g.map((x) => [x.heading, x.items.map((i) => i.label)])).toEqual([
			['My calls', ['Today', 'Inbox', 'Leads', 'Companies']],
			['Sales team', ['Team board', 'Numbers', 'Sent emails', 'Imports', 'Parked']]
		]);
		expect(brandName(g)).toBe('Xperienz Sales');
	});

	test('Setup (R24) only for sales.settings, users.manage or settings.manage', () => {
		const has = (me: typeof admin) => labels(settingsGroups(me, '/settings')).includes('Setup');
		expect(has(rep)).toBe(false);
		expect(has(artist)).toBe(false);
		expect(has(leadArtist)).toBe(false);
		expect(has({ side: 'studio', studio_caps: ['users.manage'], sales_caps: [] })).toBe(true);
		expect(has({ side: 'studio', studio_caps: ['settings.manage'], sales_caps: [] })).toBe(true);
		expect(has({ side: 'studio', studio_caps: [], sales_caps: ['sales.use', 'sales.settings'] })).toBe(true);
		expect(has(client)).toBe(false);
	});

	test('Sales settings need sales.use too: the sales area is Not found without it', () => {
		const s = settingsGroups({ side: 'studio', studio_caps: [], sales_caps: ['sales.settings'] }, '/settings');
		expect(headings(s)).toEqual(['You', 'System']);
		expect(labels(s)).toEqual(['Notification settings', 'Setup']);
		expect(labels(s).some((l) => ['Statuses', 'The day', 'Email templates'].includes(l))).toBe(false);
	});

	test('Health for users.manage or settings.manage; the AI helper for settings.manage; Audit for audit.view', () => {
		const sys = (caps: string[]) =>
			settingsGroups({ side: 'studio', studio_caps: caps, sales_caps: [] }, '/settings').find((g) => g.items.some((i) => i.label === 'Setup'))?.items.map((i) => i.label) ?? [];
		expect(sys(['users.manage'])).toEqual(['Health', 'Setup']);
		expect(sys(['settings.manage'])).toEqual(['Health', 'AI helper', 'Setup']);
		expect(labels(settingsGroups({ side: 'studio', studio_caps: ['audit.view'], sales_caps: [] }, '/settings'))).toEqual(['Notification settings', 'Audit']);
	});

	test('a single person with a studio and a sales group gets both headings', () => {
		const artistRep = { ...artist, sales_caps: ['sales.use'] };
		const g = mainGroups(artistRep, '/', false);
		expect(g.map((x) => [x.heading, x.items.map((i) => i.label)])).toEqual([
			['Studio', ['Home', 'Projects', 'Schedule', 'My work']],
			['My calls', ['Today', 'Inbox', 'Leads', 'Companies', 'My numbers']]
		]);
		expect(brandName(g)).toBe('Xperienz');
	});
});

describe('My work (R26)', () => {
	const planner = { side: 'studio', studio_caps: ['project.create', 'schedule.view_all'], sales_caps: [] };
	test('on Home: with work.status_own, with work assigned now, or while on My work', () => {
		expect(labels(mainGroups(planner, '/', false))).not.toContain('My work');
		expect(labels(mainGroups(planner, '/', true))).toContain('My work');
		expect(labels(mainGroups({ ...planner, studio_caps: [...planner.studio_caps, 'work.status_own'] }, '/', false))).toContain('My work');
		const onIt = mainGroups(planner, '/my-work', false);
		expect(labels(onIt)).toContain('My work');
		expect(current(onIt)).toEqual(['/my-work']);
	});
	test('anyone who lands on My work always has it, first', () => {
		const viewer = { side: 'studio', studio_caps: ['project.view'], sales_caps: [] };
		expect(labels(mainGroups(viewer, '/projects', false))).toEqual(['My work', 'Projects']);
	});
	test('a sales-only person never has it', () => {
		expect(labels(mainGroups(rep, '/my-work', true))).not.toContain('My work');
	});
});

describe('the open item', () => {
	test('exactly one, Home only on / itself', () => {
		expect(current(mainGroups(admin, '/', false))).toEqual(['/']);
		expect(current(mainGroups(admin, '/projects', false))).toEqual(['/projects']);
		expect(current(mainGroups(admin, '/schedule', false))).toEqual(['/schedule']);
		expect(current(mainGroups(admin, '/sales/numbers', false))).toEqual(['/sales/numbers']);
		expect(current(mainGroups(rep, '/sales/numbers', false))).toEqual(['/sales/numbers']);
		expect(current(mainGroups(admin, '/settings/notifications', false))).toEqual([]);
		expect(current(mainGroups(admin, '/help', false))).toEqual([]);
		// A sibling address that only starts with the same letters is not under the item.
		expect(current(mainGroups(admin, '/projectsx', false))).toEqual([]);
	});
	test('R45: a lead in the calling layout (?queue=today) is under Today, else under People', () => {
		const at = (href: string) => new URL(href, 'https://portal.example');
		expect(menuPath(at('/sales/people/p1?queue=today'))).toBe('/sales/today');
		expect(menuPath(at('/sales/people/p1?call=1&queue=today'))).toBe('/sales/today');
		expect(menuPath(at('/sales/people/p1'))).toBe('/sales/people/p1');
		expect(menuPath(at('/sales/people?queue=today'))).toBe('/sales/people');
		expect(menuPath(at('/sales/companies/c1?queue=today'))).toBe('/sales/companies/c1');
		// A company page is under Companies.
		expect(menuPath(at('/companies/c1'))).toBe('/sales/companies');
		expect(menuPath(at('/companiesx'))).toBe('/companiesx');
		expect(current(mainGroups(rep, menuPath(at('/sales/people/p1?queue=today')), false))).toEqual(['/sales/today']);
		expect(current(mainGroups(rep, menuPath(at('/sales/people/p1')), false))).toEqual(['/sales/people']);
	});
	test('in Settings', () => {
		expect(current(settingsGroups(admin, '/settings/health/jobs'))).toEqual(['/settings/health']);
		expect(current(settingsGroups(admin, '/settings/sales/email'))).toEqual(['/settings/sales/email']);
		expect(current(settingsGroups(admin, '/settings/email'))).toEqual(['/settings/email']);
		expect(current(settingsGroups(admin, '/settings'))).toEqual([]);
	});
});

describe('the phone bar, the brand, the way back', () => {
	test("a rep's bar and a Freelancer's bar (R22)", () => {
		expect(barItems(mainGroups(rep, '/sales/today', false)).map((i) => i.label)).toEqual(['Today', 'Inbox', 'Leads']);
		expect(barItems(mainGroups(freelancer, '/my-work', true)).map((i) => i.label)).toEqual(['My work', 'Projects']);
		// Review 5.6: an Admin who takes leads has Today third, not two taps away under More.
		expect(barItems(mainGroups(admin, '/', false)).map((i) => i.label)).toEqual(['Home', 'Projects', 'Today']);
		expect(barItems(mainGroups(artist, '/', true)).map((i) => i.label)).toEqual(['Home', 'Projects', 'Schedule']);
		expect(barItems([])).toEqual([]);
	});
	test('the brand', () => {
		expect(brandName(mainGroups(freelancer, '/my-work', true))).toBe('Xperienz');
		expect(brandName([])).toBe('Xperienz');
	});
	test('inSettings', () => {
		expect(inSettings('/settings')).toBe(true);
		expect(inSettings('/settings/sales/day')).toBe(true);
		expect(inSettings('/settingsx')).toBe(false);
		expect(inSettings('/sales/settings')).toBe(false);
		expect(inSettings('/')).toBe(false);
	});
	test('back from settings goes to the landing page when the last page was not outside', () => {
		expect(backFromSettings(null, admin)).toBe('/');
		expect(backFromSettings(null, freelancer)).toBe('/my-work');
		expect(backFromSettings(null, artist)).toBe('/');
		expect(backFromSettings('/settings', freelancer)).toBe('/my-work');
		expect(backFromSettings('/projects/abc', freelancer)).toBe('/projects/abc');
		// An old settings address leads back into Settings: not a way out.
		expect(backFromSettings('/admin/people', admin)).toBe('/');
		expect(backFromSettings('/sales/settings/day', salesLead)).toBe('/sales/today');
	});
});

describe('the old settings addresses (spec table, R3)', () => {
	test.each([
		['/admin', '/settings'],
		['/admin/people', '/settings/people'],
		['/admin/people/invite', '/settings/people/invite'],
		['/admin/people/abc', '/settings/people/abc'],
		['/admin/roles', '/settings/roles'],
		['/admin/roles/new', '/settings/roles/new'],
		['/admin/clients', '/settings/clients'],
		['/admin/clients/abc', '/settings/clients/abc'],
		['/admin/calendar', '/settings/calendar'],
		['/admin/calendar/x', '/settings/calendar/x'],
		['/admin/health', '/settings/health'],
		['/admin/jobs', '/settings/health/jobs'],
		['/admin/notifications', '/settings/health/notifications'],
		['/admin/system', '/settings/health/system'],
		['/admin/audit', '/settings/audit'],
		['/admin/audit/abc', '/settings/audit/abc'],
		['/sales/settings', '/settings/sales'],
		['/sales/settings/statuses', '/settings/sales/statuses'],
		['/sales/settings/calling', '/settings/sales/calling'],
		['/sales/settings/whatsapp', '/settings/sales/whatsapp'],
		['/sales/settings/board', '/settings/sales/board'],
		['/sales/settings/reasons', '/settings/sales/reasons'],
		['/sales/settings/team', '/settings/sales/team'],
		['/sales/settings/day/x', '/settings/sales/day/x']
	])('%s → %s', (from, to) => expect(oldSettingsAddress(from)).toBe(to));

	test.each(['/', '/admins', '/admin/nothing', '/adminx/people', '/sales/settingsx', '/settings/people', '/projects', '/api/admin/people'])(
		'%s has none',
		(p) => expect(oldSettingsAddress(p)).toBeNull()
	);
});

describe('settingsPlace (the setup checklist links only to pages of the person\'s own Settings menu, I1)', () => {
	const studio = (studio_caps: string[], sales_caps: string[]) => ({ side: 'studio', studio_caps, sales_caps });
	test('a sales lead may open Calling and Email and calendar, not People', () => {
		const may = settingsPlace(studio([], ['sales.use', 'sales.settings', 'sales.calling_admin']));
		expect(may('/settings/sales/calling')).toBe(true);
		expect(may('/settings/email')).toBe(true);
		expect(may('/settings/people?invite=1')).toBe(false);
	});
	test('a custom role with calling_admin but not sales.settings has no Calling page', () => {
		expect(settingsPlace(studio([], ['sales.use', 'sales.calling_admin']))('/settings/sales/calling')).toBe(false);
	});
	test('users.manage opens People, its query aside', () => {
		expect(settingsPlace(studio(['users.manage'], []))('/settings/people?invite=1')).toBe(true);
	});
});
