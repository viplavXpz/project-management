import { describe, expect, it } from 'vitest';
import { EXPORT_ORDER_NOTE, FINGERPRINT_NOTE } from './notes';

describe('export notes (gate P-11)', () => {
	it('say the order of the entries', () => {
		expect(EXPORT_ORDER_NOTE).toMatch(/oldest first/);
	});

	it('explain what the fingerprint is for', () => {
		expect(FINGERPRINT_NOTE).toMatch(/keep this with the file/i);
		expect(FINGERPRINT_NOTE).toMatch(/proves the copy is unchanged/);
	});
});
