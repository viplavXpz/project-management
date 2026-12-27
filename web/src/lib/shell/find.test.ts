import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	FIND_DELAY,
	NO_RESULTS,
	bestRow,
	countWords,
	finder,
	findKey,
	flat,
	hrefOf,
	places,
	twinProjects,
	withStarted,
	type FindAnswer,
	type FindResults,
	type FindRow
} from './find';
import { mainGroups, settingsGroups, type Me } from './items';

const rep: Me = { side: 'studio', studio_caps: [], sales_caps: ['sales.use'] };
const SALES_ALL = ['sales.use', 'sales.see_all', 'sales.assign', 'sales.import', 'sales.settings', 'sales.numbers', 'sales.calling_admin'];
const admin: Me = {
	side: 'studio',
	studio_caps: ['project.view', 'project.create', 'schedule.view_all', 'work.status_own', 'users.manage', 'roles.manage', 'settings.manage', 'audit.view'],
	sales_caps: SALES_ALL
};

const placesOf = (me: Me, q: string) => places(mainGroups(me, '/sales/today', false), settingsGroups(me, '/sales/today'), q);

describe('places: the person’s own menu items, matched in the page', () => {
	// The menu says "Leads" and "Staff", not "People" (glossary, review 2.1).
	it('a rep typing "le" finds Leads only', () => {
		expect(placesOf(rep, 'le').map((p) => [p.label, p.href])).toEqual([['Leads', '/sales/people']]);
	});
	it('needs two letters', () => {
		expect(placesOf(rep, 'p')).toEqual([]);
		expect(placesOf(rep, ' p ')).toEqual([]);
	});
	it('matches inside a label and ignores case, labels that start with it first', () => {
		expect(placesOf(rep, 'NUMBERS').map((p) => p.label)).toEqual(['My numbers']);
		// Calling starts with "ca" (the Calendar page is now "Working days and holidays"); "Email and calendar" has a word that does; "Notification
		// settings" has "ca" only inside a word, a weak match that is left out.
		expect(placesOf(admin, 'ca').map((p) => p.label)).toEqual(['Calling', 'Email and calendar']);
	});
	it('takes Settings items too', () => {
		// Team board (the page) and Sales team (the settings page), by the glossary's names.
		expect(placesOf(admin, 'team').map((p) => p.href)).toEqual(['/sales/team', '/settings/sales/team']);
	});
	it('gives at most five, and never one address twice', () => {
		const item = (n: number, href = `/p${n}`) => ({ id: `i${n}`, label: `Page ${n}`, href, icon: 'list', current: false });
		const many = [{ heading: '', items: [1, 2, 3, 4, 5, 6, 7].map((n) => item(n)) }];
		expect(places(many, [], 'page').map((p) => p.label)).toEqual(['Page 1', 'Page 2', 'Page 3', 'Page 4', 'Page 5']);
		const twice = [{ heading: '', items: [item(1, '/same'), item(2, '/same')] }];
		expect(places(twice, [], 'page').map((p) => p.label)).toEqual(['Page 1']);
	});
});

const result: FindResults = {
	projects: [{ id: 'p1', name: 'Lumen film', code: 'SCH-A', company: 'Lumen Studios' }],
	companies: [
		{ id: 'c1', name: 'Lumen Audio', kind: 'sales' },
		{ id: 'c2', name: 'Lumen Studios', kind: 'client' }
	],
	people: [{ id: 'h1', name: 'Anita Rao', company: 'Brightleaf Appliances', status_label: 'New lead' }],
	staff: [{ id: 's1', name: 'Asha Rao', role: 'Admin' }]
};

