import { describe, expect, it } from 'vitest';
import { DRAG_THRESHOLD, changeFromDrop, reduce, targetFromElements, type DragState } from './drag';
import { DAY_WIDTH, ZOOMS } from './types';

const grab = (mode: 'shift' | 'start' | 'end' = 'shift') =>
	({ type: 'press', x: 100, y: 50, mode, start: '2026-12-08', end: '2026-12-12', origin: 'person:a' }) as const;

function dragTo(mode: 'shift' | 'start' | 'end', dx: number, dw: number, target: { kind: 'row'; id: string } | { kind: 'tray' } | null = null): DragState {
	let s = reduce({ phase: 'idle' }, grab(mode));
	s = reduce(s, { type: 'move', x: 100 + dx, y: 50, dayWidth: dw, target });
	return s;
}

describe('drag state machine', () => {
	it('stays pressed under the threshold and starts dragging at it', () => {
		const pressed = reduce({ phase: 'idle' }, grab());
		expect(pressed.phase).toBe('pressed');
		const small = reduce(pressed, { type: 'move', x: 100 + DRAG_THRESHOLD - 1, y: 50, dayWidth: 32, target: null });
		expect(small.phase).toBe('pressed');
		const at = reduce(pressed, { type: 'move', x: 100 + DRAG_THRESHOLD, y: 50, dayWidth: 32, target: null });
		expect(at.phase).toBe('dragging');
	});

	it('a press released without dragging is not a drag', () => {
		const s = reduce(reduce({ phase: 'idle' }, grab()), { type: 'release' });
		expect(s.phase).toBe('idle');
	});

	it('snaps to whole days at every zoom', () => {
		for (const z of ZOOMS) {
			const dw = DAY_WIDTH[z];
			const s = dragTo('shift', dw * 3 + dw * 0.4, dw);
			expect(s.phase === 'dragging' && s.deltaDays).toBe(3);
			const back = dragTo('shift', -(dw * 2 + dw * 0.6), dw);
			expect(back.phase === 'dragging' && back.deltaDays).toBe(-3);
		}
	});

	it('Escape cancels, from pressed and from dragging', () => {
		expect(reduce(dragTo('shift', 200, 32), { type: 'escape' }).phase).toBe('cancelled');
		expect(reduce(reduce({ phase: 'idle' }, grab()), { type: 'escape' }).phase).toBe('cancelled');
	});

	it('release after dragging drops', () => {
		const s = reduce(dragTo('shift', 64, 32), { type: 'release' });
		expect(s.phase).toBe('dropped');
	});

	it('a mostly vertical press is a row change with no date change', () => {
		let s = reduce({ phase: 'idle' }, grab());
		s = reduce(s, { type: 'move', x: 101, y: 90, dayWidth: 32, target: { kind: 'row', id: 'person:b' } });
		expect(s.phase === 'dragging' && s.mode).toBe('row');
		expect(s.phase === 'dragging' && s.deltaDays).toBe(0);
	});
});

