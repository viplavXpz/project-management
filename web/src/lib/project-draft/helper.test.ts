import { describe, expect, it } from 'vitest';
import { filledByHelper, moveFill, noteText, valueAt, type HelperFill } from './helper';

const fill: HelperFill = {
	id: 'd1',
	version: 1,
	fields: ['company', 'name', 'delivery_date', 'milestones[0].people', 'client_people[0]'],
	draft: {
		company: { name: 'Kestrel' },
		name: 'Spring film',
		delivery_date: '2027-02-26',
		assignments: [{ row: 0, people: ['u1'] }],
		client_people: [{ name: 'Riya', contact: 'riya@kestrel.example' }]
	},
	notes: []
};

describe('the helper’s marks', () => {
	it('mark what the helper filled while it holds that value', () => {
		expect(filledByHelper(fill, fill.draft, 'name')).toBe(true);
		expect(filledByHelper(fill, fill.draft, 'milestones[0].people')).toBe(true);
		expect(filledByHelper(fill, fill.draft, 'client_people[0]')).toBe(true);
		expect(filledByHelper(fill, fill.draft, 'round_limit')).toBe(false);
		expect(filledByHelper(null, fill.draft, 'name')).toBe(false);
	});

	it('go once the person changes the value', () => {
		const edited = {
			...fill.draft,
			name: 'Autumn film',
			delivery_date: '2027-03-05'
		};
		expect(filledByHelper(fill, edited, 'name')).toBe(false);
		expect(filledByHelper(fill, edited, 'delivery_date')).toBe(false);
		expect(filledByHelper(fill, edited, 'company')).toBe(true);
		// Spaces typed around a name are not a change.
		expect(filledByHelper(fill, { ...fill.draft, name: ' Spring film ' }, 'name')).toBe(true);
	});

	it('read people on a row wherever the draft keeps them', () => {
		// The screen writes the plan into the draft to set a row's dates: the people stay the helper's.
		const pinned = {
			...fill.draft,
			milestones: [{ name: 'Modelling', kind: 'internal' as const }]
		};
		expect(valueAt(pinned, 'milestones[0].people')).toEqual(['u1']);
		expect(filledByHelper(fill, pinned, 'milestones[0].people')).toBe(true);
		const another = {
			...fill.draft,
			assignments: [{ row: 0, people: ['u1', 'u2'] }]
		};
		expect(filledByHelper(fill, another, 'milestones[0].people')).toBe(false);
	});

	it('go with their row when rows are added, removed or moved', () => {
		const own: HelperFill = {
			...fill,
			fields: ['name', 'milestones[0]', 'milestones[0].people', 'milestones[1]'],
			draft: {
				milestones: [
					{ name: 'Modelling', kind: 'internal', people: ['u1'] },
					{ name: 'Lighting', kind: 'internal' },
					{ name: 'Final delivery', kind: 'delivery' }
				]
			}
		};
		// A new first row, and Lighting removed.
		const moved = moveFill(own, [null, 0, 2])!;
		expect(moved.fields).toEqual(['name', 'milestones[1]', 'milestones[1].people']);
		const now = {
			milestones: [
				{ name: 'Brief', kind: 'internal' as const },
				{ name: 'Modelling', kind: 'internal' as const, people: ['u1'] },
				{ name: 'Final delivery', kind: 'delivery' as const }
			]
		};
		expect(filledByHelper(moved, now, 'milestones[1]')).toBe(true);
		expect(filledByHelper(moved, now, 'milestones[1].people')).toBe(true);
		expect(filledByHelper(moved, now, 'milestones[0]')).toBe(false);
		// Renamed by the person: the row is theirs, the people on it still the helper's.
		const renamed = { milestones: now.milestones.map((m, i) => (i === 1 ? { ...m, name: 'Sculpt' } : m)) };
		expect(filledByHelper(moved, renamed, 'milestones[1]')).toBe(false);
		expect(filledByHelper(moved, renamed, 'milestones[1].people')).toBe(true);
		expect(moveFill(null, [0])).toBeNull();
	});

	it('say in words what was not used', () => {
		expect(noteText({ code: 'changed_meanwhile', field: 'delivery_date', given: 'delivery_date' })).toBe(
			'You changed the delivery date while the helper was working: yours was kept.'
		);
		expect(noteText({ code: 'changed_meanwhile', field: 'Lighting', given: 'Lighting' })).toBe('You changed Lighting while the helper was working: yours was kept.');
		expect(noteText({ code: 'people_left_out', field: 'milestones', given: 'Modelling', candidates: ['Asha Rao'] })).toBe(
			'Asha Rao was on Modelling, which is not in the plan any more.'
		);
		expect(
			noteText({
				code: 'ambiguous_person',
				field: 'assignments[0].people[0]',
				given: 'Neha',
				candidates: ['Neha Kapoor', 'Neha Singh']
			})
		).toBe('Neha could be Neha Kapoor or Neha Singh: choose on the plan.');
		expect(
			noteText({
				code: 'contact_not_typed',
				field: 'client_people[0].contact',
				given: 'Riya Shah'
			})
		).toBe('Riya Shah was left out: the helper may only use an email or number you typed.');
		expect(noteText({ code: 'unknown_field', field: 'colour', given: 'colour' })).toBe('');
	});
});
