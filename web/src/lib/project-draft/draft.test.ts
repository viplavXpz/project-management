import { describe, expect, it } from 'vitest';
import {
	accept,
	about,
	addRow,
	alignDelivery,
	candidateHint,
	changeRow,
	changedFrom,
	issueText,
	moveRow,
	onRows,
	onScreen,
	ownPlan,
	peopleOn,
	pinPlan,
	planEdited,
	planMatches,
	removeRow,
	requestOf,
	rowDates,
	rowPinned,
	setPeople,
	setRowDates,
	setTemplate,
	settingsLines,
	startDraft,
	stillNeeded,
	suggestionLabel,
	unpinRow,
	type DraftCandidate,
	type DraftPreview,
	type ProjectDraft
} from './draft';

const TODAY = '2026-12-17';

function preview(extra: Partial<DraftPreview> = {}): DraftPreview {
	return {
		ready: true,
		missing: [],
		assumed: ['template'],
		issues: [],
		suggestions: [],
		client_people: [],
		people: [],
		settings: { round_limit: 3, round_mode: 'project', feedback_send_mode: 'any_member', share_by: 'artist', qc_required: false },
		template: { id: 't-film', name: 'Product film' },
		plan: [
			{ name: 'Modelling', kind: 'internal', start: '2027-01-04', end: '2027-01-15', length_days: 8, dates_worked_out: true, added: false, people: [] },
			{ name: 'Layout review', kind: 'review', start: '2027-01-18', end: '2027-01-22', dates_worked_out: true, added: false, people: [] },
			{ name: 'Final delivery', kind: 'delivery', start: '2027-02-26', end: '2027-02-26', dates_worked_out: true, added: false, people: [] }
		],
		...extra
	};
}

describe('starting a draft', () => {
	it('starts_empty_but_for_the_name_the_link_gave', () => {
		expect(startDraft()).toEqual({});
		expect(startDraft({ name: 'Spring film' })).toEqual({ name: 'Spring film' });
		expect(startDraft({ name: 'x'.repeat(300) }).name).toHaveLength(120);
	});

	it('says_what_is_still_needed_for_create', () => {
		expect(stillNeeded({})).toEqual(['a client', 'a project name', 'a delivery date']);
		expect(stillNeeded({ company: { name: '  ' }, name: 'A', delivery_date: '2027-01-01' })).toEqual(['a client']);
		expect(stillNeeded({ company: { id: 'c1' }, name: 'A', delivery_date: '2027-01-01' })).toEqual([]);
	});
});

describe('what is sent', () => {
	it('drops_empty_client_rows_and_numbers_the_rest_as_the_screen_does', () => {
		const d: ProjectDraft = {
			company: { name: '' },
			name: 'Film',
			job_type: ' ',
			client_people: [
				{ name: '', contact: '' },
				{ name: ' Riya ', contact: ' riya@kestrel.example ' },
				{ name: '', contact: ' ', phone: ' ' },
				{ name: 'Dev', contact: '' },
				{ name: '', contact: '', phone: '+91 98765 43210' }
			]
		};
		const { body, clientRows } = requestOf(d);
		expect(body.company).toBeUndefined();
		expect(body.job_type).toBeUndefined();
		// A WhatsApp number alone is not an empty row; a blank one is not sent.
		expect(body.client_people).toEqual([
			{ name: 'Riya', contact: 'riya@kestrel.example' },
			{ name: 'Dev', contact: '' },
			{ name: '', contact: '', phone: '+91 98765 43210' }
		]);
		expect(clientRows).toEqual([1, 3, 4]);
		// The server's second row is the screen's fourth.
		const issues = onScreen([{ code: 'invalid_identifier', field: 'client_people[1].contact', blocking: true }], clientRows);
		expect(issues[0].field).toBe('client_people[3].contact');
	});

	it('keeps_null_template_apart_from_no_template_given', () => {
		expect('template_id' in requestOf({ name: 'A' }).body).toBe(false);
		expect(JSON.parse(JSON.stringify(requestOf({ template_id: null }).body)).template_id).toBeNull();
	});
});

