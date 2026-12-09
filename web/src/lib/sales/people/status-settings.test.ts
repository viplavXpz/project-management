import { describe, expect, it } from 'vitest';
import { add, canMakeQuick, codeFromName, editable, move, problem, putBody, quickCount } from './status-settings';
import type { StatusDef } from './types';

const def = (code: string, position: number, over: Partial<StatusDef> = {}): StatusDef => ({
	code,
	label: code,
	lane: 'working',
	needs_follow_up: false,
	quick_button: false,
	hidden: false,
	position,
	...over
});

const sample = () =>
	editable([
		def('CB', 2, { quick_button: true, needs_follow_up: true }),
		def('UNKNOWN', 0),
		def('NI', 11, { lane: 'closed', quick_button: true })
	]);

describe('status settings', () => {
	it('lists in position order and marks the built-in ones', () => {
		const l = sample();
		expect(l.map((s) => s.code)).toEqual(['UNKNOWN', 'CB', 'NI']);
		expect(l.every((s) => s.builtin)).toBe(true);
	});

	it('moves a status up and down, and stays put at the ends', () => {
		const l = sample();
		expect(move(l, 1, -1).map((s) => s.code)).toEqual(['CB', 'UNKNOWN', 'NI']);
		expect(move(l, 1, 1).map((s) => s.code)).toEqual(['UNKNOWN', 'NI', 'CB']);
		expect(move(l, 0, -1)).toBe(l);
		expect(move(l, 2, 1)).toBe(l);
	});

	it('allows at most six quick buttons', () => {
		const six = editable(
			['A', 'B', 'C', 'D', 'E', 'F', 'G'].map((c, i) => def(c, i, { quick_button: i < 6 }))
		);
		expect(quickCount(six)).toBe(6);
		expect(canMakeQuick(six, 'G')).toBe(false);
		expect(canMakeQuick(six, 'A')).toBe(true);
		expect(problem(six)).toBeNull();
		six[6].quick_button = true;
		expect(problem(six)).toContain('six');
	});

	it('makes a code from a name', () => {
		expect(codeFromName('Pilot running')).toBe('PILOT_RUNNING');
		expect(codeFromName('  3rd call ')).toBe('S_3RD_CALL');
		expect(codeFromName('!!!')).toBe('');
	});

	it('adds a custom status at the end, once', () => {
		const r = add(sample(), 'Pilot running', 'working');
		expect(r.ok && r.list.at(-1)).toMatchObject({ code: 'PILOT_RUNNING', builtin: false, lane: 'working' });
		expect(add(sample(), '', 'working')).toEqual({ ok: false, error: 'name' });
		expect(add(sample(), 'cb', 'working')).toEqual({ ok: false, error: 'taken' });
	});

	it('sends the order as the array order and leaves the lane of a built-in alone', () => {
		const body = putBody(move(sample(), 1, -1));
		expect(body.statuses.map((s) => s.code)).toEqual(['CB', 'UNKNOWN', 'NI']);
		expect(body.statuses[0].lane).toBeUndefined();
		const added = add(sample(), 'Pilot', 'meeting');
		expect(added.ok && putBody(added.list).statuses.at(-1)?.lane).toBe('meeting');
	});

	it('needs a name on every status', () => {
		const l = sample();
		l[0].label = '  ';
		expect(problem(l)).toContain('name');
	});
});
