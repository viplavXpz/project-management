import { describe, expect, it } from 'vitest';
import { countryChip, flagPreview, parseCountryCodes, rangeProblem, retentionWarning, retryConsequence, ringChain } from './words';

describe('what a setting does, in words (screen review 11)', () => {
	it('adds_up_the_retry_rule', () => {
		expect(retryConsequence(5, 2)).toBe('A lead gets 5 tries, 2 working days apart, so the last try is 8 working days after the first.');
		expect(retryConsequence(2, 1)).toBe('A lead gets 2 tries, a working day apart, so the last try is 1 working day after the first.');
		expect(retryConsequence(1, 3)).toContain('moves on after the first');
		expect(retryConsequence(0, 3)).toBe('');
	});
	it('writes_the_ring_chain_as_one_sentence', () => {
		expect(ringChain(20, 15, 3)).toBe(
			"A call first rings the browser of the rep who owns the lead for 20 seconds, then up to 3 other ready reps for 15 seconds each, then that rep's mobile for missed calls, if one is set."
		);
		expect(ringChain(20, 15, 0)).not.toContain('other ready');
	});
	it('warns_only_when_recordings_are_kept_for_less', () => {
		expect(retentionWarning(12, 1)).toBe('Saving will delete recordings older than 1 month for good.');
		expect(retentionWarning(12, 12)).toBe('');
		expect(retentionWarning(12, 24)).toBe('');
	});
	it('reads_countries_with_or_without_a_plus', () => {
		expect(parseCountryCodes('+91, 44  971')).toEqual(['+91', '+44', '+971']);
		expect(countryChip('+91')).toBe('India +91');
		expect(countryChip('+999')).toBe('+999');
	});
	it('says_the_range_of_a_number', () => {
		expect(rangeProblem(5, 1, 10)).toBe('');
		expect(rangeProblem(0, 1, 10)).toBe('Use 1 to 10.');
		expect(rangeProblem('', 1, 10)).toBe('Use 1 to 10.');
		expect(rangeProblem(2.5, 1, 10)).toBe('Use 1 to 10.');
	});
	it('says_how_many_reps_the_rules_flag', () => {
		expect(flagPreview(1, 4)).toBe('Right now the saved rules flag 1 of 4 reps.');
		expect(flagPreview(0, 0)).toBe('');
	});
});