describe('editing the plan', () => {
	it('a_template_change_starts_the_plan_again', () => {
		const d: ProjectDraft = { name: 'A', milestones: [{ name: 'X', kind: 'internal' }], assignments: [{ row: 0, people: ['u1'] }] };
		expect(setTemplate(d, 't2')).toEqual({ name: 'A', template_id: 't2' });
		expect(setTemplate(d, null)).toEqual({ name: 'A', template_id: null });
	});

	it('a_date_edit_writes_the_plan_in_and_keeps_the_template', () => {
		const p = preview();
		const d = setRowDates({ name: 'A' }, p, 1, { start: '2027-01-19', end: '2027-01-29' });
		expect(d.template_id).toBe('t-film');
		expect(d.milestones).toEqual([
			{ name: 'Modelling', kind: 'internal', length_days: 8 },
			{ name: 'Layout review', kind: 'review', start: '2027-01-19', end: '2027-01-29' },
			{ name: 'Final delivery', kind: 'delivery' }
		]);
		expect(rowPinned(d, 1)).toBe(true);
		expect(rowPinned(d, 0)).toBe(false);
		// Worked out again from the delivery.
		expect(rowPinned(unpinRow(d, 1), 1)).toBe(false);
		// Pinning twice keeps what was there.
		expect(pinPlan(d, p)).toBe(d);
	});

	it('the_final_delivery_row_is_the_delivery_date', () => {
		const d = setRowDates({ delivery_date: '2027-02-26' }, preview(), 2, { start: '2027-03-05', end: '2027-03-05' });
		expect(d).toEqual({ delivery_date: '2027-03-05' });
	});

	it('people_go_on_rows_by_their_place_and_replace_the_rows_own', () => {
		let d: ProjectDraft = { milestones: [{ name: 'X', kind: 'internal', people: ['u1'] }] };
		expect(peopleOn(d, 0)).toEqual(['u1']);
		d = setPeople(d, 0, ['u2', 'u2', 'u3']);
		expect(d.milestones?.[0].people).toEqual([]);
		expect(d.assignments).toEqual([{ row: 0, people: ['u2', 'u3'] }]);
		d = setPeople(d, 2, ['u4']);
		d = setPeople(d, 0, []);
		expect(d.assignments).toEqual([{ row: 2, people: ['u4'] }]);
	});

	it('a_final_delivery_with_dates_of_its_own_follows_the_delivery_date', () => {
		const at = (start: string | null, end: string | null, day: string) => alignDelivery({ delivery_date: day, milestones: [{ name: 'Final delivery', kind: 'delivery', start, end }] }).milestones?.[0];
		expect(at('2027-01-29', '2027-01-29', '2027-02-05')).toMatchObject({ start: '2027-02-05', end: '2027-02-05' });
		expect(at('2027-01-25', '2027-01-29', '2027-02-05')).toMatchObject({ start: '2027-01-25', end: '2027-02-05' });
		expect(at('2027-01-25', '2027-01-29', '2027-01-20')).toMatchObject({ start: null, end: '2027-01-20' });
		expect(at(null, null, '2027-02-05')).toMatchObject({ start: null, end: null });
	});

	it('people_on_a_templates_plan_name_the_template', () => {
		expect(setPeople({}, 0, ['u1'], preview())).toEqual({ assignments: [{ row: 0, people: ['u1'] }], template_id: 't-film' });
		expect(setPeople({}, 0, [], preview()).template_id).toBeUndefined();
		expect(setPeople({ template_id: null }, 0, ['u1'], preview({ template: undefined })).template_id).toBeNull();
	});

	it('suggestions_are_taken_in_one_press', () => {
		const d: ProjectDraft = { delivery_date: '2026-12-18', assignments: [{ row: 1, people: ['u1'] }] };
		expect(accept(d, { code: 'later_delivery', field: 'delivery_date', date: '2027-01-08' }).delivery_date).toBe('2027-01-08');
		expect(accept(d, { code: 'working_delivery', field: 'delivery_date', date: '2026-12-17' }).delivery_date).toBe('2026-12-17');
		expect(peopleOn(accept(d, { code: 'assign', field: 'milestones[1].people', user_id: 'u2', name: 'Dev Mehta' }), 1)).toEqual(['u1', 'u2']);
		expect(accept(d, { code: 'use_template', field: 'template_id', template_id: 't1' }).template_id).toBe('t1');
		expect(accept({ company: { name: 'Kestrel' } }, { code: 'use_company', field: 'company', company_id: 'c1' }).company).toEqual({ id: 'c1' });
		expect(accept(d, { code: 'unknown', field: 'x' })).toBe(d);
	});
});

