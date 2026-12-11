import { describe, expect, it } from 'vitest';
import { flagKeyboard, keyboardCover, keyboardUp } from './keyboard';

describe("a phone's on-screen keyboard", () => {
	it('is up when the visual viewport is more than 150 px shorter than the window', () => {
		expect(keyboardUp(844, { height: 500, scale: 1 })).toBe(true);
		expect(keyboardUp(844, { height: 800, scale: 1 })).toBe(false);
	});
	it('is not a pinch zoom', () => {
		expect(keyboardUp(844, { height: 400, scale: 2 })).toBe(false);
	});
});

/** A window whose visual viewport can be resized and panned, as the keyboard does. */
function phone(innerHeight = 844, start = innerHeight) {
	const listeners = new Set<() => void>();
	const vv = {
		height: start,
		offsetTop: 0,
		scale: 1,
		addEventListener: (_: 'resize' | 'scroll', f: () => void) => void listeners.add(f),
		removeEventListener: (_: 'resize' | 'scroll', f: () => void) => void listeners.delete(f)
	};
	return {
		win: { innerHeight, visualViewport: vv },
		listeners,
		resize(height: number, offsetTop = vv.offsetTop) {
			vv.height = height;
			vv.offsetTop = offsetTop;
			for (const f of listeners) f();
		}
	};
}

function root() {
	const attrs = new Map<string, string>();
	const props = new Map<string, string>();
	return {
		attrs,
		props,
		setAttribute: (k: string, v: string) => void attrs.set(k, v),
		removeAttribute: (k: string) => void attrs.delete(k),
		style: {
			setProperty: (k: string, v: string | null) => void props.set(k, v ?? ''),
			removeProperty: (k: string) => {
				const v = props.get(k) ?? '';
				props.delete(k);
				return v;
			}
		}
	};
}

describe('what the keyboard covers', () => {
	it('is the layout viewport below the visual one, panned or not', () => {
		expect(keyboardCover(844, { height: 544, offsetTop: 0 })).toBe(300);
		expect(keyboardCover(844, { height: 544, offsetTop: 120 })).toBe(180);
		expect(keyboardCover(844, { height: 844, offsetTop: 0 })).toBe(0);
		expect(keyboardCover(844, { height: 600, offsetTop: 400 })).toBe(0);
	});
});

describe('html[data-keyboard] and --keyboard-cover: the foot rides on the keyboard', () => {
	it('are set while the keyboard is up, follow it as it pans, and are cleared when it goes down', () => {
		const p = phone();
		const r = root();
		const seen: boolean[] = [];
		flagKeyboard((up) => seen.push(up), p.win, r);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		expect(r.props.has('--keyboard-cover')).toBe(false);
		p.resize(544);
		expect(r.attrs.has('data-keyboard')).toBe(true);
		expect(r.props.get('--keyboard-cover')).toBe('300px');
		p.resize(544, 120);
		expect(r.props.get('--keyboard-cover')).toBe('180px');
		p.resize(844, 0);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		expect(r.props.has('--keyboard-cover')).toBe(false);
		expect(seen).toEqual([false, true, true, false]);
	});
	it('a bar mounted with the keyboard already up sets them at once', () => {
		const p = phone(844, 544);
		const r = root();
		flagKeyboard(() => {}, p.win, r);
		expect(r.attrs.has('data-keyboard')).toBe(true);
		expect(r.props.get('--keyboard-cover')).toBe('300px');
	});
	it('a pinch zoom does not set them', () => {
		const p = phone();
		const r = root();
		flagKeyboard(() => {}, p.win, r);
		p.win.visualViewport.scale = 2;
		p.resize(400);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		expect(r.props.has('--keyboard-cover')).toBe(false);
	});
	it('stopping clears them and stops listening', () => {
		const p = phone();
		const r = root();
		const stop = flagKeyboard(() => {}, p.win, r);
		p.resize(544);
		stop();
		expect(r.attrs.has('data-keyboard')).toBe(false);
		expect(r.props.has('--keyboard-cover')).toBe(false);
		expect(p.listeners.size).toBe(0);
		p.resize(500);
		expect(r.attrs.has('data-keyboard')).toBe(false);
	});
	it('without a visual viewport (an old browser, the server) it never sets them', () => {
		const r = root();
		const stop = flagKeyboard(() => {}, { innerHeight: 844, visualViewport: null }, r);
		expect(r.attrs.has('data-keyboard')).toBe(false);
		stop();
	});
});
