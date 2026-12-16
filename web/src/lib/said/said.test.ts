import { describe, expect, it } from 'vitest';
import {
	choicesOf,
	isSmallTalk,
	noteAfter,
	planProblem,
	recordLabel,
	splitPaste,
	toggleChoice,
	type Choice,
	type Overview
} from './said';

const milestone = (over: object) => ({
	id: 'm1',
	position: 0,
	name: 'Hero film',
	kind: 'review',
	status: 'in_progress',
	planned_start: '2026-12-01',
	planned_end: '2026-12-10',
	dates_placeholder: false,
	...over
});
const overview = (over: { milestones?: object[]; project?: object } = {}): Overview =>
	({
		today: '2026-12-02',
		needs_you: [],
		waiting: [],
		project: { archived: false, plan_status: 'sent', name: 'Juniper', ...over.project },
		milestones: over.milestones ?? [
			milestone({
				review: { state: 'with_client', version_id: 'v1', client_number: 1 },
				comments: { open: 1, unassigned: 0, done: 1 }
			}),
			milestone({ id: 'm0', name: 'Modelling', kind: 'internal' }),
			milestone({
				id: 'm2',
				name: 'Final delivery',
				kind: 'delivery',
				planned_end: '2026-12-22',
				agreed_date: '2026-12-22',
				pending_change: { request_id: 'r1', kind: 'move', from: '2026-12-22', to: '2026-12-29', reason: 'x', requested_on: '2026-12-01' }
			})
		]
	}) as unknown as Overview;

describe('what can be recorded now', () => {
	it('offers_only_what_is_possible_plan_then_dates_then_versions', () => {
		const c = choicesOf(overview(), { record: true, sendPlan: true }, 2);
		expect(c.map((x) => x.label)).toEqual([
			'Yes to the plan',
			// Review 10.3: a "No" to the plan can be recorded too.
			'No, they want changes to the plan',
			'Yes to Tue 29 Dec for Final delivery',
			'No to Tue 29 Dec for Final delivery',
			'Approved Hero film, Version 1',
			'Changes to Hero film, Version 1'
		]);
		const plan = c[0] as Extract<Choice, { kind: 'plan' }>;
		expect(plan.version).toBe(2);
		// The internal milestone is never part of what the client agrees.
		expect(plan.dates.map((d) => d.name)).toEqual(['Hero film', 'Final delivery']);
		expect(c[1].kind).toBe('plan_no');
		expect((c[4] as Extract<Choice, { kind: 'approve' }>).notMade).toBe(2);
	});

	it('offers_nothing_without_the_right_or_in_the_archive', () => {
		expect(choicesOf(overview(), { record: false, sendPlan: true })).toEqual([]);
		expect(choicesOf(overview({ project: { archived: true } }), { record: true, sendPlan: true })).toEqual([]);
	});

	it('a_draft_plan_needs_the_right_to_send', () => {
		const draft = overview({ project: { plan_status: 'draft' } });
		expect(choicesOf(draft, { record: true, sendPlan: false }).some((c) => c.kind === 'plan')).toBe(false);
		const plan = choicesOf(draft, { record: true, sendPlan: true })[0] as Extract<Choice, { kind: 'plan' }>;
		expect(plan.version).toBeUndefined();
		expect(plan.label).toBe('Yes to the plan (it was not sent)');
	});

	it('a_confirmed_plan_and_an_approved_review_are_not_offered', () => {
		const done = overview({
			project: { plan_status: 'confirmed' },
			milestones: [milestone({ review: { state: 'approved', version_id: 'v1' } })]
		});
		expect(choicesOf(done, { record: true, sendPlan: true })).toEqual([]);
	});

	it('names_the_milestones_that_keep_the_plan_back', () => {
		const m = (name: string, over: object = {}) => ({ name, kind: 'review' as const, planned_end: '2026-12-10', dates_placeholder: false, ...over });
		const delivery = m('Final', { kind: 'delivery', planned_end: '2026-12-20' });
		expect(planProblem([], 'send')).toContain('milestone');
		expect(planProblem([m('A')], 'send')).toContain('final delivery');
		expect(planProblem([m('A', { dates_placeholder: true }), m('B', { dates_placeholder: true }), delivery], 'send')).toContain('A and B still have');
		expect(planProblem([m('A', { planned_end: '2026-12-21' }), delivery], 'send')).toContain('Final is due before A');
		expect(planProblem([m('A'), m('B', { kind: 'internal', dates_placeholder: true }), delivery], 'send')).toBeNull();
	});
});

