import { describe, expect, it } from 'vitest';
import { CANNOT_FINISH, cannotFinishLine, draftsLine, needButton, needLine, needsHeading } from './needs';
import type { NeedItem } from './types';

const TODAY = '2026-12-01';

function item(extra: Partial<NeedItem>): NeedItem {
	return {
		key: 'k',
		kind: 'review',
		project_id: 'p1',
		project_name: 'Alpha',
		subject_id: 'v2',
		since_on: '2026-11-30',
		can_act: true,
		can_finish: true,
		blocked_by_plan: false,
		href: '/projects/p1/versions/v2',
		...extra
	} as NeedItem;
}

const review = item({
	kind: 'review',
	milestone_name: 'Hero film',
	client_number: 2,
	version_id: 'v2',
	due_on: '2026-12-02'
});
const plan = item({ kind: 'confirm_plan', plan_version: 1, plan_update: false, href: '/projects/p1#plan' });
const move = item({
	kind: 'decide_date_change',
	change_kind: 'move',
	milestone_name: 'Final delivery',
	from: '2026-12-15',
	to: '2026-12-22',
	href: '/projects/p1#change-c1'
});

describe('needs_item_lines', () => {
	it('a review reads the version, the milestone and when feedback is due', () => {
		expect(needLine(review, TODAY)).toBe('Review Version 2 of Hero film · feedback due Wed 2 Dec (18:00 IST)');
		expect(needLine(review, '2026-12-03')).toBe('Review Version 2 of Hero film · feedback was due Wed 2 Dec');
		expect(needLine({ ...review, due_on: '2026-12-01' }, TODAY)).toBe(
			'Review Version 2 of Hero film · feedback due Tue 1 Dec (18:00 IST)'
		);
		expect(needLine({ ...review, due_on: undefined }, TODAY)).toBe('Review Version 2 of Hero film');
		expect(needLine({ ...review, client_number: undefined, due_on: undefined }, TODAY)).toBe(
			'Review the new version of Hero film'
		);
	});

	it('the plan and a date change say when they are due, as the reminders do (SPEC-3)', () => {
		expect(needLine({ ...plan, due_on: '2026-12-03' }, TODAY)).toBe('Please confirm the plan · due Thu 3 Dec');
		expect(needLine({ ...plan, due_on: '2026-11-30' }, TODAY)).toBe('Please confirm the plan · was due Mon 30 Nov');
		expect(needLine({ ...move, due_on: '2026-12-03' }, TODAY)).toBe(
			'The studio asks to move Final delivery from Tue 15 Dec to Tue 22 Dec · due Thu 3 Dec'
		);
	});

	it('the plan and each kind of date change', () => {
		expect(needLine(plan, TODAY)).toBe('Please confirm the plan');
		expect(needLine({ ...plan, plan_update: true }, TODAY)).toBe('Please confirm the updated plan');
		expect(needLine(move, TODAY)).toBe('The studio asks to move Final delivery from Tue 15 Dec to Tue 22 Dec');
		expect(needLine({ ...move, change_kind: 'remove', to: undefined }, TODAY)).toBe(
			'The studio asks to remove Final delivery'
		);
		expect(needLine({ ...move, change_kind: 'make_internal', to: undefined }, TODAY)).toBe(
			'The studio asks to make Final delivery internal'
		);
	});

	it('drafts are counted, one draft is singular, none says nothing', () => {
		expect(draftsLine({ ...review, drafts: 3 })).toBe('Your team has 3 draft comments waiting to be sent');
		expect(draftsLine({ ...review, drafts: 1 })).toBe('Your team has 1 draft comment waiting to be sent');
		expect(draftsLine({ ...review, drafts: 0 })).toBe('');
		expect(draftsLine(review)).toBe('');
	});
});

describe('needs_cannot_finish_sentences', () => {
	it('the three sentences of D3, verbatim', () => {
		expect(CANNOT_FINISH).toEqual({
			confirm_plan: 'A client lead confirms this here, or tells the studio, who records it for you.',
			decide_date_change: 'A client lead decides this here, or tells the studio, who records it for you.',
			review: 'A client lead approves or sends the feedback here, or tells the studio, who records it for you.'
		});
		expect(cannotFinishLine({ ...plan, can_act: false, can_finish: false })).toBe(CANNOT_FINISH.confirm_plan);
		expect(cannotFinishLine({ ...move, can_act: false, can_finish: false })).toBe(
			CANNOT_FINISH.decide_date_change
		);
		// A reviewer who can comment but not finish still reads who finishes it.
		expect(cannotFinishLine({ ...review, can_act: true, can_finish: false })).toBe(CANNOT_FINISH.review);
		expect(cannotFinishLine(review)).toBe('');
	});
});

describe('needs_buttons_and_heading', () => {
	it('button labels per kind (D5)', () => {
		expect(needButton(plan)).toBe('Confirm plan');
		expect(needButton(move)).toBe('Approve date change');
		expect(needButton({ ...move, change_kind: 'remove' })).toBe('Decide on the change');
		expect(needButton({ ...move, change_kind: 'make_internal' })).toBe('Decide on the change');
		expect(needButton(review)).toBe('Open the review');
	});

	it('the heading follows what the person can do (D7)', () => {
		expect(needsHeading([])).toBe('Nothing is waiting for you');
		expect(needsHeading([plan, review])).toBe('Your action');
		expect(
			needsHeading([
				{ ...plan, can_act: false, can_finish: false },
				{ ...review, can_act: true, can_finish: false }
			])
		).toBe('Your action');
		expect(needsHeading([{ ...plan, can_act: false, can_finish: false }])).toBe('Waiting for your client lead');
	});

	it('never says overdue or late', () => {
		const out = [
			needLine(review, '2027-01-30'),
			needLine(plan, TODAY),
			needLine(move, TODAY),
			...Object.values(CANNOT_FINISH),
			needsHeading([review]),
			needsHeading([{ ...review, can_act: false }]),
			draftsLine({ ...review, drafts: 2 })
		]
			.join(' ')
			.toLowerCase();
		expect(out).not.toMatch(/overdue|\blate\b/);
	});
});

describe('fix round words', () => {
	const change = item({ kind: 'decide_date_change', change_kind: 'move', blocked_by_plan: true });
	it('P-8: a date change that waits for the plan says so on its button', () => {
		expect(needButton(change)).toBe('Confirm the plan first');
		expect(needButton({ ...change, blocked_by_plan: false })).toBe('Approve date change');
	});
	it('P-2: with no client lead the sentence says the studio is waiting', async () => {
		const { NO_LEAD, waitingHeading } = await import('./needs');
		const none = item({ can_act: false, can_finish: false, client_lead_present: false });
		expect(cannotFinishLine(none)).toBe(NO_LEAD);
		expect(cannotFinishLine({ ...none, client_lead_present: true })).toBe(CANNOT_FINISH.review);
		expect(waitingHeading([none])).toBe('Waiting for the studio to hear from your team');
		expect(waitingHeading([none, { ...none, client_lead_present: true }])).toBe('Waiting for your client lead');
	});
	it('C-2: an item the person cannot open has no link', async () => {
		const { needHref } = await import('./needs');
		expect(needHref(item({}))).toBe('/projects/p1/versions/v2');
		expect(needHref(item({ can_open: false }))).toBeNull();
		expect(needHref(item({ href: undefined }))).toBeNull();
	});
});
