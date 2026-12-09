import { describe, expect, it } from 'vitest';
import { countsSentence, percent, resultLines, undoText } from './counts';

describe('what a preview says', () => {
	it('the_sentence_of_the_four_counts', () => {
		expect(countsSentence({ new: 1240, repeats: 86, no_number: 31, review: 12 })).toBe(
			'1,240 new, 86 already here, 31 without a number, 12 to review'
		);
		expect(countsSentence({ new: 0, repeats: 0, no_number: 0, review: 0 })).toBe(
			'0 new, 0 already here, 0 without a number, 0 to review'
		);
	});

	it('what_a_finished_import_did', () => {
		expect(
			resultLines({ created: 1240, merged: 0, skipped_no_number: 31, skipped_other: 0, review_open: 12 })
		).toEqual([
			'1,240 added',
			'0 already here and updated',
			'31 left out for having no number',
			'12 waiting for you'
		]);
		expect(
			resultLines({ created: 3, merged: 1, skipped_no_number: 0, skipped_other: 0, review_open: 0 })
		).toEqual(['3 added', '1 already here and updated']);
	});

	it('progress_is_a_whole_percent_and_never_over_100', () => {
		expect(percent(0, 20000)).toBe(0);
		expect(percent(600, 20000)).toBe(3);
		expect(percent(20000, 20000)).toBe(100);
		expect(percent(5, 0)).toBe(100);
		expect(percent(30, 20)).toBe(100);
	});

	it('the_undo_confirmation_counts_both_kinds', () => {
		expect(undoText(412, 38)).toBe('Removes 412 people nobody has contacted. 38 already contacted stay.');
		expect(undoText(1, 1)).toBe('Removes 1 person nobody has contacted. 1 already contacted stays.');
		expect(undoText(26, 0)).toBe('Removes 26 people nobody has contacted.');
	});
});