describe('the person’s own milestones', () => {
	/** Asha models, Neha reviews, Dev delivers; the review's dates were set. */
	const draft: ProjectDraft = {
		name: 'A',
		template_id: 't-film',
		milestones: [
			{ name: 'Modelling', kind: 'internal', length_days: 8, people: ['asha'] },
			{ name: 'Layout review', kind: 'review', start: '2027-01-19', end: '2027-01-29' },
			{ name: 'Final delivery', kind: 'delivery' }
		],
		assignments: [
			{ row: 1, people: ['neha'] },
			{ row: 2, people: ['dev'] }
		]
	};
	const who = (d: ProjectDraft) => Object.fromEntries((d.milestones ?? []).map((m, i) => [m.name, peopleOn(d, i)]));
	const names = (d: ProjectDraft) => (d.milestones ?? []).map((m) => m.name);

	it('people_and_dates_follow_their_milestone_through_add_remove_and_move', () => {
		const added = addRow(draft, preview(), 0);
		expect(names(added.draft)).toEqual(['', 'Modelling', 'Layout review', 'Final delivery']);
		expect(added.order).toEqual([null, 0, 1, 2]);
		expect(who(added.draft)).toEqual({ '': [], Modelling: ['asha'], 'Layout review': ['neha'], 'Final delivery': ['dev'] });
		expect(added.draft.milestones?.[2]).toMatchObject({ start: '2027-01-19', end: '2027-01-29' });

		const moved = moveRow(added.draft, preview(), 2, -1);
		expect(names(moved.draft)).toEqual(['', 'Layout review', 'Modelling', 'Final delivery']);
		expect(moved.order).toEqual([0, 2, 1, 3]);
		expect(who(moved.draft)).toEqual({ '': [], 'Layout review': ['neha'], Modelling: ['asha'], 'Final delivery': ['dev'] });
		expect(moved.draft.milestones?.[1]).toMatchObject({ start: '2027-01-19' });
		expect(moved.draft.milestones?.[2]).toMatchObject({ length_days: 8 });

		const removed = removeRow(moved.draft, preview(), 0);
		expect(removed.order).toEqual([1, 2, 3]);
		expect(who(removed.draft)).toEqual({ 'Layout review': ['neha'], Modelling: ['asha'], 'Final delivery': ['dev'] });
		const gone = removeRow(removed.draft, preview(), 0);
		expect(who(gone.draft)).toEqual({ Modelling: ['asha'], 'Final delivery': ['dev'] });
		// People chosen after all that, then another change: still on their own row.
		const put = setPeople(gone.draft, 0, ['asha', 'kim']);
		expect(who(addRow(put, preview(), 0).draft)).toEqual({ '': [], Modelling: ['asha', 'kim'], 'Final delivery': ['dev'] });
	});

	it('people_put_on_a_templates_rows_follow_them_too', () => {
		const d: ProjectDraft = { assignments: [{ row: 0, people: ['asha'] }, { row: 1, people: ['neha'] }] };
		const next = moveRow(d, preview(), 0, 1).draft;
		expect(next.template_id).toBe('t-film');
		expect(who(next)).toEqual({ 'Layout review': ['neha'], Modelling: ['asha'], 'Final delivery': [] });
		expect(next.assignments).toBeUndefined();
	});

	it('renames_and_changes_a_kind_in_place', () => {
		expect(changeRow(draft, preview(), 0, { name: 'Sculpt ' }).draft.milestones?.[0]).toEqual({ name: 'Sculpt ', kind: 'internal', length_days: 8, people: ['asha'] });
		expect(changeRow(draft, preview(), 0, { kind: 'review' }).draft.milestones?.[0].kind).toBe('review');
	});

	it('the_final_delivery_is_there_once_and_last', () => {
		expect(names(removeRow(draft, preview(), 2).draft)).toEqual(names(draft));
		expect(names(moveRow(draft, preview(), 2, -1).draft)).toEqual(names(draft));
		expect(names(moveRow(draft, preview(), 1, 1).draft)).toEqual(names(draft));
		expect(addRow(draft, preview(), 9).row).toBe(2);
		expect(addRow(draft, preview()).row).toBe(2);
		// Its kind stays, nothing else becomes it, and its name may change.
		expect(changeRow(draft, preview(), 2, { kind: 'internal' }).draft.milestones?.[2].kind).toBe('delivery');
		expect(changeRow(draft, preview(), 0, { kind: 'delivery' }).draft.milestones?.[0].kind).toBe('internal');
		expect(changeRow(draft, preview(), 2, { name: 'Masters' }).draft.milestones?.[2]).toMatchObject({ name: 'Masters', kind: 'delivery' });
	});

	it('the_final_delivery_the_server_added_becomes_a_row_with_its_people', () => {
		const p = preview({ template: undefined, plan: [{ name: 'Final delivery', kind: 'delivery', dates_worked_out: true, added: true, people: [] }] });
		const d: ProjectDraft = { template_id: null, assignments: [{ row: 0, people: ['dev'] }] };
		expect(ownPlan(d, p).milestones).toEqual([{ name: 'Final delivery', kind: 'delivery', people: ['dev'] }]);
		expect(who(addRow(d, p).draft)).toEqual({ '': [], 'Final delivery': ['dev'] });
		const listed: ProjectDraft = { milestones: [{ name: 'X', kind: 'internal' }], assignments: [{ row: 1, people: ['dev'] }] };
		expect(who(addRow(listed, p, 0).draft)).toEqual({ '': [], X: [], 'Final delivery': ['dev'] });
	});

	it('says_when_the_plan_is_not_the_templates_any_more_and_what_going_back_would_clear', () => {
		const own = changeRow({}, preview(), 0, { name: 'Sculpt' }).draft;
		expect(changedFrom(own, preview({ template: undefined }))).toBe('t-film');
		expect(changedFrom(own, preview())).toBeNull();
		expect(changedFrom({ template_id: 't-film' }, preview({ template: undefined }))).toBeNull();
		expect(planEdited({}, preview())).toBe(false);
		expect(planEdited(pinPlan({}, preview()), preview())).toBe(false);
		expect(planEdited(own, preview({ template: undefined }))).toBe(true);
		// Before its preview is back, too.
		expect(planEdited(own, preview())).toBe(true);
		expect(planEdited({ assignments: [{ row: 0, people: ['u'] }] }, preview())).toBe(true);
		expect(planEdited({ template_id: null, milestones: [{ name: 'Final delivery', kind: 'delivery' }] }, preview({ template: undefined }))).toBe(false);
		expect(planEdited({ template_id: null, milestones: [{ name: 'X', kind: 'internal' }] }, preview({ template: undefined }))).toBe(true);
	});

	it('a_milestone_without_a_name_is_asked_for_and_its_problems_stay_on_its_row', () => {
		expect(stillNeeded({ company: { id: 'c' }, name: 'A', delivery_date: '2027-01-01', milestones: [{ name: ' ', kind: 'internal' }] })).toEqual(['a name for each milestone']);
		const list = [{ field: 'milestones[0].people' }, { field: 'milestones[1]' }, { field: 'name' }];
		expect(onRows(list, (row) => (row === 0 ? 2 : null)).map((x) => x.field)).toEqual(['milestones[2].people', 'name']);
	});
});