describe('what a drop asks for', () => {
	const bar = { start: '2026-12-08', end: '2026-12-12', people: ['a'], kind: 'task' as const };
	const drop = (s: DragState) => reduce(s, { type: 'release' });

	it('shift moves both ends', () => {
		const out = changeFromDrop(drop(dragTo('shift', 64, 32)), bar, 'person');
		expect(out).toEqual({ dates: { start: '2026-12-10', end: '2026-12-14' } });
	});

	it('the start handle moves only the start, never past the end', () => {
		expect(changeFromDrop(drop(dragTo('start', -64, 32)), bar, 'person')).toEqual({
			dates: { start: '2026-12-06', end: '2026-12-12' }
		});
		expect(changeFromDrop(drop(dragTo('start', 32 * 30, 32)), bar, 'person')).toEqual({
			dates: { start: '2026-12-12', end: '2026-12-12' }
		});
	});

	it('the end handle moves only the end, never before the start', () => {
		expect(changeFromDrop(drop(dragTo('end', 96, 32)), bar, 'person')).toEqual({
			dates: { start: '2026-12-08', end: '2026-12-15' }
		});
		expect(changeFromDrop(drop(dragTo('end', -32 * 30, 32)), bar, 'person')).toEqual({
			dates: { start: '2026-12-08', end: '2026-12-08' }
		});
	});

	it('a row change reassigns only by person, diagonal does both', () => {
		const to = { kind: 'row', id: 'person:b' } as const;
		expect(changeFromDrop(drop(dragTo('shift', 0, 32, to)), bar, 'person')).toBeNull();
		let s = reduce({ phase: 'idle' }, grab());
		s = reduce(s, { type: 'move', x: 101, y: 90, dayWidth: 32, target: to });
		expect(changeFromDrop(drop(s), bar, 'person')).toEqual({ assignee: { from: 'a', to: 'b' } });
		expect(changeFromDrop(drop(s), bar, 'project')).toBeNull();
		const both = dragTo('shift', 64, 32, to);
		expect(changeFromDrop(drop(both), bar, 'person')).toEqual({
			dates: { start: '2026-12-10', end: '2026-12-14' },
			assignee: { from: 'a', to: 'b' }
		});
		// The same row is not a reassignment.
		const same = dragTo('shift', 64, 32, { kind: 'row', id: 'person:a' });
		expect(changeFromDrop(drop(same), bar, 'person')).toEqual({ dates: { start: '2026-12-10', end: '2026-12-14' } });
	});

	it('the tray unassigns, and dragging from the tray assigns', () => {
		let s = reduce({ phase: 'idle' }, grab());
		s = reduce(s, { type: 'move', x: 101, y: 90, dayWidth: 32, target: { kind: 'tray' } });
		expect(changeFromDrop(drop(s), bar, 'person')).toEqual({ assignee: { from: 'a', to: null } });
		// From the tray: no origin row, no assignee.
		let t = reduce({ phase: 'idle' }, { ...grab(), origin: null });
		t = reduce(t, { type: 'move', x: 101, y: 90, dayWidth: 32, target: { kind: 'row', id: 'person:c' } });
		expect(changeFromDrop(drop(t), { ...bar, people: [] }, 'person')).toEqual({ assignee: { from: null, to: 'c' } });
		// Tray to tray is nothing.
		let u = reduce({ phase: 'idle' }, { ...grab(), origin: null });
		u = reduce(u, { type: 'move', x: 101, y: 90, dayWidth: 32, target: { kind: 'tray' } });
		expect(changeFromDrop(drop(u), { ...bar, people: [] }, 'person')).toBeNull();
	});

	it('nothing is asked for a cancelled or undropped drag', () => {
		expect(changeFromDrop({ phase: 'cancelled' }, bar, 'person')).toBeNull();
		expect(changeFromDrop(dragTo('shift', 64, 32), bar, 'person')).toBeNull();
	});
});

describe('targetAt', () => {
	// A tiny stand-in for the DOM: an element knows what `closest` finds above it.
	type Fake = { closest: (sel: string) => Fake | null; dataset: Record<string, string> };
	const el = (match: Record<string, Fake>): Fake => ({
		dataset: {},
		closest: (sel) => match[sel] ?? null
	});

	it('looks through the bar being dragged to the row under it', async () => {
		const { targetAt } = await import('./drag.svelte');
		const originRow: Fake = { dataset: { rowId: 'person:ravi' }, closest: () => null };
		const meeraRow: Fake = { dataset: { rowId: 'person:meera' }, closest: () => null };
		// The dragged bar sits on top, inside the row it started in.
		const dragged = el({ '[data-dragging]': {} as Fake, '[data-row-id]': originRow });
		const under = el({ '[data-row-id]': meeraRow });
		const prev = (globalThis as { document?: unknown }).document;
		(globalThis as { document?: unknown }).document = { elementsFromPoint: () => [dragged, under] };
		try {
			expect(targetAt(0, 0)).toEqual({ kind: 'row', id: 'person:meera' });
		} finally {
			(globalThis as { document?: unknown }).document = prev;
		}
	});
});

