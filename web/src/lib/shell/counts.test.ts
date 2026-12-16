import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
import { BURST_MS, COUNT_HINTS, Counts, countLabel, countView, type NavCounts } from './counts.svelte';

type Listener = () => void;

/** A stand-in for the API and the live stream. */
function world(answers: (NavCounts | null | Error)[]) {
	let reads = 0;
	const listeners: { topics: string[]; fn: Listener }[] = [];
	const counts = new Counts({
		read: async () => {
			reads++;
			const next = answers.shift();
			if (next instanceof Error) throw next;
			return next ?? null;
		},
		listen: (topics, fn) => {
			const l = { topics: [...topics], fn };
			listeners.push(l);
			return () => listeners.splice(listeners.indexOf(l), 1);
		}
	});
	const hint = (topic: string) => listeners.filter((l) => l.topics.includes(topic)).forEach((l) => l.fn());
	return { counts, reads: () => reads, hint, listeners };
}

const flush = () => vi.advanceTimersByTimeAsync(0);

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('the menu counts', () => {
	it('are read once when the page loads', async () => {
		const w = world([{ inbox: 2 }]);
		w.counts.start({ preview: false });
		await flush();
		expect(w.reads()).toBe(1);
		expect(w.counts.value).toEqual({ inbox: 2 });
	});

	it('a failed read shows no count', async () => {
		const w = world([null]);
		w.counts.start({ preview: false });
		await flush();
		expect(w.counts.value).toEqual({});
		// A network failure too, and after a good read.
		const v = world([{ inbox: 2 }, new Error('offline')]);
		v.counts.start({ preview: false });
		await flush();
		expect(v.counts.value).toEqual({ inbox: 2 });
		v.hint('sales_inbox');
		await vi.advanceTimersByTimeAsync(BURST_MS);
		expect(v.counts.value).toEqual({});
	});

	it('a burst of hints reads once', async () => {
		const w = world([{ inbox: 2 }, { inbox: 1 }, { inbox: 0 }]);
		w.counts.start({ preview: false });
		await flush();
		w.hint('sales_inbox');
		w.hint('work');
		await vi.advanceTimersByTimeAsync(BURST_MS / 2);
		w.hint('notices');
		expect(w.reads()).toBe(1);
		await vi.advanceTimersByTimeAsync(BURST_MS);
		expect(w.reads()).toBe(2);
		expect(w.counts.value).toEqual({ inbox: 1 });
		// The next burst reads again.
		w.hint('sales_board');
		await vi.advanceTimersByTimeAsync(BURST_MS);
		expect(w.reads()).toBe(3);
	});

	it('are read again soon after the page reloads its data, with a hint in the same burst read once', async () => {
		const w = world([{ parked: 2 }, { parked: 1 }]);
		w.counts.start({ preview: false });
		await flush();
		w.counts.soon();
		w.hint('sales_board');
		await vi.advanceTimersByTimeAsync(BURST_MS);
		expect(w.reads()).toBe(2);
		expect(w.counts.value).toEqual({ parked: 1 });
	});

	it('listen to the hints that change a count, Home included (R15)', () => {
		expect([...COUNT_HINTS].sort()).toEqual(
			['comments', 'notices', 'planning', 'review', 'sales_board', 'sales_inbox', 'sales_today', 'versions', 'work'].sort()
		);
		const w = world([{}]);
		w.counts.start({ preview: false });
		expect(w.listeners.map((l) => l.topics)).toEqual([[...COUNT_HINTS]]);
	});

	it('in a preview are read once and never again on a hint (R15)', async () => {
		const w = world([{ home: 3 }, { home: 4 }]);
		w.counts.start({ preview: true });
		await flush();
		expect(w.listeners).toHaveLength(0);
		w.hint('planning');
		await vi.advanceTimersByTimeAsync(BURST_MS * 2);
		expect(w.reads()).toBe(1);
		expect(w.counts.value).toEqual({ home: 3 });
	});

	it('in a preview are not read again when the sidebar comes back from the review room (R15)', async () => {
		const w = world([{ home: 3 }, { home: 4 }]);
		// The sidebar shell starts the counts; the review room's top bar stops them; back, again.
		const stop = w.counts.start({ preview: true });
		await flush();
		stop();
		w.counts.start({ preview: true })();
		w.counts.start({ preview: true });
		await vi.advanceTimersByTimeAsync(BURST_MS * 2);
		expect(w.reads()).toBe(1);
		// What was read stays shown.
		expect(w.counts.value).toEqual({ home: 3 });
	});

	it('stop listening when the layout goes', async () => {
		const w = world([{}, {}]);
		const stop = w.counts.start({ preview: false });
		await flush();
		w.hint('work');
		stop();
		await vi.advanceTimersByTimeAsync(BURST_MS * 2);
		expect(w.reads()).toBe(1);
		expect(w.listeners).toHaveLength(0);
	});

	it('an older answer never replaces a newer one', async () => {
		let release: (v: NavCounts) => void = () => {};
		const slow = new Promise<NavCounts>((r) => (release = r));
		const answers: Promise<NavCounts>[] = [slow, Promise.resolve({ inbox: 5 })];
		const counts = new Counts({ read: () => answers.shift()!, listen: () => () => {} });
		void counts.refresh();
		await counts.refresh();
		release({ inbox: 9 });
		await flush();
		expect(counts.value).toEqual({ inbox: 5 });
	});
});

