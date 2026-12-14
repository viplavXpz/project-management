import { describe, expect, it } from 'vitest';
import { FOLD_KEY, Fold } from './fold.svelte';

/** A stand-in for `localStorage`. */
function store(start: Record<string, string> = {}) {
	const data = { ...start };
	return {
		data,
		getItem: (k: string) => data[k] ?? null,
		setItem: (k: string, v: string) => void (data[k] = v)
	};
}

describe('the sidebar folds', () => {
	it('by itself under 1200 px', () => {
		const f = new Fold(store());
		f.watch(1366);
		expect(f.folded).toBe(false);
		f.watch(1100);
		expect(f.folded).toBe(true);
	});

	it('and opens again at 1400 after a fold it made by itself', () => {
		const s = store();
		const f = new Fold(s);
		f.watch(1100);
		expect(f.folded).toBe(true);
		f.watch(1400);
		expect(f.folded).toBe(false);
		// The person's choice was never touched.
		expect(s.data[FOLD_KEY]).toBeUndefined();
	});

	it("keeps a person's fold made at 1400 when the window narrows to 1300, and remembers it", () => {
		const s = store();
		const f = new Fold(s);
		f.watch(1400);
		f.toggle();
		expect(f.folded).toBe(true);
		expect(s.data[FOLD_KEY]).toBe('true');
		f.watch(1300);
		expect(f.folded).toBe(true);
		f.watch(1600);
		expect(f.folded).toBe(true);
		// A new page load reads the choice back.
		expect(new Fold(s).folded).toBe(true);
	});

	it('beside an open side panel under 1440 px, and opens when the panel closes', () => {
		const f = new Fold(store());
		f.watch(1366, { panelOpen: true });
		expect(f.folded).toBe(true);
		f.watch(1366, { panelOpen: false });
		expect(f.folded).toBe(false);
		// Wide enough: the panel does not fold it.
		f.watch(1440, { panelOpen: true });
		expect(f.folded).toBe(false);
	});

	it('in the calling layout under 1500 px, and opens when calling ends', () => {
		const f = new Fold(store());
		f.watch(1440, { calling: true });
		expect(f.folded).toBe(true);
		f.watch(1440, { calling: false });
		expect(f.folded).toBe(false);
		f.watch(1500, { calling: true });
		expect(f.folded).toBe(false);
	});

	it('opens on the button while folded by itself, without changing the choice, until the next fold by itself', () => {
		const s = store();
		const f = new Fold(s);
		f.watch(1100);
		f.toggle();
		expect(f.folded).toBe(false);
		expect(s.data[FOLD_KEY]).toBeUndefined();
		// Pressing again folds it back (still by itself).
		f.toggle();
		expect(f.folded).toBe(true);
		expect(s.data[FOLD_KEY]).toBeUndefined();
		// Opened, then wider and narrower again: the new narrow window folds it again.
		f.toggle();
		f.watch(1366);
		f.watch(1100);
		expect(f.folded).toBe(true);
	});

	it('opening a folded sidebar clears the choice', () => {
		const s = store({ [FOLD_KEY]: 'true' });
		const f = new Fold(s);
		expect(f.folded).toBe(true);
		f.toggle();
		expect(f.folded).toBe(false);
		expect(s.data[FOLD_KEY]).toBe('false');
	});

	it('works without storage (the server, a locked-down browser)', () => {
		const f = new Fold(null);
		f.toggle();
		expect(f.folded).toBe(true);
	});
});
