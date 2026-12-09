import { describe, expect, it } from 'vitest';
import { canStart, columnError, duplicateTargets, mappingErrors, setColumn, targetLabel } from './mapping';
import type { Mapping } from './types';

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
		expect(targetLabel('follow_up_date')).toBe('Follow-up date');
	});
});
