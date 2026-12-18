import { describe, expect, it } from 'vitest';
import { statusTone, type StatusKind } from './icons';

describe('statusTone', () => {
	it('maps_each_kind_to_its_colour', () => {
		const expected: Record<StatusKind, string> = {
			late: 'red',
			at_risk: 'amber',
			on_hold: 'amber',
			with_client: 'blue',
			done: 'green',
			in_progress: 'blue',
			not_started: 'grey',
			neutral: 'grey'
		};
		for (const [kind, tone] of Object.entries(expected)) expect(statusTone(kind as StatusKind), kind).toBe(tone);
	});
});
