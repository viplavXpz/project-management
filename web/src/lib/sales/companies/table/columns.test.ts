import { describe, expect, it } from 'vitest';
import { COMPANY_COLUMN_IDS, companyColumns, countryChoices, dayText, patchField, peopleText, refusalText, stageChoice, withStage, type CompanyRow } from './columns';

const company: CompanyRow = {
	id: 'c1',
	name: 'Brightleaf',
	website: null,
	location: 'Dubai',
	country: 'AE',
	segment: 'Audio',
	sub_segment: null,
	client_since: null,
	people_count: 4,
	rep_count: 2
};

describe('the columns', () => {
	it('are the contract eleven, in order, with Stage and Reps and no Owner', () => {
		const ids = companyColumns({})
			.filter((c) => !c.filterOnly)
			.map((c) => c.id);
		expect(ids).toEqual([...COMPANY_COLUMN_IDS]);
		expect(ids).not.toContain('owner');
		expect(ids).toHaveLength(11);
	});

	it('start with Name, Stage, People, Reps, Open leads, Country', () => {
		const cols = companyColumns({});
		expect(cols.filter((c) => c.alwaysShown || c.defaultShown).map((c) => c.id)).toEqual(['name', 'stage', 'people', 'reps', 'open_leads', 'country']);
	});

	it('edit Name, Website, Location, Country and Segment, and nothing the tool works out', () => {
		const edit = companyColumns({})
			.filter((c) => c.editable)
			.map((c) => c.id);
		expect(edit.sort()).toEqual(['country', 'location', 'name', 'segment', 'website']);
	});

	it('edit nothing in a preview', () => {
		expect(companyColumns({ editable: false }).some((c) => c.editable)).toBe(false);
	});

	it('switch sorting and filtering off for the previous server', () => {
		const cols = companyColumns({ legacy: true });
		expect(cols.some((c) => c.sortable || c.filterable)).toBe(false);
		expect(companyColumns({}).every((c) => (c.filterOnly || c.sortable) && c.filterable)).toBe(true);
	});

	it('filter by Market, without a Market column', () => {
		const market = companyColumns({}).find((c) => c.id === 'market')!;
		expect([market.label, market.kind, market.filterOnly, market.sortable]).toEqual(['Market', 'choice', true, false]);
		expect(market.options?.map((o) => o.value)).toEqual(['india', 'international']);
	});

	it('say Prospect or Client from when it became a client', () => {
		const stage = companyColumns({}).find((c) => c.id === 'stage')!;
		expect(stage.text?.(company)).toBe('Prospect');
		expect(stage.value?.(company)).toBe('prospect');
		expect(stage.text?.({ ...company, client_since: '2026-12-01T00:00:00Z' })).toBe('Client');
		expect(stage.value?.({ ...company, client_since: '2026-12-01T00:00:00Z' })).toBe('client');
		expect(stage.options?.map((o) => o.label)).toEqual(['Prospect', 'Client']);
	});

	it('show the number of reps, read-only', () => {
		const reps = companyColumns({}).find((c) => c.id === 'reps')!;
		expect(reps.label).toBe('Reps');
		expect(reps.editable).toBe(false);
		expect(reps.text?.(company)).toBe('2');
		expect(reps.text?.({ ...company, rep_count: undefined })).toBe('');
	});

	it('read the counts and dates the previous list does not send as empty, not as a lie', () => {
		const cols = companyColumns({});
		expect(cols.find((c) => c.id === 'open_leads')!.text?.(company)).toBe('');
		expect(cols.find((c) => c.id === 'last_activity')!.text?.(company)).toBe('');
		expect(cols.find((c) => c.id === 'open_leads')!.text?.({ ...company, open_leads: 0 })).toBe('0');
	});
});

describe('words and bodies', () => {
	it('counts people', () => {
		expect(peopleText(1)).toBe('1 person');
		expect(peopleText(4)).toBe('4 people');
	});

	it('reads the stage filter, and sets it without losing the others', () => {
		const country = { column: 'country', cond: 'any_of', values: ['IN'] };
		expect(stageChoice([])).toBe('all');
		expect(stageChoice([country, { column: 'stage', cond: 'any_of', values: ['client'] }])).toBe('client');
		expect(stageChoice([{ column: 'stage', cond: 'any_of', values: ['prospect'] }])).toBe('prospect');
		expect(stageChoice([{ column: 'stage', cond: 'any_of', values: ['prospect', 'client'] }])).toBe('all');
		expect(withStage([country], 'prospect')).toEqual([country, { column: 'stage', cond: 'any_of', values: ['prospect'] }]);
		expect(withStage([{ column: 'stage', cond: 'any_of', values: ['prospect'] }, country], 'client')).toEqual([country, { column: 'stage', cond: 'any_of', values: ['client'] }]);
		expect(withStage([{ column: 'stage', cond: 'any_of', values: ['prospect'] }, country], 'all')).toEqual([country]);
	});

	it('sends a text or choice cell to the company field of the same name only', () => {
		expect(patchField('segment')).toBe('segment');
		expect(patchField('country')).toBe('country');
		expect(patchField('people')).toBeNull();
		expect(patchField('owner')).toBeNull();
		expect(patchField('stage')).toBeNull();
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