describe('flat: the order of the list', () => {
	it('is Pages, Projects, Companies, Leads, Staff, and Settings pages last', () => {
		const rows = flat(result, placesOf(admin, 'team'));
		expect(rows.map((r) => [r.group, r.name])).toEqual([
			['Pages', 'Team board'],
			['Projects', 'Lumen film'],
			['Companies', 'Lumen Audio'],
			['Companies', 'Lumen Studios'],
			['Leads', 'Anita Rao'],
			['Staff', 'Asha Rao'],
			['Settings', 'Sales team']
		]);
	});
	it('a Settings page never outranks a project, a company or a person (the review: "an")', () => {
		const rows = flat(result, placesOf(admin, 'an'));
		const at = (name: string) => rows.findIndex((r) => r.name === name);
		expect(at('Email and calendar')).toBeGreaterThan(at('Anita Rao'));
		expect(rows[bestRow(rows, 'an')].name).toBe('Anita Rao');
	});
	it('leaves a group with nothing out', () => {
		const rows = flat({ ...NO_RESULTS, people: result.people }, []);
		expect(rows.map((r) => r.group)).toEqual(['Leads']);
		expect(flat(NO_RESULTS, [])).toEqual([]);
	});
	it('gives each row its own key, the two team pages too', () => {
		const rows = flat(result, placesOf(admin, 'team'));
		const keys = rows.map((r) => `${r.kind}:${r.id}`);
		expect(new Set(keys).size).toBe(keys.length);
	});
	it('says what each row is', () => {
		const rows = flat(result, placesOf(admin, 'team'));
		expect(rows.map((r) => r.detail)).toEqual([
			'',
			'Lumen Studios',
			'Prospect',
			'Client',
			'Lead · Brightleaf Appliances · New lead',
			'Staff · Admin',
			''
		]);
	});
});

describe('hrefOf: where each kind opens', () => {
	const rows = flat(result, placesOf(rep, 'le'));
	const of = (kind: FindRow['kind']) => rows.filter((r) => r.kind === kind).map(hrefOf);
	it('a page: its own address', () => expect(of('place')).toEqual(['/sales/people']));
	it('a project: its page', () => expect(of('project')).toEqual(['/projects/p1']));
	it('a prospect: the company page', () => expect(of('sales-company')).toEqual(['/companies/c1']));
	it('a client company: the company page', () => expect(of('client-company')).toEqual(['/companies/c2']));
	it('a person in sales: their page', () => expect(of('person')).toEqual(['/sales/people/h1']));
	it('a studio person: their page in Settings > Staff', () => expect(of('staff')).toEqual(['/settings/people/s1/data']));
	it('escapes an id', () => expect(hrefOf({ ...rows[1], id: 'a/b' })).toBe('/projects/a%2Fb'));
});

describe('bestRow: the row Enter opens before the arrows move', () => {
	it('is the first row whose name, or a word of it, starts with what was typed', () => {
		// A rep typing "ani": the page Companies has it only inside a word (weak, so not listed).
		const rows = flat({ ...NO_RESULTS, people: result.people }, placesOf(rep, 'ani'));
		expect(rows.map((r) => r.name)).toEqual(['Anita Rao']);
		expect(bestRow(rows, 'ani')).toBe(0);
		expect(bestRow(rows, 'rao')).toBe(0);
	});
	it('else the first row', () => {
		expect(bestRow(flat(result, []), 'umen')).toBe(0);
		expect(bestRow([], 'x')).toBe(-1);
	});
});

describe('countWords: what is announced', () => {
	it('counts the rows', () => {
		expect(countWords(0)).toBe('No results');
		expect(countWords(1)).toBe('1 result');
		expect(countWords(5)).toBe('5 results');
	});
});

describe('findKey: Ctrl K and Cmd K, never from a text field', () => {
	const key = (over: Partial<Parameters<typeof findKey>[0]> = {}) =>
		findKey({ key: 'k', ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, target: null, ...over });
	const field = (tagName: string, isContentEditable = false) => ({ tagName, isContentEditable });
	it('opens on Ctrl K and Cmd K', () => {
		expect(key()).toBe(true);
		expect(key({ key: 'K' })).toBe(true);
		expect(key({ ctrlKey: false, metaKey: true })).toBe(true);
		expect(key({ target: field('BUTTON') })).toBe(true);
	});
	it('by the physical key too, on a layout where K types another letter', () => {
		expect(key({ key: 'л', code: 'KeyK' })).toBe(true);
		expect(key({ key: 'л', code: 'KeyK', target: field('INPUT') })).toBe(false);
	});
	it('not on K alone, or with Alt or Shift', () => {
		expect(key({ ctrlKey: false })).toBe(false);
		expect(key({ altKey: true })).toBe(false);
		expect(key({ shiftKey: true })).toBe(false);
		expect(key({ key: 'j' })).toBe(false);
	});
	it('not while the caret is in an input, a text area, a select or editable text', () => {
		for (const t of ['INPUT', 'TEXTAREA', 'SELECT']) expect(key({ target: field(t) })).toBe(false);
		expect(key({ target: field('DIV', true) })).toBe(false);
	});
});

