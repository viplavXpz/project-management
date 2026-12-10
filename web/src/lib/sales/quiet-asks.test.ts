import { describe, expect, it } from 'vitest';
import { askedRecently, markAsked, type KeyValueStore } from './quiet-asks';

function store(): KeyValueStore & { data: Map<string, string> } {
	const data = new Map<string, string>();
	return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v) };
}

const MIN = 60_000;

describe('asking a question the server answers "not now" to', () => {
	it('is_not_recent_when_never_asked', () => {
		expect(askedRecently(store(), 'k', 1_000_000, 10 * MIN)).toBe(false);
	});

	it('is_recent_inside_the_window_and_not_after', () => {
		const s = store();
		markAsked(s, 'k', 1_000_000);
		expect(askedRecently(s, 'k', 1_000_000 + 9 * MIN, 10 * MIN)).toBe(true);
		expect(askedRecently(s, 'k', 1_000_000 + 10 * MIN, 10 * MIN)).toBe(false);
	});

	it('keeps_each_question_apart', () => {
		const s = store();
		markAsked(s, 'top-up:u1', 5_000);
		expect(askedRecently(s, 'calling-off:u1', 5_001, MIN)).toBe(false);
		expect(askedRecently(s, 'top-up:u2', 5_001, MIN)).toBe(false);
	});

	it('treats_junk_or_a_time_in_the_future_as_not_asked', () => {
		const s = store();
		s.setItem('k', 'abc');
		expect(askedRecently(s, 'k', 10, MIN)).toBe(false);
		s.setItem('k', '999999999');
		expect(askedRecently(s, 'k', 10, MIN)).toBe(false);
	});

	it('works_without_storage', () => {
		expect(askedRecently(null, 'k', 10, MIN)).toBe(false);
		expect(() => markAsked(null, 'k', 10)).not.toThrow();
	});

	it('survives_a_store_that_throws', () => {
		const bad: KeyValueStore = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			}
		};
		expect(askedRecently(bad, 'k', 10, MIN)).toBe(false);
		expect(() => markAsked(bad, 'k', 10)).not.toThrow();
	});
});
