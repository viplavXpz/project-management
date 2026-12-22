import { describe, expect, it } from 'vitest';
import { roundHistoryLine, roundsUsedLine, type RoundLineRow } from './round-lines';

describe('round_lines_table', () => {
	const base: RoundLineRow = {
		number: 2,
		sent_by: { side: 'client', name: 'Asha Rao' },
		arrived_on: '2026-12-04',
		feedback_due_on: '2026-12-02',
		comment_count: 9,
		approved_count: 1,
		counted: true,
		extra: false
	};

	it('reads a client round for both audiences', () => {
		// P-6: lateness is the studio's information, never the client's.
		expect(roundHistoryLine(base, 'client')).toBe(
			'Round 2, sent by Asha Rao, Fri 4 Dec, 9 comments, 1 item approved, counted'
		);
		expect(roundHistoryLine(base, 'studio')).toBe(
			'Round 2, sent by Asha Rao, Fri 4 Dec (2 days late), 9 comments, 1 item approved, counted'
		);
		expect(roundHistoryLine({ ...base, feedback_due_on: '2026-12-05', approved_count: 0, comment_count: 1 }, 'studio')).toBe(
			'Round 2, sent by Asha Rao, Fri 4 Dec, 1 comment, counted'
		);
	});

	it('reads recorded rounds per audience', () => {
		const recorded: RoundLineRow = {
			...base,
			number: 1,
			feedback_due_on: null,
			approved_count: 0,
			arrived_on: '2026-12-02',
			sent_by: { side: 'studio' },
			on_behalf: { via: 'call', agreed_on: '2026-12-02', note: 'x' }
		};
		expect(roundHistoryLine(recorded, 'client')).toBe(
			'Round 1, added by the studio, agreed on a call, 2 Dec, 9 comments, counted'
		);
		expect(roundHistoryLine({ ...recorded, recorded_by: 'Lena' }, 'studio')).toBe(
			'Round 1, added by Lena, agreed on a call, 2 Dec, 9 comments, counted'
		);
	});

	it('reads rounds not counted and extra rounds', () => {
		expect(roundHistoryLine({ ...base, counted: false, not_counted_reason: 'Tiny fix' }, 'client')).toBe(
			"Round 2, sent by Asha Rao, Fri 4 Dec, 9 comments, 1 item approved, not counted (studio's call)"
		);
		expect(
			roundHistoryLine(
				{ ...base, extra: true, counted: false, extra_status: 'declined', not_counted_reason: 'Extra round not accepted: Out of scope' },
				'client'
			)
		).toBe(
			'Round 2, sent by Asha Rao, Fri 4 Dec, 9 comments, 1 item approved, extra round not accepted: Out of scope'
		);
		expect(roundHistoryLine({ ...base, extra: true, extra_status: 'pending' }, 'studio')).toBe(
			'Round 2, sent by Asha Rao, Fri 4 Dec (2 days late), 9 comments, 1 item approved, extra round, waiting for a Lead Artist'
		);
		// P-4: the client reads who they wait for as "the studio's OK", never "a Lead Artist".
		expect(roundHistoryLine({ ...base, extra: true, extra_status: 'pending' }, 'client')).toBe(
			"Round 2, sent by Asha Rao, Fri 4 Dec, 9 comments, 1 item approved, extra round, waiting for the studio's OK"
		);
		expect(roundHistoryLine({ ...base, extra: true, extra_status: 'approved' }, 'client')).toBe(
			'Round 2, sent by Asha Rao, Fri 4 Dec, 9 comments, 1 item approved, extra round, counted'
		);
	});
});

describe('rounds_used_line', () => {
	it('shows used minus extra, so an extra round is not counted twice (P-7)', () => {
		expect(roundsUsedLine({ rounds_used: 1, round_limit: 3, extra_rounds: 0 })).toBe('Rounds used 1 of 3');
		// 4 rounds sent, 1 of them an approved extra round: 3 of 3 included + 1 extra.
		expect(roundsUsedLine({ rounds_used: 4, round_limit: 3, extra_rounds: 1 })).toBe('Rounds used 3 of 3 + 1 extra');
		expect(roundsUsedLine({ rounds_used: 5, round_limit: 3, extra_rounds: 2 })).toBe('Rounds used 3 of 3 + 2 extra');
		// A limit of 0: every round needs the studio's OK.
		expect(roundsUsedLine({ rounds_used: 2, round_limit: 0, extra_rounds: 2 })).toBe(
			"Rounds used 0, every feedback round needs the studio's OK"
		);
	});
	it('names each step when every review step has its rounds (0125)', () => {
		const p = {
			rounds_used: 3,
			round_limit: 2,
			extra_rounds: 1,
			round_mode: 'milestone',
			step_rounds: [{ milestone_id: 'm1', rounds_used: 3, extra_rounds: 1 }]
		};
		expect(roundsUsedLine(p, { m1: 'Look' })).toBe('Review rounds: 2 on each review milestone (Look 2 of 2 + 1 extra)');
		expect(roundsUsedLine({ ...p, step_rounds: [] })).toBe('Review rounds: 2 on each review milestone');
	});
});