describe('the words', () => {
	it('names_each_suggestion_by_what_it_does', () => {
		expect(suggestionLabel({ code: 'assign', field: 'milestones[0].people', name: 'Dev Mehta', days: 0 })).toBe('Put Dev on it');
		expect(suggestionLabel({ code: 'later_delivery', field: 'delivery_date', date: '2027-01-08' }, TODAY)).toBe('Deliver on Fri 8 Jan 2027');
		expect(suggestionLabel({ code: 'use_template', field: 'template_id', name: 'Product film' })).toBe('Use Product film');
		expect(suggestionLabel({ code: 'use_company', field: 'company', name: 'Kestrel Foods' })).toBe('Use Kestrel Foods');
	});

	it('says_each_problem_in_a_plain_sentence', () => {
		const say = (code: string, field = 'x', extra = {}) => issueText({ code, field, blocking: false, ...extra }, TODAY);
		expect(say('required', 'company')).toBe('Type the client’s name.');
		expect(say('required', 'name')).toBe('Enter a project name.');
		expect(say('required', 'delivery_date')).toBe('Choose the delivery date.');
		expect(say('delivery_too_soon', 'delivery_date', { days: 1 })).toBe('Only 1 working day until then: too few for this plan.');
		expect(say('person_busy', 'milestones[0].people', { name: 'Dev Mehta', days: 3 })).toBe('Dev Mehta is busy elsewhere on 3 days of it.');
		expect(say('access_ends_first', 'milestones[0].people', { name: 'Fay', date: '2027-01-15' })).toBe('Fay’s access ends Fri 15 Jan 2027, before this ends.');
		expect(say('company_prospect', 'company', { name: 'Bluefin' })).toBe('Bluefin is a prospect in sales. It becomes a client when you create the project.');
		expect(say('not_allowed', 'milestones[1].people')).toBe('You may not give work to others.');
		expect(say('nobody_on_milestone')).toBe('Nobody is on it yet.');
		// Unknown and quiet: nothing said; unknown and blocking: still said.
		expect(say('something_new')).toBe('');
		expect(issueText({ code: 'something_new', field: 'x', blocking: true })).toBe('This part needs a change.');
	});

	it('words_never_use_the_old_names', () => {
		const all = [
			...['required', 'invalid_round_limit', 'too_many_client_people', 'no_client_person', 'delivery_mismatch'].map((code) => issueText({ code, field: 'company', blocking: true })),
			...settingsLines({ round_limit: 1, round_mode: 'project', feedback_send_mode: 'client_lead_only', share_by: 'lead', qc_required: true, job_type: 'Product film' }).map((l) => l.text)
		].join(' ');
		expect(all).not.toMatch(/feedback rounds|\bjobs?\b|people tab/i);
	});

	it('lists_the_settings_one_line_each', () => {
		expect(settingsLines({ round_limit: 3, round_mode: 'project', feedback_send_mode: 'any_member', share_by: 'artist', qc_required: false }).map((l) => l.text)).toEqual([
			'3 review rounds included',
			'Anyone at the client sends feedback',
			'Artists share their own versions',
			'QC optional'
		]);
		expect(settingsLines({ round_limit: 2, round_mode: 'milestone', feedback_send_mode: 'any_member', share_by: 'artist', qc_required: false }).map((l) => l.text)[0]).toBe(
			'2 review rounds on each review milestone'
		);
		expect(settingsLines({ round_limit: 0, round_mode: 'project', feedback_send_mode: 'client_lead_only', share_by: 'lead', qc_required: true, job_type: 'Turntable' }).map((l) => l.text)).toEqual([
			'No review rounds included',
			'Only client leads send feedback',
			'The Lead Artist shares versions',
			'QC by a colleague first',
			'Turntable'
		]);
	});

	it('says_when_each_person_is_free_in_a_milestone', () => {
		const c: DraftCandidate = { user_id: 'u1', name: 'Dev', role_name: 'Artist', freelancer: false, busy_days: [0, 3, 2, 5], free_from: ['2027-01-04', '2027-01-21', '2027-01-25', null] };
		expect(candidateHint(c, 0, '2027-01-04', TODAY)).toBe('Artist · free');
		expect(candidateHint(c, 1, '2027-01-18', TODAY)).toBe('Artist · free from Thu 21 Jan 2027');
		expect(candidateHint(c, 2, '2027-01-25', TODAY)).toBe('Artist · busy 2 days');
		expect(candidateHint(c, 3, '2027-02-01', TODAY)).toBe('Artist · busy throughout');
		// No dates yet: nothing about how busy.
		expect(candidateHint(c, 0, null, TODAY)).toBe('Artist');
		// Not read (a plan of years): nothing said about it.
		expect(candidateHint({ ...c, busy_days: [], free_from: [] }, 0, '2027-01-04', TODAY)).toBe('Artist');
		const fay: DraftCandidate = { user_id: 'u2', name: 'Fay', freelancer: true, access_ends_on: '2027-01-15', busy_days: [0], free_from: ['2027-01-04'] };
		expect(candidateHint(fay, 0, '2027-01-04', TODAY)).toBe('freelancer until Fri 15 Jan 2027 · free');
	});

	it('writes_a_rows_dates_short', () => {
		expect(rowDates({ start: '2026-12-21', end: '2026-12-21' }, TODAY)).toBe('Mon 21 Dec');
		expect(rowDates({ start: '2026-12-21', end: '2027-01-08' }, TODAY)).toBe('Mon 21 Dec to Fri 8 Jan 2027');
		expect(rowDates({ start: null, end: null })).toBe('');
	});
});

