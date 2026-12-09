import { describe, expect, it } from 'vitest';
import { due, reminderKey, REMINDER_TEXT } from './reminders';

const at = (iso: string) => ({ person_id: 'p-' + iso, due_at: iso });

describe('call-back reminders', () => {
	const now = new Date('2026-12-08T10:00:00Z');

	it('returns the call-backs five minutes away or less', () => {
		const items = [at('2026-12-08T10:05:00Z'), at('2026-12-08T10:06:00Z'), at('2026-12-08T10:01:00Z')];
		expect(due(items, now, new Set()).map((i) => i.due_at)).toEqual(['2026-12-08T10:05:00Z', '2026-12-08T10:01:00Z']);
	});

	it('never repeats one already shown', () => {
		const items = [at('2026-12-08T10:03:00Z')];
		const shown = new Set([reminderKey(items[0])]);
		expect(due(items, now, shown)).toEqual([]);
	});

	it('skips a time already past by more than 15 minutes', () => {
		const items = [at('2026-12-08T09:44:00Z'), at('2026-12-08T09:46:00Z')];
		expect(due(items, now, new Set()).map((i) => i.due_at)).toEqual(['2026-12-08T09:46:00Z']);
	});

	it('ignores items without a time', () => {
		expect(due([{ person_id: 'x', due_at: null }], now, new Set())).toEqual([]);
	});

	it('says no names', () => {
		expect(REMINDER_TEXT).toBe('Call-back in 5 minutes');
	});
});
