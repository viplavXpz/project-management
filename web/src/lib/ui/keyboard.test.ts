import { describe, expect, it } from 'vitest';
import { flagKeyboard, keyboardUp } from './keyboard';

describe("a phone's on-screen keyboard", () => {
	it('is up when the visual viewport is more than 150 px shorter than the window', () => {
		expect(keyboardUp(844, { height: 500, scale: 1 })).toBe(true);
		expect(keyboardUp(844, { height: 800, scale: 1 })).toBe(false);
	});
	it('is not a pinch zoom', () => {
		expect(keyboardUp(844, { height: 400, scale: 2 })).toBe(false);
	});
});

/** A window whose visual viewport can be resized, as the keyboard does. */
function phone(innerHeight = 844) {
	const listeners = new Set<() => void>();
	const vv = {
		height: innerHeight,
		scale: 1,
		addEventListener: (_: 'resize', f: () => void) => void listeners.add(f),
		removeEventListener: (_: 'resize', f: () => void) => void listeners.delete(f)
	};
	return {
		win: { innerHeight, visualViewport: vv },
		listeners,
		resize(height: number) {
			vv.height = height;
			for (const f of listeners) f();
		}
	};
}

function root() {
	const attrs = new Map<string, string>();
	return {
		attrs,
		setAttribute: (k: string, v: string) => void attrs.set(k, v),
		removeAttribute: (k: string) => void attrs.delete(k)
	};
}

describe('html[data-keyboard]: the bottom bar hides for the keyboard, and its room goes with it', () => {
	it('is set while the keyboard is up and cleared when it goes down', () => {
		const p = phone();
		const r = root();
		const seen: boolean[] = [];
		flagKeyboard((up) => seen.push(up), p.win, r);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		p.resize(544);
		expect(r.attrs.has('data-keyboard')).toBe(true);
		p.resize(544);
		p.resize(844);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		expect(seen).toEqual([true, true, false]);
	});
	it('a pinch zoom does not set it', () => {
		const p = phone();
		const r = root();
		flagKeyboard(() => {}, p.win, r);
		p.win.visualViewport.scale = 2;
		p.resize(400);
		expect(r.attrs.has('data-keyboard')).toBe(false);
	});
	it('stopping clears it and stops listening', () => {
		const p = phone();
		const r = root();
		const stop = flagKeyboard(() => {}, p.win, r);
		p.resize(544);
		stop();
		expect(r.attrs.has('data-keyboard')).toBe(false);
		expect(p.listeners.size).toBe(0);
		p.resize(500);
		expect(r.attrs.has('data-keyboard')).toBe(false);
	});
	it('without a visual viewport (an old browser, the server) it never sets it', () => {
		const r = root();
		const stop = flagKeyboard(() => {}, { innerHeight: 844, visualViewport: null }, r);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		stop();
	});
});
