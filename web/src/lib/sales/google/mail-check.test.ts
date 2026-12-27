import { describe, expect, it } from 'vitest';
import { mailCheckLine } from './types';

describe('the mail check line (round 2, 5.3)', () => {
	const now = new Date('2026-12-24T05:00:00Z');
	const zone = 'Asia/Kolkata';

	it('says nothing for an account that is not connected', () => {
		expect(mailCheckLine({ state: 'not_connected' }, now, zone)).toBeNull();
		expect(mailCheckLine({ state: 'needs_reconnect', checked_at: '2026-12-24T04:58:00Z' }, now, zone)).toBeNull();
	});

	it('says when the mail was last checked', () => {
		const line = mailCheckLine({ state: 'connected', checked_at: '2026-12-24T04:58:00Z' }, now, zone);
		expect(line?.late).toBe(false);
		expect(line?.text).toMatch(/^Mail last checked .*10:28\.$/);
	});

	it('warns when the mail has not been checked for over an hour', () => {
		const line = mailCheckLine({ state: 'connected', checked_at: '2026-12-24T03:30:00Z' }, now, zone);
		expect(line?.late).toBe(true);
		expect(line?.text).toContain('may be missing');
	});

	it('says a new connection is checked soon', () => {
		const line = mailCheckLine({ state: 'connected', checked_at: null }, now, zone);
		expect(line).toEqual({ text: 'Your mail has not been checked yet. It is checked every few minutes.', late: false });
	});
});
