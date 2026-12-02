import { describe, expect, it } from 'vitest';
import { codeText } from './errors';

// FIN-B (FUZZ-4, FUZZ-7): the sentences for the text-rule and range codes say what is wrong and
// do not repeat the old rule (no tabs, one line).
describe('text-rule and range sentences', () => {
	const codes = [
		'bad_characters',
		'agreement_bad_characters',
		'withdraw_bad_characters',
		'invalid_note',
		'invalid_reason',
		'out_of_range'
	];
	it.each(codes)('%s has its own readable sentence', (code) => {
		const text = codeText(code);
		expect(text.length).toBeGreaterThan(20);
		expect(text).not.toMatch(/one line|Remove tabs/i);
		expect(text).not.toBe(codeText('definitely_not_a_code'));
	});
	it('allows line breaks in the character sentences', () => {
		for (const c of ['bad_characters', 'agreement_bad_characters', 'withdraw_bad_characters']) {
			expect(codeText(c)).toMatch(/line breaks/i);
		}
	});
});
