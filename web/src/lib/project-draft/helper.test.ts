import { describe, expect, it } from 'vitest';
import { filledByHelper, noteText, valueAt, type HelperFill } from './helper';

const fill: HelperFill = {
	id: 'd1',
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

	it('say in words what was not used', () => {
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