describe('ticking', () => {
	const all = choicesOf(
		overview({
			milestones: [
				milestone({ review: { state: 'with_client', version_id: 'v1', client_number: 1 } }),
				milestone({ id: 'm3', name: 'Stills', review: { state: 'with_client', version_id: 'v2', client_number: 3 } }),
				milestone({ id: 'm2', name: 'Final', kind: 'delivery', pending_change: { request_id: 'r1', kind: 'move', from: '2026-12-22', to: '2026-12-29', reason: 'x', requested_on: '2026-12-01' } })
			]
		}),
		{ record: true, sendPlan: true },
		1
	);
	const by = (key: string) => all.find((c) => c.key === key)!;

	it('opposite_answers_exclude_each_other', () => {
		let t = toggleChoice([], by('date:r1:yes'), all);
		t = toggleChoice(t, by('date:r1:no'), all);
		expect(t).toEqual(['date:r1:no']);
		t = toggleChoice(t, by('version:v1:approve'), all);
		t = toggleChoice(t, by('version:v1:changes'), all);
		expect(t).toEqual(['date:r1:no', 'version:v1:changes']);
		expect(toggleChoice(t, by('date:r1:no'), all)).toEqual(['version:v1:changes']);
	});

	it('plan_and_date_go_together_but_one_approval_at_a_time', () => {
		let t = toggleChoice([], by('plan'), all);
		t = toggleChoice(t, by('date:r1:yes'), all);
		t = toggleChoice(t, by('version:v1:approve'), all);
		expect(t).toHaveLength(3);
		expect(toggleChoice(t, by('version:v2:approve'), all)).toEqual(['plan', 'date:r1:yes', 'version:v2:approve']);
		expect(toggleChoice(t, by('version:v2:changes'), all)).toHaveLength(4);
	});

	it('the_button_names_the_result', () => {
		expect(recordLabel([], 0)).toBe('Record');
		expect(recordLabel([by('plan')], 0)).toBe('Record confirmation');
		expect(recordLabel([by('date:r1:no')], 0)).toBe('Record no');
		expect(recordLabel([by('version:v1:approve')], 0)).toBe('Record approval');
		expect(recordLabel([by('version:v1:changes')], 2)).toBe('Record 2 comments');
		expect(recordLabel([by('version:v1:changes')], 0, 1)).toBe('Record 1 answer');
		expect(recordLabel([by('plan'), by('date:r1:yes')], 0)).toBe('Record 2 answers');
	});
});

describe('a pasted message', () => {
	it('each_line_is_a_comment_without_bullets_numbers_or_stamps', () => {
		expect(splitPaste('- Darker cap\r\n\n2. Crop the top\n• 2 more seconds at the end\n[10:21, 02/12/2026] Riya: Logo bigger').map((l) => l.text)).toEqual([
			'Darker cap',
			'Crop the top',
			'2 more seconds at the end',
			'Logo bigger'
		]);
	});

	it('greetings_thanks_praise_and_questions_start_unticked', () => {
		for (const t of ['Hi Lena,', 'Hi Lena, loved it overall!', 'Thanks', 'Thanks a lot!', 'Good morning', 'When can we see the next one?']) {
			expect(isSmallTalk(t), t).toBe(true);
		}
		for (const t of ['Make the cap darker', 'Hi Lena, make the cap darker', 'Ok make it red', 'Hi Lena, the cap must be darker. Also the logo.', 'Thanks for this. Please make the logo bigger and move it left', 'Can you make it darker?', 'Great, but the logo is too small on the bottle and on the box']) {
			expect(isSmallTalk(t), t).toBe(false);
		}
		expect(splitPaste('Thanks\nDarker')).toEqual([
			{ text: 'Thanks', on: false },
			{ text: 'Darker', on: true }
		]);
	});

	it('a_note_the_person_wrote_is_kept', () => {
		expect(noteAfter('', 'whatsapp')).toBe('Told me on WhatsApp');
		expect(noteAfter('Told me on WhatsApp', 'call')).toBe('Told me on a call');
		expect(noteAfter('Told me on a call', 'other')).toBe('');
		expect(noteAfter('Riya and Dev, 10 am', 'call')).toBe('Riya and Dev, 10 am');
	});
});
