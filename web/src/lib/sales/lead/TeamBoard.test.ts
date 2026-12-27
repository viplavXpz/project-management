import { describe, expect, it, vi } from 'vitest';
import { render } from 'svelte/server';
import Meter, { meterPercent } from '$lib/ui/Meter.svelte';
import { closesLine, dialsLine, peopleLine, unansweredLine, groupByMarket, misfitLine, outsidePrefsLine, poolLine, poolsInOrder, sdrsWithoutMarket, calledPercent, calledText, checkKind, checkReason, lastCallText, checkText, lateListHref, makeThrottle, percent, repColumns, repHref } from './board';

const rep = (over: Partial<Parameters<typeof checkText>[0]> = {}) => ({ flags: [], away_today: false, ...over });

describe('the Check column', () => {
	it('says On track with no flag', () => {
		expect(checkText(rep())).toBe('On track');
		expect(checkKind(rep())).toBe('done');
	});

	it('names each flag in words', () => {
		expect(checkText(rep({ flags: ['pickup_far_below_team'] }))).toBe('Pick-up rate far below team');
		expect(checkText(rep({ flags: ['behind_on_follow_ups'] }))).toBe('Behind on next actions');
		expect(checkKind(rep({ flags: ['behind_on_follow_ups'] }))).toBe('at_risk');
	});

	it('joins both flags in one sentence', () => {
		expect(checkText(rep({ flags: ['pickup_far_below_team', 'behind_on_follow_ups'] }))).toBe(
			'Pick-up rate far below team, behind on next actions'
		);
	});

	it('shows an away rep as Away today', () => {
		expect(checkText(rep({ away_today: true }))).toBe('Away today');
		expect(checkKind(rep({ away_today: true }))).toBe('neutral');
	});
});

