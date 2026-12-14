import { describe, expect, it } from 'vitest';
import { COMPANY_COLUMN_IDS, assignOne, companyColumns, countryChoices, dayText, moveSentence, patchField, peopleText, refusalText, type CompanyRow } from './columns';

const reps = [
	{ value: 'u-rina', label: 'Rina' },
	{ value: 'u-arjun', label: 'Arjun' }
];
const company: CompanyRow = {
	id: 'c1',
	name: 'Brightleaf',
	website: null,
	location: 'Dubai',
	country: 'AE',
	segment: 'Audio',
	sub_segment: null,
	client_company_id: null,
	people_count: 4,
	owner_id: 'u-arjun',
	owner_name: 'Arjun'
};

describe('the columns', () => {
	it('are the contract ten for the sales lead, in order', () => {
		const ids = companyColumns({ seeAll: true, canAssign: true, reps }).map((c) => c.id);
		expect(ids).toEqual([...COMPANY_COLUMN_IDS]);
	});

	it('have no Owner for a rep', () => {
		const ids = companyColumns({ seeAll: false, canAssign: false, reps: [] }).map((c) => c.id);
		expect(ids).not.toContain('owner');
		expect(ids).toHaveLength(9);
	});

	it('start with Name, People, Open leads, Owner, Country', () => {
		const cols = companyColumns({ seeAll: true, canAssign: true, reps });
		expect(cols.filter((c) => c.alwaysShown || c.defaultShown).map((c) => c.id)).toEqual(['name', 'people', 'open_leads', 'owner', 'country']);
	});

	it('edit Name, Website, Location, Country, Segment and Owner, and nothing the tool works out', () => {
		const edit = companyColumns({ seeAll: true, canAssign: true, reps })
			.filter((c) => c.editable)
			.map((c) => c.id);
		expect(edit.sort()).toEqual(['country', 'location', 'name', 'owner', 'segment', 'website']);
	});

	it('leave Owner unedited for who may not move companies by hand', () => {
		const owner = companyColumns({ seeAll: true, canAssign: false, reps }).find((c) => c.id === 'owner')!;
		expect(owner.editable).toBe(false);
	});

	it('edit nothing in a preview', () => {
		expect(companyColumns({ seeAll: true, canAssign: true, reps, editable: false }).some((c) => c.editable)).toBe(false);
	});

	it('switch sorting and filtering off for the previous server', () => {
		const cols = companyColumns({ seeAll: true, canAssign: true, reps, legacy: true });
		expect(cols.some((c) => c.sortable || c.filterable)).toBe(false);
		expect(companyColumns({ seeAll: true, canAssign: true, reps }).every((c) => c.sortable && c.filterable)).toBe(true);
	});

	it('show an Owner change at once, with the rep named', () => {
		const owner = companyColumns({ seeAll: true, canAssign: true, reps }).find((c) => c.id === 'owner')!;
		expect(owner.toPatch?.('u-rina', company)).toEqual({ owner_id: 'u-rina', owner_name: 'Rina' });
		expect(owner.toPatch?.('', company)).toEqual({ owner_id: null, owner_name: null });
		expect(owner.text?.({ ...company, owner_name: null })).toBe('Unassigned');
	});

	it('read the counts and dates the previous list does not send as empty, not as a lie', () => {
		const cols = companyColumns({ seeAll: false, canAssign: false, reps: [] });
		expect(cols.find((c) => c.id === 'open_leads')!.text?.(company)).toBe('');
		expect(cols.find((c) => c.id === 'last_activity')!.text?.(company)).toBe('');
		expect(cols.find((c) => c.id === 'open_leads')!.text?.({ ...company, open_leads: 0 })).toBe('0');
	});
});

describe('words and bodies', () => {
	it('says what moves before saving', () => {
		expect(moveSentence(company, 'Rina')).toBe('Moves 4 people at Brightleaf to Rina');
		expect(moveSentence({ name: 'Solo', people_count: 1 }, 'Rina')).toBe('Moves 1 person at Solo to Rina');
		expect(moveSentence({ name: 'Empty', people_count: 0 }, 'Rina')).toBe('Moves Empty to Rina');
		expect(moveSentence(company, null)).toBe('Leaves 4 people at Brightleaf with no owner');
		expect(peopleText(1)).toBe('1 person');
	});

	it('moves one company with the existing assign body, "" being the pool', () => {
		expect(assignOne('c1', 'u-rina')).toEqual({ person_ids: [], company_ids: ['c1'], to: 'u-rina' });
		expect(assignOne('c1', '')).toEqual({ person_ids: [], company_ids: ['c1'], to: null });
	});

	it('sends a text or choice cell to the company field of the same name only', () => {
		expect(patchField('segment')).toBe('segment');
		expect(patchField('country')).toBe('country');
		expect(patchField('people')).toBeNull();
		expect(patchField('owner')).toBeNull();
	});

	it('writes a day as "Mon 14 Dec" and nothing as nothing', () => {
		expect(dayText('2026-12-14')).toBe('Mon 14 Dec');
		expect(dayText('2026-12-14T09:30:00Z')).toBe('Mon 14 Dec');
		// 21:00 UTC is 02:30 the next day in India.
		expect(dayText('2026-12-14T21:00:00Z')).toBe('Tue 15 Dec');
		expect(dayText(null)).toBe('');
		expect(dayText('not a date')).toBe('');
	});

	it('names the countries by name, with their codes as values', () => {
		const all = countryChoices();
		expect(all.find((c) => c.value === 'IN')?.label).toBe('India');
		expect(all.find((c) => c.value === 'AE')?.label).toBe('United Arab Emirates');
		expect(all.some((c) => c.value === 'ZZ')).toBe(false);
	});

	it('uses the contract sentences for refusals, and the server message when it sent one', () => {
		expect(refusalText('stale')).toBe('This changed while you were looking. It has been reloaded; try again.');
		expect(refusalText('invalid_filter', 'Filter 3 (tries): many is not a number.')).toBe('Filter 3 (tries): many is not a number.');
		expect(refusalText('not_a_rep')).toBe('That person does not take leads.');
		expect(refusalText(null)).toBe('That could not be done. Try again.');
	});
});
