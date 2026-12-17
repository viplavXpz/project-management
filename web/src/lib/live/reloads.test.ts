import { describe, expect, it } from 'vitest';
import { reloadsSettled, trackReload } from './reloads';

function later<T>(value: T, ms: number, fail = false): Promise<T> {
	return new Promise((resolve, reject) => setTimeout(() => (fail ? reject(new Error('x')) : resolve(value)), ms));
}

describe('reloadsSettled', () => {
	it('resolves at once when no reload runs', async () => {
		let done = false;
		await reloadsSettled().then(() => (done = true));
		expect(done).toBe(true);
	});

	it('waits for a live reload that runs, and one that starts while it waits', async () => {
		const order: string[] = [];
		void trackReload(later('first', 20)).then(() => order.push('first'));
		setTimeout(() => void trackReload(later('second', 20)).then(() => order.push('second')), 10);
		await reloadsSettled();
		order.push('settled');
		expect(order).toEqual(['first', 'second', 'settled']);
	});

	it('a failed reload neither rejects nor stays counted', async () => {
		const failed = trackReload(later(null, 5, true));
		await expect(reloadsSettled()).resolves.toBeUndefined();
		await expect(failed).rejects.toThrow();
		await expect(reloadsSettled()).resolves.toBeUndefined();
	});

	it('gives the reload back unchanged', async () => {
		await expect(trackReload(later(7, 1))).resolves.toBe(7);
	});
});
