import { describe, expect, it } from 'vitest';
import { createHandoff } from './handoff';

/** A handoff whose "next task" runs only when the test says so. */
function setup() {
	const dropped: string[][] = [];
	const later: (() => void)[] = [];
	const h = createHandoff<string>(
		(items) => dropped.push(items),
		(fn) => later.push(fn)
	);
	const nextTask = () => later.splice(0).forEach((fn) => fn());
	return { h, dropped, nextTask };
}

describe('uploads handed from a leaving AddFiles to the one that takes its place', () => {
	it('the new one made first takes them at once when the old one leaves', () => {
		const { h, dropped, nextTask } = setup();
		const old = h.join('p|m1', () => {
			throw new Error('the old one takes nothing');
		});
		const got: string[] = [];
		h.join('p|m1', (items) => got.push(...items));
		old.leave(['upload a', 'upload b']);
		nextTask();
		expect(got).toEqual(['upload a', 'upload b']);
		expect(dropped).toEqual([]);
	});

	it('the old one leaving first: the new one joining before the next task takes them', () => {
		const { h, dropped, nextTask } = setup();
		const old = h.join('p|m1', () => {});
		old.leave(['upload a']);
		const got: string[] = [];
		h.join('p|m1', (items) => got.push(...items));
		nextTask();
		expect(got).toEqual(['upload a']);
		expect(dropped).toEqual([]);
	});

	it('nobody taking them by the next task drops them (the page was left)', () => {
		const { h, dropped, nextTask } = setup();
		h.join('p|m1', () => {}).leave(['upload a']);
		expect(dropped).toEqual([]);
		nextTask();
		expect(dropped).toEqual([['upload a']]);
		// A later AddFiles of that milestone starts empty.
		const got: string[] = [];
		h.join('p|m1', (items) => got.push(...items));
		expect(got).toEqual([]);
	});

	it('another key never takes them, and leaving with nothing hands nothing', () => {
		const { h, dropped, nextTask } = setup();
		const other: string[] = [];
		h.join('p|m2', (items) => other.push(...items));
		h.join('p|m1', () => {}).leave(['upload a']);
		h.join('p|m3', () => {}).leave([]);
		nextTask();
		expect(other).toEqual([]);
		expect(dropped).toEqual([['upload a']]);
	});

	it('moved twice in one task, the uploads follow to the last one and none is dropped', () => {
		const { h, dropped, nextTask } = setup();
		// Each holder keeps what it took with its own, as AddFiles does with its batches.
		const holder = () => {
			const held: string[] = [];
			const seat = h.join('p|m1', (items) => held.push(...items));
			return { held, seat };
		};
		const first = holder();
		first.held.push('upload a');
		first.seat.leave(first.held);
		const second = holder();
		second.held.push('upload b');
		second.seat.leave(second.held);
		const third = holder();
		nextTask();
		expect(third.held).toEqual(['upload a', 'upload b']);
		expect(dropped).toEqual([]);
	});
});