describe("a count's chip and words", () => {
	it('numbers only; Today shows no progress (ruling 9), only follow-ups due', () => {
		expect(countView('inbox', { inbox: 2 })).toEqual({ chip: '2', words: '2 waiting', accent: true });
		expect(countView('home', { home: 5 })).toEqual({ chip: '5', words: '5 need you', accent: false });
		expect(countView('my_work', { my_work: 3 })).toEqual({ chip: '3', words: '3 open', accent: false });
		expect(countView('parked', { parked: 1 })).toEqual({ chip: '1', words: '1 waiting', accent: false });
		expect(countView('today', { today: { called: 18, target: 50, due: 0 } })).toBeNull();
		expect(countView('today', { today: { called: 0, target: 50, due: 0 } })).toBeNull();
		// D9 (owner, 16 Dec): Today's chip says "due" itself, so it never reads as the page's headline.
		expect(countView('today', { today: { called: 0, target: 50, due: 3 } as never })).toEqual({ chip: '3 due', words: '3 due', accent: false });
		expect(countView('inbox', { inbox: 120 })?.chip).toBe('99+');
		expect(countView('inbox', { inbox: 120 })?.words).toBe('120 waiting');
	});

	it('nothing for zero, a missing number or an item without a count', () => {
		expect(countView('inbox', { inbox: 0 })).toBeNull();
		expect(countView('inbox', {})).toBeNull();
		expect(countView('home', { home: null })).toBeNull();
		expect(countView('today', { today: { called: 3, target: 0, due: 0 } })).toBeNull();
		expect(countView('today', { today: { called: 3, target: 5, due: 0 } as never })).toBeNull();
		expect(countView(undefined, { inbox: 2 })).toBeNull();
	});

	it('the name starts "{label}, {n}" (R23)', () => {
		expect(countLabel('Inbox', countView('inbox', { inbox: 2 }))).toBe('Inbox, 2 waiting');
		expect(countLabel('Today', countView('today', { today: { called: 18, target: 50, due: 0 } }))).toBe('Today');
		expect(countLabel('Projects', null)).toBe('Projects');
		for (const name of [countLabel('Inbox', countView('inbox', { inbox: 2 })), countLabel('Home', countView('home', { home: 5 }))]) {
			expect(name).not.toMatch(/\(/);
		}
	});
});

describe("the More button's mark (counts that live inside More)", async () => {
	const { moreMark, countView } = await import('./counts.svelte');
	const c = { home: 0, my_work: 1, inbox: 2, parked: 2, today: { called: 0, target: 50, due: 0 } };
	it('names each count after its item, and is null when nothing inside has one', () => {
		expect(moreMark([{ label: 'My work', count: 'my_work' }], c)).toEqual({ words: 'My work 1 open', accent: false });
		expect(moreMark([{ label: 'Projects' }, { label: 'Home', count: 'home' }], c)).toBeNull();
	});
	it("takes Settings' problems and marks the Inbox's waiting as the person's move", () => {
		expect(moreMark([{ label: 'Inbox', count: 'inbox' }, { label: 'Settings', count: 'problems' }], c, 1)).toEqual({
			words: 'Inbox 2 waiting, Settings 1 problem',
			accent: true
		});
	});
	it("leaves out Today's progress (it is not in the menu at all): 0 of 50 called waits for nobody", () => {
		expect(moreMark([{ label: 'Today', count: 'today' }], c)).toBeNull();
	});
	it('Health shows the problems as the foot does', () => {
		expect(countView('problems', c, 2)?.words).toBe('2 problems');
		expect(countView('problems', c, 1)).toEqual({ chip: '1', words: '1 problem', accent: false });
		expect(countView('problems', c, 0)).toBeNull();
	});
});
