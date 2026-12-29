import { describe, expect, it } from 'vitest';
import { daysLabel, reportSections, rowGroups, COLUMNS, HELP, cells, countLine, cutLabel, groupName, isoWeekMonday, per100, query, rangeOk, rate, rowLabel, shortDay, startsLine, talk, showsTalk } from './numbers';
import { KEY_COLUMNS, availableColumns } from './numbers';

const row = (over: Record<string, unknown> = {}) =>
	({ key: 'k', label: 'K', dials: 10, people_called: 8, pickups: 2, pickup_rate: 0.2, talk_minutes: 5, meetings: 1, discovery_done: 0, onboarded: 0, not_going_ahead: 0, ...over }) as never;

describe('the numbers page', () => {
	it('puts every filter in the query, for the table and the CSV alike', () => {
		expect(query({ from: '2026-11-01', to: '2026-11-30', by: 'rep' })).toBe('from=2026-11-01&to=2026-11-30&by=rep');
		expect(query({ from: 'a', to: 'b', by: 'week', repId: 'r1' })).toContain('rep_id=r1');
		expect(cutLabel('list')).toBe('Import list');
	});

	it('formats the cells', () => {
		expect(rate(row())).toBe('20%');
		expect(rate(row({ dials: 0 }))).toBe('–');
		expect(talk(42)).toBe('42 min');
		expect(talk(65)).toBe('1 h 05 min');
		expect(per100(row({ per_100_people: { pickups: 5, meetings: 1.5 } }))).toBe('5.0 pick-ups, 1.5 meetings');
		expect(per100(row())).toBe('');
	});

	it('accepts a range of up to 400 days', () => {
		expect(rangeOk('2026-01-01', '2027-02-04')).toBe(true);
		expect(rangeOk('2026-01-01', '2027-02-05')).toBe(false);
		expect(rangeOk('2026-02-01', '2026-01-01')).toBe(false);
		expect(rangeOk('', '2026-01-01')).toBe(false);
	});

	it('labels every number, in the total as in the rows', () => {
		// At phone width each row is a card and a number carries its label (QA I6).
		const labels = COLUMNS.map((c) => c.label);
		expect(labels).toEqual(['Calls', 'People called', 'Pick-ups', 'Pick-up rate', 'Talk time', 'Meetings', 'Discovery calls', 'Onboarded', 'Not going ahead', 'Emails sent']);
		const total = cells(row({ dials: 4, people_called: 1, pickups: 0, pickup_rate: 0, talk_minutes: 0 }));
		expect(total.map((c) => c.label)).toEqual(labels);
		expect(total.slice(0, 5).map((c) => c.value)).toEqual(['4', '1', '0', '0%', '0 min']);
		expect(cells(row({ dials: 0 }))[3]).toEqual({ label: 'Pick-up rate', value: '–', key: true });
	});
});

describe('header words are explained on hover (UI review finding 13)', () => {
	it('explains every number column, the two hard ones in plain words', () => {
		// Review 7.3: the rate is answered calls out of calls made (the old words were wrong);
		// D3: a close's status is its reason.
		expect(HELP['Pick-up rate']).toBe('Answered calls out of all calls made');
		expect(HELP['Not going ahead']).toBe('Leads closed after a meeting; the closed status is the reason');
		for (const c of COLUMNS) expect(HELP[c.label], c.label).toBeTruthy();
	});
});

describe('the count over the table', () => {
	it('counts the rows by what they are', () => {
		expect(countLine('week', 8)).toBe('8 weeks');
		expect(countLine('rep', 1)).toBe('1 rep');
		expect(countLine('list', 2)).toBe('2 import lists');
		expect(countLine('country', 3)).toBe('3 countries');
		expect(countLine('segment', 0)).toBe('0 segments');
	});
	it('names the table over its count like every list: the plural, first letter up', () => {
		expect(['week', 'rep', 'list', 'segment', 'country'].map((b) => groupName(b as never))).toEqual(['Weeks', 'Reps', 'Import lists', 'Segments', 'Countries']);
	});
});

