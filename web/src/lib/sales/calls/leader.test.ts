import { describe, expect, it } from 'vitest';
import { electLeader, type LockManagerLike } from './leader';

/** Web Locks as the browser does them: one holder per name, the others wait in order. */
function fakeLocks(): LockManagerLike {
	const queues = new Map<string, Array<() => void>>();
	const busy = new Set<string>();
	function next(name: string) {
		const q = queues.get(name) ?? [];
		const run = q.shift();
		if (run) run();
		else busy.delete(name);
	}
	return {
		request(name, cb) {
			return new Promise<void>((done) => {
				const run = () => {
					busy.add(name);
					Promise.resolve(cb({ name })).then(() => {
						done();
						next(name);
					});
				};
				if (busy.has(name)) {
					const q = queues.get(name) ?? [];
					q.push(run);
					queues.set(name, q);
				} else run();
			});
		}
	};
}

const tick = () => new Promise((r) => setTimeout(r, 0));

describe('one tab is the phone', () => {
	it('exactly_one_of_two_tabs_becomes_the_phone', async () => {
		const locks = fakeLocks();
		const a: boolean[] = [];
		const b: boolean[] = [];
		electLeader(locks, 'xp-sales-phone', (l) => a.push(l));
		electLeader(locks, 'xp-sales-phone', (l) => b.push(l));
		await tick();
		expect(a.at(-1)).toBe(true);
		expect(b.at(-1)).toBe(false);
	});

	it('the_second_takes_over_when_the_first_releases', async () => {
		const locks = fakeLocks();
		const a: boolean[] = [];
		const b: boolean[] = [];
		const first = electLeader(locks, 'xp-sales-phone', (l) => a.push(l));
		electLeader(locks, 'xp-sales-phone', (l) => b.push(l));
		await tick();
		first.release();
		await tick();
		await tick();
		expect(a.at(-1)).toBe(false);
		expect(b.at(-1)).toBe(true);
	});

	it('a_tab_that_leaves_while_waiting_never_becomes_the_phone', async () => {
		const locks = fakeLocks();
		const a: boolean[] = [];
		const b: boolean[] = [];
		const c: boolean[] = [];
		const first = electLeader(locks, 'xp-sales-phone', (l) => a.push(l));
		const second = electLeader(locks, 'xp-sales-phone', (l) => b.push(l));
		electLeader(locks, 'xp-sales-phone', (l) => c.push(l));
		await tick();
		second.release();
		first.release();
		await tick();
		await tick();
		await tick();
		expect(b).not.toContain(true);
		expect(c.at(-1)).toBe(true);
	});

	it('without_web_locks_the_tab_is_the_phone', () => {
		const seen: boolean[] = [];
		electLeader(undefined, 'xp-sales-phone', (l) => seen.push(l));
		expect(seen.at(-1)).toBe(true);
	});
});
