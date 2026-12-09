import { describe, expect, it } from 'vitest';
import { cutLabel, per100, query, rangeOk, rate, talk } from './numbers';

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
});
