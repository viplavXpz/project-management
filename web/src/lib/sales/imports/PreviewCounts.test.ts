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

import type { ImportView } from './types';
import { addedNobody, finishedLine, nothingAddedReason, undoLabel, undoWhy } from './counts';

describe('an honest result and a reason for no undo (screen review 09, One import and Imports)', () => {
	const done = { state: 'done' as ImportView['state'], total: 0, created: 0, merged: 0, skipped_no_number: 0, skipped_other: 0 };
	it('says_why_nothing_was_added', () => {
		expect(finishedLine({ ...done, total: 4, merged: 4 })).toBe('Finished. 0 added: every row matched a lead you already have.');
		expect(nothingAddedReason(done)).toContain('no rows we could read');
		expect(finishedLine({ ...done, total: 5, created: 3, merged: 2 })).toBe('Finished. 3 added, 2 already here and updated.');
		expect(addedNobody(done)).toBe(true);
		expect(addedNobody({ ...done, created: 2 })).toBe(false);
	});
	it('gives_a_reason_whenever_undo_is_not_offered', () => {
		expect(undoWhy({ ...done, created: 3, undo: { removable: 3, kept: 0 } })).toBe('');
		expect(undoWhy({ ...done, undo: { removable: 0, kept: 0 } })).toBe('Nothing to undo: this import added nobody.');
		expect(undoWhy({ ...done, created: 2, undo: { removable: 0, kept: 2 } })).toContain('contacted');
		expect(undoWhy({ ...done, state: 'undone' as const })).toBe('This import was already undone.');
		expect(undoWhy({ ...done, state: 'running' as const })).toContain('finished');
		expect(undoLabel(1)).toBe('Undo this import: removes 1 person');
	});
});

import { closeSafeText } from './counts';

describe('Apollo de-duplication (18 Dec): close safe conflicts, undo a failed import', () => {
	it('says_how_many_rows_close_and_what_happens_to_them', () => {
		expect(closeSafeText(1)).toContain('Closes 1 row whose only doubt is a different status for one lead.');
		expect(closeSafeText(1240)).toContain('Closes 1,240 rows');
		expect(closeSafeText(3)).toContain('keeps its own status');
		expect(closeSafeText(3)).toContain('Rows with any other doubt stay for you.');
	});
	it('a_failed_import_can_be_undone', () => {
		const failed = { state: 'failed' as ImportView['state'], total: 10, created: 4, merged: 0, skipped_no_number: 0, skipped_other: 0 };
		expect(undoWhy({ ...failed, undo: { removable: 4, kept: 0 } })).toBe('');
		expect(undoWhy({ ...failed, undo: { removable: 0, kept: 4 } })).toContain('contacted');
	});
});

import { decisionLabel, isMainChoice } from './counts';

describe('the review buttons (owner, 18 Dec: a person who moved company)', () => {
	const moved = { reason: 'moved_company', incoming: { company_name: 'Beta' }, matches: [{ company_name: 'Acme' }] };
	it('name_both_companies_for_a_moved_person', () => {
		expect(decisionLabel('merge', moved)).toBe('Keep them at Acme');
		expect(decisionLabel('move_company', moved)).toBe('Move them to Beta');
		expect(decisionLabel('create', moved)).toBe('Add as a new lead');
		expect(decisionLabel('skip', moved)).toBe('Leave this row out');
	});
	it('stay_as_they_were_for_every_other_doubt', () => {
		expect(decisionLabel('merge', { ...moved, reason: 'matches_two_people' })).toBe('Merge into this lead');
	});
});

describe('the one orange button of a review', () => {
	it('is_merge_or_a_plain_add', () => {
		expect(isMainChoice('merge', { reason: 'matches_two_people', choices: ['merge', 'create', 'skip'] })).toBe(true);
		expect(isMainChoice('create', { reason: 'bad_email', choices: ['create', 'skip'] })).toBe(true);
		expect(isMainChoice('create', { reason: 'matches_two_people', choices: ['merge', 'create', 'skip'] })).toBe(false);
	});
	it('is_none_for_a_clients_contact_with_no_match_or_several', () => {
		expect(isMainChoice('create', { reason: 'client_contact', choices: ['create', 'skip'] })).toBe(false);
		expect(isMainChoice('skip', { reason: 'client_contact', choices: ['create', 'skip'] })).toBe(false);
	});
});