describe('dropping outside the grid cancels (QA-1)', () => {
	const bar = { start: '2026-12-08', end: '2026-12-12', people: ['a'], kind: 'task' as const };
	const outside = { kind: 'outside' } as const;

	// A stand-in for an element: `closest(selector)` answers the element when it is inside one.
	const el = (inside: Record<string, { dataset: Record<string, string> }>) => ({
		closest: (sel: string) => inside[sel] ?? null
	});
	const row = (id: string) => ({ '[data-row-id]': { dataset: { rowId: id } } });

	it('a drop on the header band, the name column or empty space is not a change', () => {
		for (const target of [outside]) {
			let s = reduce({ phase: 'idle' }, grab());
			s = reduce(s, { type: 'move', x: 100 + 64, y: 50, dayWidth: 32, target });
			expect(changeFromDrop(reduce(s, { type: 'release' }), bar, 'person')).toBeNull();
			expect(changeFromDrop(reduce(s, { type: 'release' }), bar, 'project')).toBeNull();
		}
	});

	it('the header band wins over the row scrolled under it', () => {
		const t = targetFromElements([el({ '[data-timeline-header]': { dataset: {} } }), el(row('person:x'))]);
		expect(t).toEqual(outside);
	});

	it('the name column is outside, though it sits inside its row', () => {
		const t = targetFromElements([el({ '[data-row-head]': { dataset: {} }, ...row('person:x') })]);
		expect(t).toEqual(outside);
	});

	it('below the rows (nothing but the page) is outside; a row and the tray are targets', () => {
		expect(targetFromElements([])).toEqual(outside);
		expect(targetFromElements([el({})])).toEqual(outside);
		expect(targetFromElements([el(row('person:x'))])).toEqual({ kind: 'row', id: 'person:x' });
		expect(targetFromElements([el({ '[data-tray-drop]': { dataset: {} } })])).toEqual({ kind: 'tray' });
	});

	it('looks through the bar being dragged', () => {
		const t = targetFromElements([el({ '[data-dragging]': { dataset: {} }, ...row('person:a') }), el(row('person:b'))]);
		expect(t).toEqual({ kind: 'row', id: 'person:b' });
	});

	it('a bar that cannot be given to someone else never reassigns, whatever row it lands on', () => {
		let s = reduce({ phase: 'idle' }, grab());
		s = reduce(s, { type: 'move', x: 101, y: 90, dayWidth: 32, target: { kind: 'row', id: 'person:b' } });
		expect(changeFromDrop(reduce(s, { type: 'release' }), { ...bar, canAssign: false }, 'person')).toBeNull();
	});
});

describe('a task that may not stretch its milestone (gate C-2)', () => {
	const within = { start: '2026-12-07', end: '2026-12-13' };
	const bar = { start: '2026-12-08', end: '2026-12-12', people: ['a'], kind: 'task' as const, canStretch: false, within };
	const drop = (s: DragState) => reduce(s, { type: 'release' });

	it('keeps a shift past the milestone end inside it, with the task length', () => {
		// +3 days would end on the 15th: the task is placed against the milestone's end instead.
		const out = changeFromDrop(drop(dragTo('shift', 96, 32)), bar, 'person');
		expect(out).toEqual({ dates: { start: '2026-12-09', end: '2026-12-13' }, kept: true });
	});

	it('clamps the end handle at the milestone end and keeps the start', () => {
		const out = changeFromDrop(drop(dragTo('end', 96, 32)), bar, 'person');
		expect(out).toEqual({ dates: { start: '2026-12-08', end: '2026-12-13' }, kept: true });
	});

	it('says why, and asks for nothing, when the drop cannot move at all', () => {
		const full = { ...bar, start: '2026-12-07', end: '2026-12-13' };
		const s = reduce(reduce({ phase: 'idle' }, { ...grab('end'), start: full.start, end: full.end }), {
			type: 'move',
			x: 196,
			y: 50,
			dayWidth: 32,
			target: null
		});
		expect(changeFromDrop(drop(s), full, 'person')).toEqual({ kept: true });
	});

	it('leaves a drop inside the milestone alone', () => {
		expect(changeFromDrop(drop(dragTo('shift', 32, 32)), bar, 'person')).toEqual({
			dates: { start: '2026-12-09', end: '2026-12-13' }
		});
	});

	it('lets a task that may stretch go outside', () => {
		const out = changeFromDrop(drop(dragTo('shift', 96, 32)), { ...bar, canStretch: true }, 'person');
		expect(out).toEqual({ dates: { start: '2026-12-11', end: '2026-12-15' } });
	});
});
