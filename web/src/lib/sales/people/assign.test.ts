import { describe, expect, it } from 'vitest';
import { PEOPLE_MESSAGES } from './messages';
import { POOL, assignBody, canAssign, moveOptions, movedText, ownerText } from './assign';

// The sales lead (and Admin) assigns and moves people and companies by hand, and sees who has
// each person (design §5, §9.2; review P2).

const reps = [
	{ user_id: 'r1', name: 'Asha Rep' },
	{ user_id: 'r2', name: 'Meera Rep' }
];

describe('moving people by hand', () => {
	it('only_the_lead_or_admin_moves_people', () => {
		expect(canAssign({ sales_caps: ['sales.use', 'sales.see_all', 'sales.assign'] })).toBe(true);
		expect(canAssign({ sales_caps: ['sales.use', 'sales.assign'] })).toBe(false);
		expect(canAssign({ sales_caps: ['sales.use'] })).toBe(false);
		expect(canAssign({})).toBe(false);
	});

	it('the_choices_are_each_rep_or_nobody', () => {
		expect(moveOptions(reps)).toEqual([
			{ value: 'r1', label: 'Asha Rep' },
			{ value: 'r2', label: 'Meera Rep' },
			{ value: POOL, label: 'Nobody (unassigned)' }
		]);
	});

	it('the_request_names_the_rep_or_null_for_the_pool', () => {
		expect(assignBody({ personIds: ['p1', 'p2'] }, 'r1')).toEqual({ person_ids: ['p1', 'p2'], company_ids: [], to: 'r1' });
		expect(assignBody({ companyIds: ['c1'] }, POOL)).toEqual({ person_ids: [], company_ids: ['c1'], to: null });
	});

	it('says_what_moved_in_words', () => {
		expect(movedText({ people: 2, companies: 0 }, 'Asha Rep')).toBe('2 people moved to Asha Rep');
		expect(movedText({ people: 1, companies: 0 }, 'Asha Rep')).toBe('1 person moved to Asha Rep');
		expect(movedText({ people: 0, companies: 1 }, null)).toBe('1 company is unassigned now');
		expect(movedText({ people: 3, companies: 0 }, null)).toBe('3 people are unassigned now');
		expect(PEOPLE_MESSAGES.not_a_rep).toBe('Only a sales rep can receive leads.');
	});

	it('shows_who_has_each_person', () => {
		expect(ownerText({ owner_name: 'Asha Rep' })).toBe('Asha Rep');
		expect(ownerText({ owner_name: null })).toBe('Unassigned');
		expect(ownerText({})).toBe('Unassigned');
	});
});
