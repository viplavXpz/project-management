import { describe, expect, it } from 'vitest';
import { agreementProblems } from './record-rules';

const ok = { via: 'call', agreed_on: '2026-11-20', note: 'Agreed on the call.' };

describe('agreementProblems', () => {
	it('accepts a day inside the bounds', () => {
		expect(agreementProblems(ok, '2026-11-30', '2025-11-01')).toEqual({});
		expect(agreementProblems({ ...ok, agreed_on: '2026-11-30' }, '2026-11-30', '2025-11-01')).toEqual({});
		expect(agreementProblems({ ...ok, agreed_on: '2025-11-01' }, '2026-11-30', '2025-11-01')).toEqual({});
	});

	it('refuses a day after today or more than a year before the project (P-1, P-10)', () => {
		expect(agreementProblems({ ...ok, agreed_on: '2026-12-01' }, '2026-11-30', '2025-11-01').agreed_on).toBe('agreed_in_future');
		expect(agreementProblems({ ...ok, agreed_on: '2025-10-31' }, '2026-11-30', '2025-11-01').agreed_on).toBe('agreed_before_project');
		// Without a known creation day the server is the one to refuse the lower bound.
		expect(agreementProblems({ ...ok, agreed_on: '2020-01-01' }, '2026-11-30').agreed_on).toBeUndefined();
	});

	it('takes tabs and line breaks in the note, refuses other control characters (FUZZ-4)', () => {
		expect(agreementProblems({ ...ok, note: 'Agreed.\n\tSecond line\r\nThird' }, '2026-11-30', '2025-11-01')).toEqual({});
		expect(agreementProblems({ ...ok, note: 'Agreed.\u0007' }, '2026-11-30', '2025-11-01').note).toBe('agreement_bad_characters');
	});
});
