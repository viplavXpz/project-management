import { describe, expect, it } from 'vitest';
import { dangerLast } from './menu-order';
import { createQueue } from './queue';

describe('save queue', () => {
	it('two_fast_edits_both_arrive_in_order_and_never_overlap', async () => {
		const enqueue = createQueue();
		const log: string[] = [];
		const job = (name: string, ms: number) => async () => {
			log.push(`start ${name}`);
			await new Promise((r) => setTimeout(r, ms));
			log.push(`end ${name}`);
			return name;
		};
		const both = await Promise.all([enqueue(job('a', 20)), enqueue(job('b', 1))]);
		expect(both).toEqual(['a', 'b']);
		expect(log).toEqual(['start a', 'end a', 'start b', 'end b']);
	});

	it('a_failure_is_reported_and_does_not_stop_the_next', async () => {
		const enqueue = createQueue();
		const bad = enqueue(async () => {
			throw new Error('no');
		});
		const good = enqueue(async () => 'yes');
		await expect(bad).rejects.toThrow('no');
		await expect(good).resolves.toBe('yes');
	});
});

describe('overflow menu order', () => {
	it('dangerous_items_come_last_after_one_line', () => {
		expect(
			dangerLast([{ label: 'Remove', danger: true }, { label: 'Rename' }, { type: 'separator' }]).map((i) =>
				i.type === 'separator' ? '-' : i.label
			)
		).toEqual(['Rename', '-', 'Remove']);
		expect(dangerLast([{ label: 'Remove', danger: true }])).toHaveLength(1);
		expect(dangerLast([{ label: 'Rename' }])).toHaveLength(1);
	});
});
