import { describe, expect, it } from 'vitest';
import { createGestures, type GestureHandlers, type PointerInput } from './gestures';

function rig(o: { mode?: 'off' | 'point' | 'area'; zoomed?: boolean; panning?: boolean } = {}) {
	const log: string[] = [];
	let timer: (() => void) | null = null;
	const h: GestureHandlers = {
		mode: () => o.mode ?? 'point',
		zoomed: () => !!o.zoomed,
		panning: () => !!o.panning,
		tap: (p) => log.push(`tap ${p.x},${p.y}`),
		rect: (a, b, done) => log.push(`rect ${a.x},${a.y} ${b.x},${b.y}${done ? ' done' : ''}`),
		cancel: () => log.push('cancel'),
		pan: (x, y) => log.push(`pan ${x},${y}`),
		pinch: (f, at, start) => log.push(`pinch ${f.toFixed(1)} ${at.x},${at.y}${start ? ' start' : ''}`),
		doubleTap: (p) => log.push(`double ${p.x},${p.y}`),
		touching: () => {}
	};
	const g = createGestures(h, (fn) => {
		timer = fn;
		return () => (timer = null);
	});
	const e = (x: number, y: number, more: Partial<PointerInput> = {}): PointerInput => ({
		id: 1,
		x,
		y,
		type: 'mouse',
		button: 0,
		time: 0,
		onControl: false,
		...more
	});
	return { g, e, log, fire: () => timer?.() };
}

describe('mouse', () => {
	it('a click marks at once, a drag draws, a drag off the picture ends where it ends', () => {
		const r = rig();
		r.g.down(r.e(10, 10));
		r.g.move(r.e(13, 12));
		r.g.up(r.e(13, 12));
		r.g.down(r.e(10, 10));
		r.g.move(r.e(40, 50));
		r.g.up(r.e(40, 50));
		expect(r.log).toEqual(['tap 10,10', 'rect 10,10 40,50', 'rect 10,10 40,50 done']);
	});
	it('Space or the middle button pans, and so does a drag where nothing may be marked', () => {
		for (const [o, button] of [
			[{ panning: true }, 0],
			[{}, 1],
			[{ mode: 'off' as const }, 0]
		] as const) {
			const r = rig(o);
			r.g.down(r.e(10, 10, { button }));
			r.g.move(r.e(30, 10, { button }));
			r.g.move(r.e(35, 10, { button }));
			r.g.up(r.e(35, 10, { button }));
			expect(r.log).toEqual(['pan 20,0', 'pan 5,0']);
		}
	});
	it('a press on a mark is the mark’s own', () => {
		const r = rig();
		r.g.down(r.e(10, 10, { onControl: true }));
		r.g.up(r.e(10, 10, { onControl: true }));
		expect(r.log).toEqual([]);
	});
});

describe('touch', () => {
	const t = { type: 'touch' };
	it('a tap marks after the double-tap time, two taps zoom and mark nothing', () => {
		const r = rig();
		r.g.down(r.e(10, 10, t));
		r.g.up(r.e(10, 10, { ...t, time: 80 }));
		expect(r.log).toEqual([]);
		r.fire();
		expect(r.log).toEqual(['tap 10,10']);
		const d = rig();
		d.g.down(d.e(10, 10, t));
		d.g.up(d.e(10, 10, { ...t, time: 80 }));
		d.g.down(d.e(12, 10, { ...t, time: 200 }));
		d.g.up(d.e(12, 10, { ...t, time: 260 }));
		d.fire();
		expect(d.log).toEqual(['double 12,10']);
	});
	it('one finger pans, and draws only in area mode', () => {
		const r = rig({ zoomed: true });
		r.g.down(r.e(10, 10, t));
		r.g.move(r.e(40, 10, t));
		r.g.up(r.e(40, 10, t));
		expect(r.log).toEqual(['pan 30,0']);
		const a = rig({ mode: 'area' });
		a.g.down(a.e(10, 10, t));
		a.g.move(a.e(40, 10, t));
		a.g.up(a.e(40, 10, t));
		expect(a.log.at(-1)).toBe('rect 10,10 40,10 done');
	});
	it('two fingers zoom and pan and never mark, also when one lifts first', () => {
		const r = rig({ mode: 'area' });
		r.g.down(r.e(10, 10, t));
		r.g.move(r.e(30, 10, t));
		r.g.down(r.e(50, 10, { ...t, id: 2 }));
		r.g.move(r.e(70, 10, { ...t, id: 2 }));
		r.g.up(r.e(70, 10, { ...t, id: 2 }));
		r.g.move(r.e(90, 90, t));
		r.g.up(r.e(90, 90, t));
		expect(r.log).toEqual(['rect 10,10 30,10', 'cancel', 'pinch 1.0 40,10 start', 'pan 10,0', 'pinch 2.0 50,10']);
	});
	it('a pointer the browser took for scrolling marks nothing', () => {
		const r = rig();
		r.g.down(r.e(10, 10, t));
		r.g.drop(1);
		r.g.up(r.e(10, 60, t));
		r.fire();
		expect(r.log).toEqual([]);
	});
});
