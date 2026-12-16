import { describe, expect, it } from 'vitest';
import { fromForm, toForm } from './settings';

const server = {
	board: { pickup_ratio: 0.5, pickup_days: 3, pickup_min_dials: 60, late_follow_ups: 5, fresh_days: 5 },
	lost_reasons: ['Budget', 'Timing']
};

describe('the lead settings form', () => {
	// D3: the reasons for closing are the closed statuses now, and "Waiting for" has its own page,
	// so this form (Flags and warnings) holds the board's rules alone.
	it('shows the share in percent, and Behind on calls (7.1) at 70 until it is set', () => {
		const f = toForm(server as never);
		expect(f.pickupPercent).toBe(50);
		expect(f.callsBehind).toBe(70);
		expect(toForm({ ...server, board: { ...server.board, calls_behind_percent: 60 } } as never).callsBehind).toBe(60);
		expect('reasons' in f).toBe(false);
	});

	it('sends back what the server keeps, and empty lists that leave the saved ones as they are', () => {
		const f = { ...toForm(server as never), pickupPercent: 40, callsBehind: 55 };
		const out = fromForm(f);
		expect(out.board.pickup_ratio).toBeCloseTo(0.4);
		expect(out.board.calls_behind_percent).toBe(55);
		expect(out.lost_reasons).toEqual([]);
		expect(out.waiting_for).toEqual([]);
	});
});
