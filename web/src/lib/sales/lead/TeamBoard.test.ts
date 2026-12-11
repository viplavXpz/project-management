import { describe, expect, it, vi } from 'vitest';
import { calledText, checkKind, checkText, lateListHref, makeThrottle, percent, repColumns, repHref } from './board';

const rep = (over: Partial<Parameters<typeof checkText>[0]> = {}) => ({ flags: [], away_today: false, ...over });

describe('the Check column', () => {
	it('says On track with no flag', () => {
		expect(checkText(rep())).toBe('On track');
		expect(checkKind(rep())).toBe('done');
	});

	it('names each flag in words', () => {
		expect(checkText(rep({ flags: ['pickup_far_below_team'] }))).toBe('Pick-up far below team');
		expect(checkText(rep({ flags: ['behind_on_follow_ups'] }))).toBe('Behind on follow-ups');
		expect(checkKind(rep({ flags: ['behind_on_follow_ups'] }))).toBe('at_risk');
	});

	it('joins both flags in one sentence', () => {
		expect(checkText(rep({ flags: ['pickup_far_below_team', 'behind_on_follow_ups'] }))).toBe(
			'Pick-up far below team, behind on follow-ups'
		);
	});

	it('shows an away rep as Away today', () => {
		expect(checkText(rep({ away_today: true }))).toBe('Away today');
		expect(checkKind(rep({ away_today: true }))).toBe('neutral');
	});
});

describe('the other cells', () => {
	it('reads "called of target", percentages and the link', () => {
		expect(calledText({ called_today: 41, target: 50 })).toBe('41 of 50');
		expect(percent(0.1166)).toBe('12%');
		expect(percent(0, 0)).toBe('–');
		expect(repHref({ rep_id: 'abc' })).toBe('/sales/today?rep=abc');
	});
});

describe('refetching on live hints', () => {
	it('runs at once, then at most once in the wait', () => {
		let now = 0;
		const timers: { at: number; f: () => void }[] = [];
		const fn = vi.fn();
		const hint = makeThrottle(fn, 10_000, {
			now: () => now,
			setTimeout: (f, ms) => timers.push({ at: now + ms, f })
		});
		hint();
		expect(fn).toHaveBeenCalledTimes(1);
		now = 3000;
		hint();
		hint();
		hint();
		expect(fn).toHaveBeenCalledTimes(1);
		expect(timers).toHaveLength(1);
		now = 10_000;
		timers[0].f();
		expect(fn).toHaveBeenCalledTimes(2);
		now = 25_000;
		hint();
		expect(fn).toHaveBeenCalledTimes(3);
	});
});

describe('a row of the team list (UI review finding 14)', () => {
	const r = { called_today: 18, target: 50, pickup_rate_3d: 0.1166, meetings_week: 2 };

	it('has_the_numbers_in_columns_called_pick_up_and_meetings', () => {
		expect(repColumns(r)).toEqual({ called: '18 of 50', pickup: '12%', meetings: '2' });
	});

	it('a_rate_of_nothing_reads_0_percent', () => {
		expect(repColumns({ ...r, called_today: 0, pickup_rate_3d: 0 }).pickup).toBe('0%');
	});

	it('behind_on_follow_ups_leads_to_that_reps_late_list', () => {
		expect(lateListHref({ rep_id: 'abc' })).toBe('/sales/people?owner_id=abc&follow_up=late');
	});
});
