import { describe, expect, it } from 'vitest';
import { canStart, columnError, duplicateTargets, isSheetName, mappingErrors, mappingStartsOpen, mappingSummary, setColumn, targetLabel, unrecognisedColumns } from './mapping';
import type { Mapping, Target } from './types';

describe('the mapping of columns', () => {
	it('a_column_can_be_remapped', () => {
		const m: Mapping = ['name', null, 'email'];
		const next = setColumn(m, 1, 'phone');
		expect(next).toEqual(['name', 'phone', 'email']);
		// The old mapping is not touched.
		expect(m).toEqual(['name', null, 'email']);
		expect(setColumn(next, 1, null)).toEqual(['name', null, 'email']);
	});

	it('two_columns_on_one_target_shows_an_error', () => {
		const m: Mapping = ['name', 'phone', 'phone', 'email'];
		expect(duplicateTargets(m)).toEqual(['phone']);
		expect(columnError(m, 1)).toBe('Another column is also set as phone.');
		expect(columnError(m, 2)).toBe('Another column is also set as phone.');
		expect(columnError(m, 0)).toBeNull();
		expect(columnError(m, 3)).toBeNull();
		expect(mappingErrors(m)).toEqual(['More than one column is set as phone.']);
		expect(canStart(m)).toBe(false);
	});

	it('start_is_disabled_until_name_and_one_of_phone_or_email_are_mapped', () => {
		expect(canStart([null, null])).toBe(false);
		expect(canStart(['name', null])).toBe(false);
		expect(mappingErrors(['name', null])).toEqual(['Choose a phone or email column.']);
		expect(canStart(['phone', null])).toBe(false);
		expect(mappingErrors(['phone', null])).toEqual(['Choose the column that holds the name.']);
		expect(canStart(['name', 'phone'])).toBe(true);
		expect(canStart(['name', 'email'])).toBe(true);
		// A first and last name are a name.
		expect(canStart(['first_name', 'last_name', 'email'])).toBe(true);
		// A column of the company's phone alone is enough to reach them.
		expect(canStart(['name', 'corporate_phone'])).toBe(true);
	});

	it('names_the_targets_in_plain_words', () => {
		expect(targetLabel('corporate_phone')).toBe('Company phone');
		expect(targetLabel('follow_up_date')).toBe('Next action date');
	});
});

describe('the folded mapping', () => {
	const col = (header: string, target: Target | null) => ({ header, sample: [], target });

	it('says_all_columns_recognised_and_stays_folded_when_each_one_has_a_meaning', () => {
		const cols = [col('Name', 'name'), col('Phone', 'phone')];
		expect(unrecognisedColumns(cols)).toEqual([]);
		expect(mappingSummary(cols)).toBe('All 2 columns recognised');
		expect(mappingStartsOpen(cols)).toBe(false);
	});

	it('opens_by_itself_and_names_the_count_when_a_column_was_not_recognised', () => {
		const cols = [col('Name', 'name'), col('Phone', 'phone'), col('Zodiac', null)];
		expect(unrecognisedColumns(cols)).toEqual([2]);
		expect(mappingSummary(cols)).toBe('1 of 3 columns not recognised');
		expect(mappingStartsOpen(cols)).toBe(true);
	});

	it('one_column_reads_in_the_singular', () => {
		expect(mappingSummary([col('Name', 'name')])).toBe('The column is recognised');
	});

	it('opens_when_the_file_cannot_be_started_as_it_is_even_if_every_column_is_recognised', () => {
		// Recognised, but nothing holds a phone or email: the person has to look.
		const cols = [col('Name', 'name'), col('Title', 'job_title')];
		expect(mappingStartsOpen(cols)).toBe(true);
	});
});

describe('the sheet drop zone', () => {
	it('takes_csv_and_excel_names_and_nothing_else', () => {
		expect(isSheetName('Leads.CSV')).toBe(true);
		expect(isSheetName('leads.xlsx')).toBe(true);
		expect(isSheetName('leads.tsv')).toBe(true);
		expect(isSheetName('photo.png')).toBe(false);
		expect(isSheetName('leads')).toBe(false);
	});
});