describe('the plan shown is the draft\'s', () => {
	it('matches_until_another_template_is_picked_and_its_preview_is_back', () => {
		const p = preview();
		expect(planMatches({}, p)).toBe(true);
		expect(planMatches({}, null)).toBe(false);
		expect(planMatches({ template_id: 't-film' }, p)).toBe(true);
		expect(planMatches({ template_id: 't-other' }, p)).toBe(false);
		expect(planMatches({ template_id: null }, p)).toBe(false);
		const pinned = pinPlan({}, p);
		expect(planMatches(pinned, p)).toBe(true);
		// A plan given without its final delivery: the server's added row does not count.
		const added = preview({ plan: [{ ...p.plan[0] }, { ...p.plan[2], added: true }] });
		expect(planMatches({ milestones: [{ name: 'Modelling', kind: 'internal' }] }, added)).toBe(true);
		expect(planMatches({ milestones: [{ name: 'Other', kind: 'internal' }] }, added)).toBe(false);
	});
});

describe('issues in place', () => {
	it('finds_those_about_a_part_and_its_parts_only', () => {
		const list = [
			{ field: 'milestones[1]' },
			{ field: 'milestones[1].people' },
			{ field: 'milestones[10].end' },
			{ field: 'milestones' }
		];
		expect(about(list, 'milestones[1]').map((x) => x.field)).toEqual(['milestones[1]', 'milestones[1].people']);
		expect(about(list, 'milestones').map((x) => x.field)).toEqual(['milestones[1]', 'milestones[1].people', 'milestones[10].end', 'milestones']);
	});
});

describe('the helper’s and the company’s words', () => {
	it('tell same-named prospects apart and say why a helper draft cannot make this project', () => {
		expect(suggestionLabel({ code: 'use_company', field: 'company', company_id: 'c1', name: 'Acme', location: 'Pune' })).toBe('Use Acme (Pune)');
		expect(suggestionLabel({ code: 'use_company', field: 'company', company_id: 'c2', name: 'Acme' })).toBe('Use Acme');
		expect(issueText({ code: 'company_ambiguous', field: 'company', blocking: true, name: 'Acme', days: 2 })).toBe('2 companies in sales are called Acme: pick the one this is for.');
		expect(issueText({ code: 'draft_used', field: 'helper_draft_id', blocking: true })).toMatch(/already made a project/);
		expect(issueText({ code: 'draft_expired', field: 'helper_draft_id', blocking: true })).toMatch(/has expired/);
	});
});