describe('the other cells', () => {
	it('reads "called of target", percentages and the link', () => {
		expect(calledText({ dials_today: 41, target: 50 })).toBe('41 of 50');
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
	const r = { dials_today: 18, target: 50, pickup_rate_3d: 0.1166, meetings_week: 2 };

	it('has_the_numbers_in_columns_called_pick_up_and_meetings', () => {
		expect(repColumns(r)).toEqual({ called: '18 of 50', pickup: '12%', meetings: '2' });
	});

	it('a_rate_of_nothing_reads_0_percent', () => {
		expect(repColumns({ ...r, dials_today: 0, pickup_rate_3d: 0 }).pickup).toBe('0%');
	});

	it('behind_on_follow_ups_leads_to_that_reps_late_list', () => {
		expect(lateListHref({ rep_id: 'abc' })).toBe('/sales/people?owner_id=abc&follow_up=late');
	});
});

describe('the Check column says why (screen review 09, Team 1)', () => {
	const base = { flags: [], away_today: false, pickup_rate_3d: 0.12, team_pickup_rate_3d: 0.4, late_follow_ups: 3, called_today: 0, target: 50, dials_today: 0 } as Parameters<typeof checkReason>[0];
	it('does_not_say_on_track_of_a_rep_who_has_not_called', () => {
		expect(checkText({ flags: [], away_today: false, dials_today: 0 })).toBe('Nothing flagged');
		expect(checkKind({ flags: [], away_today: false, dials_today: 0 })).toBe('neutral');
		expect(checkText({ flags: [], away_today: false, dials_today: 7 })).toBe('On track');
		expect(checkReason(base)).toBe('No calls yet today');
	});
	it('writes_the_numbers_behind_a_flag', () => {
		expect(checkReason({ ...base, flags: ['pickup_far_below_team', 'behind_on_follow_ups'] as never, dials_today: 9 })).toBe("Pick-up rate 12% against the team's 40%. 3 late next actions");
	});
	it('uses_the_expected_count_when_the_server_gives_it', () => {
		expect(checkReason({ ...base, dials_today: 12, expected_called_by_now: 40 })).toBe('12 of 50 calls, 40 expected by now');
	});
	it('draws_the_bar_and_the_last_call', () => {
		expect(calledPercent({ dials_today: 12, target: 50 })).toBe(24);
		expect(calledPercent({ dials_today: 80, target: 50 })).toBe(100);
		expect(calledPercent({ dials_today: 1, target: 0 })).toBe(0);
		const now = new Date('2026-12-01T12:00:00Z');
		expect(lastCallText('2026-12-01T11:48:00Z', now)).toBe('12 min ago');
		expect(lastCallText('2026-11-30T09:00:00Z', now)).toBe('yesterday');
		expect(lastCallText(null, now)).toBe('');
	});
});

describe('the board by market', () => {
	const reps = [
		{ name: 'Ravi', market: 'india' as const, is_lead: false },
		{ name: 'Tom', market: 'international' as const, is_lead: false },
		{ name: 'Lata', market: null, is_lead: true },
		{ name: 'Rina', market: 'india' as const, is_lead: false },
		{ name: 'New', market: null, is_lead: false }
	];

	it('groups India, International, then no market, keeping the order inside', () => {
		expect(groupByMarket(reps).map((g) => [g.label, g.reps.map((r) => r.name)])).toEqual([
			['India', ['Ravi', 'Rina']],
			['International', ['Tom']],
			['No market', ['Lata', 'New']]
		]);
		expect(groupByMarket(reps.slice(0, 1))).toHaveLength(1);
	});

	it('warns only about SDRs with no market', () => {
		expect(sdrsWithoutMarket(reps).map((r) => r.name)).toEqual(['New']);
	});

	it('counts the leads outside their market', () => {
		expect(misfitLine(1)).toBe('1 lead has a number or country outside its market.');
		expect(misfitLine(12)).toBe('12 leads have a number or country outside their market.');
	});
});

describe("each market's fresh pool", () => {
	it('is said in market order, with what its SDRs are given a day', () => {
		const pools = [
			{ market: 'international' as const, left: 12, daily_target: 20 },
			{ market: 'india' as const, left: 240, daily_target: 60 }
		];
		expect(poolsInOrder(pools).map(poolLine)).toEqual(['India: 240 fresh leads, 60 a day', 'International: 12 fresh leads, 20 a day']);
		expect(poolLine({ market: 'india', left: 1, daily_target: 0 })).toBe('India: 1 fresh lead');
		expect(poolsInOrder(undefined)).toEqual([]);
	});
});

describe('Lead preferences outside the market', () => {
	it('are counted and named for the sales manager', () => {
		expect(outsidePrefsLine([{ name: 'Ravi Rep' }, { name: 'Rina Rep' }])).toBe('2 SDRs have Lead preferences outside their market: Ravi Rep, Rina Rep');
		expect(outsidePrefsLine([{ name: 'Ravi Rep' }])).toBe('1 SDR has Lead preferences outside their market: Ravi Rep');
		expect(outsidePrefsLine([])).toBe('');
		expect(outsidePrefsLine(undefined)).toBe('');
	});
});

describe('the board says how calls were made and what was closed (23 Dec audit)', () => {
	// "With the Call button", not "via the portal": with the portal's calling off, "portal" read
	// as its dialler (round 4, ui).
	it('splits today’s calls into logged by hand and with the Call button (D11)', () => {
		expect(dialsLine({ dials_today: 14, dials_by_hand_today: 12, dials_via_portal_today: 2 })).toBe('14 calls today: 12 logged by hand, 2 with the Call button');
		expect(dialsLine({ dials_today: 1, dials_by_hand_today: 1, dials_via_portal_today: 0 })).toBe('1 call today: 1 logged by hand, 0 with the Call button');
		// 14 presses of Call from my phone are 14 with the Call button, not 14 logged by hand
		// (round 5, sdr #2: the server counts a press by its key).
		expect(dialsLine({ dials_today: 14, dials_by_hand_today: 0, dials_via_portal_today: 14 })).toBe('14 calls today: 0 logged by hand, 14 with the Call button');
		expect(dialsLine({ dials_today: 0, dials_by_hand_today: 0, dials_via_portal_today: 0 })).toBe('');
		// An older server: nothing said.
		expect(dialsLine({ dials_today: 5 })).toBe('');
	});

	it('counts the leads a rep closed for no number this week (D13)', () => {
		expect(closesLine({ no_number_closes_week: 2 })).toBe('2 leads closed this week for no number');
		expect(closesLine({ no_number_closes_week: 1 })).toBe('1 lead closed this week for no number');
		expect(closesLine({ no_number_closes_week: 0 })).toBe('');
		expect(closesLine({})).toBe('');
	});

	it('counts the rep’s qualified leads whose calls all went unanswered (sdr #5)', () => {
		expect(unansweredLine({ qualified_unanswered: 3 })).toBe('3 qualified leads with every call unanswered');
		expect(unansweredLine({ qualified_unanswered: 1 })).toBe('1 qualified lead with every call unanswered');
		expect(unansweredLine({ qualified_unanswered: 0 })).toBe('');
		expect(unansweredLine({})).toBe('');
	});
});

describe('the calls meter (round 5, ui M9: one meter on Today, the board and My numbers)', () => {
	it('fills by the goal, never past the end, and none with no goal', () => {
		expect(meterPercent(18, 50)).toBe(36);
		expect(meterPercent(60, 50)).toBe(100);
		expect(meterPercent(0, 50)).toBe(0);
		expect(meterPercent(5, 0)).toBe(0);
	});

	it('is a meter with its numbers, and a low count still fills a bar', () => {
		const { body } = render(Meter, { props: { value: 2, max: 50, label: 'Called today', valuetext: '2 of 50 calls', testid: 'm' } });
		expect(body).toMatch(/role="meter"/);
		expect(body).toMatch(/aria-label="Called today"/);
		expect(body).toMatch(/aria-valuenow="2"/);
		expect(body).toMatch(/aria-valuemax="50"/);
		expect(body).toMatch(/aria-valuetext="2 of 50 calls"/);
		// The minimum fill (CSS) applies to any count above 0.
		expect(body).toMatch(/class="fill[^"]* some"/);
		const none = render(Meter, { props: { value: 0, max: 50, label: 'Called today' } }).body;
		expect(none).not.toMatch(/\bsome\b/);
	});

	it('keeps its value inside the range and marks where expected by now falls', () => {
		const { body } = render(Meter, { props: { value: 70, max: 50, label: 'Called today', expected: 40 } });
		expect(body).toMatch(/aria-valuenow="50"/);
		expect(body).toMatch(/class="expected[^"]*" title="Expected by now" style="left: 40%;"/);
		expect(render(Meter, { props: { value: 1, max: 50, label: 'x' } }).body).not.toMatch(/expected/);
	});
});

describe('the Called column counts calls against the calls target (round 6, 2.2)', () => {
	// 30 counted calls to 12 people: "30 of 50", the bar at 60%, and the people in words apart.
	const rep = { dials_today: 30, called_today: 12, target: 50, pickup_rate_3d: 0.2, meetings_week: 0 };

	it('says and draws the calls made, as Today and My numbers do', () => {
		expect(repColumns(rep).called).toBe('30 of 50');
		expect(calledText(rep)).toBe('30 of 50');
		expect(calledPercent(rep)).toBe(60);
	});

	it('says the people called apart, in words only', () => {
		expect(peopleLine(rep)).toBe('12 people called');
		expect(peopleLine({ called_today: 1 })).toBe('1 person called');
		expect(peopleLine({ called_today: 0 })).toBe('');
		expect(peopleLine({})).toBe('');
	});

	it('says nothing of the people when they are as many as the calls (round 7, 3.4)', () => {
		expect(peopleLine({ dials_today: 3, called_today: 3 })).toBe('');
		expect(peopleLine({ dials_today: 4, called_today: 3 })).toBe('3 people called');
	});

	it('judges "expected by now" by the calls made, not the people', () => {
		const flagless = { flags: [], away_today: false, expected_called_by_now: 20 };
		expect(checkText({ ...flagless, dials_today: 30 })).toBe('On track');
		expect(checkText({ ...flagless, dials_today: 12 })).toBe('A little behind');
	});
});
