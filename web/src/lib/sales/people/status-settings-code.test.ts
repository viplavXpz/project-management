import { describe, expect, it } from 'vitest';
import { codeProblem, isValidCode, suggestCode } from './status-settings-code';

describe('suggestCode', () => {
	it('takes_the_initials', () => {
		expect(suggestCode('Hot prospect', [])).toBe('HP');
		expect(suggestCode('Asked for a brochure', [])).toBe('AFAB');
	});
	it('stops_at_four_letters', () => {
		expect(suggestCode('One two three four five six', [])).toBe('OTTF');
	});
	it('uses_the_first_letters_of_a_single_word', () => {
		expect(suggestCode('Interested', [])).toBe('INTE');
		expect(suggestCode('No', [])).toBe('NO');
	});
	it('adds_a_digit_when_taken_ignoring_case', () => {
		expect(suggestCode('Hot prospect', ['hp'])).toBe('HP2');
		expect(suggestCode('Hot prospect', ['HP', 'HP2'])).toBe('HP3');
	});
	it('drops_marks_and_keeps_digits', () => {
		expect(suggestCode('  Q3 -- re-engage! ', [])).toBe('QRE');
	});
	it('is_empty_for_a_name_with_nothing_to_use', () => {
		expect(suggestCode('   ', [])).toBe('');
		expect(suggestCode('---', [])).toBe('');
	});
	it('always_gives_a_valid_code', () => {
		for (const n of ['x', 'Hot prospect', 'a b c d e f', '9 lives']) expect(isValidCode(suggestCode(n, []))).toBe(true);
	});
});

describe('code rule', () => {
	it('accepts_one_to_twelve_of_a_z_0_9_underscore', () => {
		for (const c of ['A', 'HP', 'A_1', 'ABCDEFGHIJKL']) expect(isValidCode(c)).toBe(true);
		for (const c of ['', 'hp', 'ABCDEFGHIJKLM', 'A B', 'É']) expect(isValidCode(c)).toBe(false);
	});
	it('says_what_is_wrong_in_plain_words', () => {
		expect(codeProblem('', [])).toBe('Give the status a code.');
		expect(codeProblem('a b', [])).toBe('Use 1 to 12 of A to Z, 0 to 9 and _.');
		expect(codeProblem('HP', ['HP'])).toBe('Another status already has that code.');
		expect(codeProblem('HP', [])).toBeNull();
	});
});
