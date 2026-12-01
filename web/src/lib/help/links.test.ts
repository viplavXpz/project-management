import { describe, expect, it } from 'vitest';
import { CORRECTION_HELP, canReadCorrectionHelp } from './links';

describe('the correction document (gate P-1)', () => {
	it('is for Admins and for the people who record decisions', () => {
		expect(canReadCorrectionHelp(['audit.view'])).toBe(true);
		expect(canReadCorrectionHelp(['project.view', 'client_decision.record'])).toBe(true);
		expect(canReadCorrectionHelp(['project.view'])).toBe(false);
		expect(canReadCorrectionHelp([])).toBe(false);
		expect(canReadCorrectionHelp(undefined)).toBe(false);
	});

	it('lives outside the admin area', () => {
		expect(CORRECTION_HELP).toBe('/help/correcting-recorded-decisions');
	});
});
