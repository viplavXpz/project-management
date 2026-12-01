import { describe, expect, it } from 'vitest';
import { savedSentence, staysUntilDismissed } from './toasts';

describe('what the toast says after a change', () => {
	it('names the tasks that moved with a milestone (P-7)', () => {
		expect(savedSentence('Lighting', 4)).toBe('Moved Lighting and its 4 tasks');
		expect(savedSentence('Lighting', 1)).toBe('Moved Lighting and its 1 task');
	});
	it('says Saved when no task moved', () => {
		expect(savedSentence('Lighting', 0)).toBe('Saved');
		expect(savedSentence('Lighting', undefined)).toBe('Saved');
	});
});

describe('which warnings wait to be dismissed (P-4)', () => {
	it('a warning that names people stays; one that names none times out', () => {
		expect(staysUntilDismissed({ type: 'double_booked', person: 'p', start: '2026-12-01', end: '2026-12-02', with: [] })).toBe(true);
		expect(staysUntilDismissed({ type: 'past_access_end', person: 'p', ends_on: '2026-12-01' })).toBe(true);
		expect(staysUntilDismissed({ type: 'non_working_day', date: '2026-12-25' })).toBe(false);
	});
});
