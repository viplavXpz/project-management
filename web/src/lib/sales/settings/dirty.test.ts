import { describe, expect, it } from 'vitest';
import { isDirty, nothingToSave, saveChanged, snapshot } from './dirty';

describe('isDirty', () => {
	it('is_false_until_a_value_differs_from_what_was_loaded_or_saved', () => {
		const base = snapshot({ a: 1, b: 'x' });
		expect(isDirty({ a: 1, b: 'x' }, base)).toBe(false);
		expect(isDirty({ a: 2, b: 'x' }, base)).toBe(true);
	});
	it('is_false_before_anything_is_loaded', () => {
		expect(isDirty({ a: 1 }, null)).toBe(false);
	});
});

describe('saveChanged', () => {
	const part = (name: string, dirty: boolean, ok: boolean, log: string[]) => ({
		name,
		dirty: () => dirty,
		save: async () => {
			log.push(name);
			return ok;
		}
	});
	it('saves_only_the_forms_that_changed_one_request_each', async () => {
		const log: string[] = [];
		const r = await saveChanged([part('day', true, true, log), part('follow-ups', false, true, log)]);
		expect(log).toEqual(['day']);
		expect(r).toEqual({ saved: ['day'], failed: [] });
	});
	it('saves_both_when_both_changed_and_reports_the_one_that_failed', async () => {
		const log: string[] = [];
		const r = await saveChanged([part('day', true, false, log), part('follow-ups', true, true, log)]);
		expect(log).toEqual(['day', 'follow-ups']);
		expect(r).toEqual({ saved: ['follow-ups'], failed: ['day'] });
	});
	it('does_nothing_when_nothing_changed', async () => {
		const log: string[] = [];
		expect(await saveChanged([part('day', false, true, log)])).toEqual({ saved: [], failed: [] });
		expect(log).toEqual([]);
	});
});

describe('nothingToSave', () => {
	it('says_so_until_a_form_changes', () => {
		expect(nothingToSave([{ dirty: () => false }, { dirty: () => false }])).toBe('Nothing has changed.');
		expect(nothingToSave([{ dirty: () => false }, { dirty: () => true }])).toBe('');
	});
});
