import { describe, expect, it } from 'vitest';
import { daySettingsBody, retriesHint } from './day-settings';

const form = { retries: true, maxTries: 5, gap: 2, alternate: true, start: '09:00', end: '18:00' };

describe('the Retries switch', () => {
	it('sends retries off in the day settings body, the rest unchanged', () => {
		expect(daySettingsBody({ ...form, retries: false })).toEqual({
			retry: { enabled: false, max_tries: 5, gap_working_days: 2, alternate_half_day: true },
			hours: { start: '09:00:00', end: '18:00:00' }
		});
	});

	it('sends retries on by default', () => {
		expect(daySettingsBody(form).retry.enabled).toBe(true);
	});

	it('says what off does in one line', () => {
		const off = retriesHint(false);
		expect(off).toMatch(/^Off: no Try again\./);
		expect(off).toContain('fresh leads fill the day');
		expect(retriesHint(true)).toMatch(/^On:/);
	});
});
