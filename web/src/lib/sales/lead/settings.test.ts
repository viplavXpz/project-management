import { describe, expect, it } from 'vitest';
import { fromForm, toForm } from './settings';

const server = {
	board: { pickup_ratio: 0.5, pickup_days: 3, pickup_min_dials: 60, late_follow_ups: 5, fresh_days: 5 },
	lost_reasons: ['Budget', 'Timing']
};

describe('the lead settings form', () => {
	it('shows the share in percent and the reasons one per line', () => {
		const f = toForm(server as never);
		expect(f.pickupPercent).toBe(50);
		expect(f.reasons).toBe('Budget\nTiming');
	});

	it('sends back what the server keeps, without blank reasons', () => {
		const f = { ...toForm(server as never), pickupPercent: 40, reasons: ' Budget \n\n  \nPrice' };
		const out = fromForm(f);
		expect(out.board.pickup_ratio).toBeCloseTo(0.4);
		expect(out.lost_reasons).toEqual(['Budget', 'Price']);
	});
});