describe('finder: asks after a pause, and an older answer never replaces a newer one', () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	function setup() {
		const asked: { q: string; resolve: (r: FindResults) => void; reject: (e: unknown) => void }[] = [];
		const answers: FindAnswer[] = [];
		const f = finder(
			(q) => new Promise<FindResults>((resolve, reject) => asked.push({ q, resolve, reject })),
			(a) => answers.push(a)
		);
		return { f, asked, answers };
	}
	const one = (name: string): FindResults => ({ ...NO_RESULTS, people: [{ id: name, name, status_label: 'New lead' }] });

	it('asks once typing pauses for 150 ms, with what was typed last', async () => {
		const { f, asked } = setup();
		f.type('an');
		await vi.advanceTimersByTimeAsync(FIND_DELAY - 1);
		f.type('ani');
		await vi.advanceTimersByTimeAsync(FIND_DELAY - 1);
		expect(asked).toEqual([]);
		await vi.advanceTimersByTimeAsync(1);
		expect(asked.map((a) => a.q)).toEqual(['ani']);
	});

	it('never asks under two letters, and says so at once', async () => {
		const { f, asked, answers } = setup();
		f.type('a');
		await vi.advanceTimersByTimeAsync(FIND_DELAY * 2);
		expect(asked).toEqual([]);
		expect(answers).toEqual([{ q: 'a', state: 'idle', results: NO_RESULTS }]);
	});

	it('drops a stale answer that comes after the newer one', async () => {
		const { f, asked, answers } = setup();
		f.type('an');
		await vi.advanceTimersByTimeAsync(FIND_DELAY);
		f.type('ani');
		await vi.advanceTimersByTimeAsync(FIND_DELAY);
		expect(asked.map((a) => a.q)).toEqual(['an', 'ani']);
		asked[1].resolve(one('Anita Rao'));
		await vi.advanceTimersByTimeAsync(0);
		asked[0].resolve(one('Anand Old'));
		await vi.advanceTimersByTimeAsync(0);
		expect(answers.map((a) => [a.q, a.results.people[0]?.name])).toEqual([['ani', 'Anita Rao']]);
	});

	it('drops a stale answer that comes while the newer one is on its way, and a stale failure', async () => {
		const { f, asked, answers } = setup();
		f.type('an');
		await vi.advanceTimersByTimeAsync(FIND_DELAY);
		f.type('ani');
		asked[0].resolve(one('Anand Old'));
		await vi.advanceTimersByTimeAsync(0);
		expect(answers).toEqual([]);
		await vi.advanceTimersByTimeAsync(FIND_DELAY);
		f.type('anit');
		asked[1].reject(new Error('offline'));
		await vi.advanceTimersByTimeAsync(0);
		expect(answers).toEqual([]);
	});

	it('says a failed request failed', async () => {
		const { f, asked, answers } = setup();
		f.type('ani');
		await vi.advanceTimersByTimeAsync(FIND_DELAY);
		asked[0].reject(new Error('offline'));
		await vi.advanceTimersByTimeAsync(0);
		expect(answers).toEqual([{ q: 'ani', state: 'failed', results: NO_RESULTS }]);
	});

	it('stops: nothing more is asked or answered', async () => {
		const { f, asked, answers } = setup();
		f.type('ani');
		f.stop();
		await vi.advanceTimersByTimeAsync(FIND_DELAY);
		expect(asked).toEqual([]);
		expect(answers).toEqual([]);
	});
});

describe('projects that read alike (UI audit 23 Dec, no. 53)', () => {
	const r: FindResults = {
		...NO_RESULTS,
		projects: [
			{ id: 'a1', name: 'Alpha', company: 'Kestrel Films', code: 'A1' },
			{ id: 'a2', name: 'alpha ', company: 'Kestrel Films', code: 'A2' },
			{ id: 'a3', name: 'Alpha', company: 'Lumen Studios', code: 'A3' }
		]
	};
	it('finds the same name at the same company only', () => {
		expect(twinProjects(r)).toEqual(['a1', 'a2']);
		expect(twinProjects({ ...NO_RESULTS, projects: [r.projects[0], r.projects[2]] })).toEqual([]);
	});
	it('names them by the day each was started, as the Projects list does', () => {
		const out = withStarted(r, { a1: '2026-11-23', a2: '2026-12-23' }, '2026-12-24');
		expect(out.projects.map((p) => p.name)).toEqual(['Alpha (started Mon 23 Nov)', 'alpha (started Wed 23 Dec)', 'Alpha']);
	});
});