describe('plain week labels and the key columns (screen review 09, Numbers 2 and 3)', () => {
	it('turns_an_iso_week_into_week_of_its_monday', () => {
		expect(isoWeekMonday('2026-W50')).toBe('2026-12-07');
		expect(isoWeekMonday('2026-W01')).toBe('2025-12-29');
		expect(isoWeekMonday('2027-W01')).toBe('2027-01-04');
		expect(isoWeekMonday('Ravi Rep')).toBeNull();
		expect(rowLabel('week', { label: '2026-W50' })).toBe('Week of 7 Dec');
		expect(rowLabel('rep', { label: 'Ravi Rep' })).toBe('Ravi Rep');
		expect(rowLabel('week', { label: 'odd' })).toBe('odd');
		expect(shortDay('2026-12-07')).toBe('7 Dec');
	});
	it('says_when_the_data_starts_after_the_first_day_asked_for', () => {
		expect(startsLine('week', '2026-11-14', [{ label: '2026-W50' }])).toBe('The first calls in these days are in the week of 7 Dec.');
		expect(startsLine('week', '2026-12-01', [{ label: '2026-W50' }])).toBe('');
		expect(startsLine('rep', '2026-11-14', [{ label: '2026-W50' }])).toBe('');
		expect(startsLine('week', '2026-11-14', [])).toBe('');
		expect(startsLine('rep', '2026-11-14', [], '2026-12-07')).toBe('No calls before 7 Dec.');
		expect(startsLine('rep', '2026-12-07', [], '2026-12-07')).toBe('');
	});
	it('calls_a_call_a_call_and_marks_four_key_columns', () => {
		expect(COLUMNS.filter((c) => c.key).map((c) => c.label)).toEqual(['Calls', 'Pick-ups', 'Pick-up rate', 'Meetings']);
		expect(cells(row()).filter((c) => c.key)).toHaveLength(4);
		expect(Object.keys(HELP)).not.toContain('Dials');
	});
});

describe('numbers by market', () => {
	const rows = [row({ key: 'a' }), row({ key: 'b' }), row({ key: 'c' })];
	const sections = [
		{ label: 'India', market: 'india', keys: ['a'], totals: row({ label: 'India total' }) },
		{ label: 'International', market: 'international', keys: ['b'], totals: row({ label: 'International total' }) }
	] as never;
	it('groups the rep rows by section, leaving none out', () => {
		expect(rowGroups(rows, sections).map((g) => [g.section?.label ?? null, g.rows.map((r) => r.key)])).toEqual([
			['India', ['a']],
			['International', ['b']],
			[null, ['c']]
		]);
		expect(rowGroups(rows, [])).toEqual([{ section: null, rows }]);
		expect(reportSections(rows, sections).map((s) => s.label)).toEqual(['India', 'International']);
	});
	it("lists each section's own rows: a rep's numbers on that market's leads", () => {
		const both = [
			{ label: 'India', market: 'india', keys: ['a'], rows: [row({ key: 'a', dials: 3 })], totals: row({ label: 'India total' }) },
			{ label: 'International', market: 'international', keys: ['a', 'b'], rows: [row({ key: 'a', dials: 1 }), row({ key: 'b', dials: 2 })], totals: row({ label: 'International total' }) }
		] as never;
		const g = rowGroups(rows, both);
		expect(g.map((x) => [x.section?.label ?? null, x.rows.map((r) => `${r.key}:${r.dials}`)])).toEqual([
			['India', ['a:3']],
			['International', ['a:1', 'b:2']],
			[null, ['c:' + (rows[2] as { dials: number }).dials]]
		]);
		expect(reportSections(rows, both)[1].rows.map((r: { dials: number }) => r.dials)).toEqual([1, 2]);
		// By week too, each row named as the table names it.
		const weeks = [{ label: 'India', market: 'india', keys: ['2026-W50'], rows: [row({ key: '2026-W50', label: '2026-W50' })], totals: row({ label: 'India total' }) }] as never;
		expect(reportSections([], weeks, 'week')[0].rows.map((r: { label: string }) => r.label)).toEqual(['Week of 7 Dec']);
	});
	it('puts the market in the query and names the days', () => {
		expect(query({ from: 'a', to: 'b', by: 'rep', market: 'india' })).toContain('market=india');
		expect(query({ from: 'a', to: 'b', by: 'rep', market: '' })).not.toContain('market');
		expect(daysLabel('2026-12-07', '2026-12-07')).toBe('7 Dec');
		expect(daysLabel('2026-12-07', '2026-12-13')).toBe('7 Dec to 13 Dec');
	});
});

describe('showsTalk', () => {
	it('hides the talk tiles with portal calling off and no talk time recorded', () => {
		expect(showsTalk(false, { talk_s: 0, timed: 0 })).toBe(false);
		expect(showsTalk(undefined, { talk_s: 0, timed: 0 })).toBe(false);
		expect(showsTalk(true, { talk_s: 0, timed: 0 })).toBe(true);
		expect(showsTalk(false, { talk_s: 90, timed: 1 })).toBe(true);
	});
});

describe('the columns to choose from (29 Dec)', () => {
	it('starts with the four that judge a rep', () => {
		expect(KEY_COLUMNS).toEqual(['Calls', 'Pick-ups', 'Pick-up rate', 'Meetings']);
	});

	it('has no Talk time while portal calling is off and none is recorded', () => {
		const has = (on: boolean, minutes: number) => availableColumns(on, [{ talk_minutes: minutes }]).some((c) => c.label === 'Talk time');
		expect(has(false, 0)).toBe(false);
		expect(has(true, 0)).toBe(true);
		expect(has(false, 3)).toBe(true);
	});
});
