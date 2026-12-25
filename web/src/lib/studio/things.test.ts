import { describe, expect, it } from 'vitest';
import { messageFor } from './message';
import { actionLabel, ago, dueText, healthText, kindHeading, lateText, matches, rowActions, subjectOf, thingFacts, thingSentence, thingTitle, thingToneWord, thingWhere, withHeadings, type Thing } from './things';

const today = '2026-12-02';
const thing = (over: object): Thing =>
	({ key: 'k', project_id: 'p1', project_name: 'Juniper', client_company_name: 'Kestrel', milestone_name: 'Hero film', actions: [], ...over }) as unknown as Thing;
const line = (over: object) => {
	const t = thing(over);
	return `${thingSentence(t, today)} | ${thingFacts(t, today).join(', ')} | ${lateText(t)}`;
};

describe('the words of the rows', () => {
	it('each_kind_is_one_sentence_and_one_line_of_facts', () => {
		expect(line({ kind: 'unassigned_feedback', comment_ids: ['a', 'b'], client_number: 1, since_on: '2026-12-01' })).toBe('2 comments on Hero film, Version 1 | yesterday | ');
		expect(line({ kind: 'extra_round', round_number: 4, comment_count: 1, since_on: today })).toBe('Kestrel asks for an extra round | round 4 on Hero film, 1 comment, today | ');
		expect(line({ kind: 'version_ready_to_share', version_number: 3, actions: ['share_version'], since_on: today })).toBe('Draft 3 of Hero film is ready | today | ');
		const q = (qc: { passed: boolean; by?: string }) =>
			thingFacts({ kind: 'version_ready_to_share', version_number: 3, actions: ['share_version'], since_on: today, qc } as Thing, today)[0];
		expect(q({ passed: true, by: 'Meera Nair' })).toBe('QC passed by Meera');
		expect(q({ passed: true })).toBe('QC passed');
		expect(q({ passed: false })).toBe('Not checked');
		expect(line({ kind: 'version_ready_to_share', version_number: 3, client_number: 2, taken_back: true, actions: ['share_version'] })).toBe('Version 2 of Hero film was taken back |  | ');
		expect(line({ kind: 'version_ready_to_share', version_number: 1, actions: ['release_final'] })).toBe('The final files are ready to deliver |  | ');
		expect(line({ kind: 'client_late', due_on: '2026-11-27', arrived_on: '2026-12-01', overdue_days: 4 })).toBe('Feedback on Hero film came 4 days late | due Fri 27 Nov, came Tue 1 Dec | ');
		expect(line({ kind: 'late_work', due_on: '2026-11-30', overdue_days: 2, client_told: false })).toBe('Hero film is 2 days late | agreed for Mon 30 Nov, the client was not told why | ');
		expect(line({ kind: 'plan_not_sent', dates_to_set: 2 })).toBe('The plan was not sent yet | 2 milestones still have template dates | ');
		expect(line({ kind: 'plan_question', asked_by_name: 'Riya', question: 'Can Friday move?' })).toBe('Riya has a question about the plan | “Can Friday move?” | ');
		expect(line({ kind: 'double_booking', person_name: 'Arjun', from: '2026-12-07', to: '2026-12-09', booked: [{ name: 'Light', project_name: 'A' }, { name: 'Grade', project_name: 'B' }], booked_count: 2 })).toBe(
			'Arjun is double-booked, Mon 7 Dec to Wed 9 Dec | Light (A) and Grade (B) overlap | '
		);
		expect(line({ kind: 'delivered_archive', since_on: '2026-11-20' })).toBe('Delivered 12 days ago |  | ');
		expect(line({ kind: 'client_not_signed_in', invited: [{ name: 'Maya', expired: false }], since_on: '2026-12-01', due_on: '2026-12-03' })).toBe('Maya has not signed in yet | invited yesterday, due tomorrow | ');
		expect(line({ kind: 'client_not_signed_in', invited: [{ name: 'Maya', expired: true }], since_on: '2026-12-01' })).toBe('The invitation to Maya ran out | invited yesterday | ');
	});

	it('waiting_rows_name_who_what_and_by_when', () => {
		expect(line({ kind: 'confirm_plan', due_on: '2026-12-03' })).toBe('Kestrel: confirm the plan | due tomorrow | ');
		expect(line({ kind: 'review', client_number: 1, due_on: '2026-11-30', overdue_days: 2 })).toBe('Kestrel: review Hero film, Version 1 |  | 2 days late');
		expect(line({ kind: 'decide_date_change', change_kind: 'move', from: '2026-12-22', to: '2026-12-29', due_on: today, blocked_by_plan: true, client_can_answer: false })).toBe(
			'Kestrel: answer the new date for Hero film | Tue 22 Dec to Tue 29 Dec, after the plan, due today, nobody there can answer in the portal | '
		);
	});

	it('a_row_with_a_bar_leaves_the_day_and_the_late_word_to_it', () => {
		const urgency = { day: 6, total: 6, left: 0, late: 2, state: 'late' };
		expect(line({ kind: 'review', client_number: 1, due_on: '2026-11-30', overdue_days: 2, urgency })).toBe('Kestrel: review Hero film, Version 1 |  | ');
		expect(line({ kind: 'confirm_plan', due_on: '2026-12-03', urgency: { ...urgency, late: 0, state: 'on_time', left: 1, day: 5 } })).toBe('Kestrel: confirm the plan |  | ');
	});

	it('an_invited_person_who_could_answer_is_waited_for', () => {
		expect(line({ kind: 'confirm_plan', due_on: '2026-12-03', client_can_answer: false, waiting_for: ['Ines Weber'] })).toBe('Kestrel: confirm the plan | due tomorrow, waiting for Ines Weber to sign in | ');
	});

	it('buttons_name_what_they_do', () => {
		expect(actionLabel('assign_comments', thing({ comment_ids: ['a'] }))).toBe('Assign 1 comment');
		expect(actionLabel('send_plan', thing({ dates_to_set: 1 }))).toBe('Set the dates');
		expect(actionLabel('send_plan', thing({ plan_update: true }))).toBe('Send the new plan');
		expect(actionLabel('record_answer', thing({}))).toBe("Record the client's answer");
	});

	it('recording_the_answer_and_copying_the_message_wait_in_the_menu', () => {
		// Never a button on every row: the button is the row's own work, the helpers are in "…".
		expect(rowActions(['record_answer', 'copy_message'])).toEqual({ shown: null, more: ['record_answer', 'copy_message'] });
		expect(rowActions(['record_answer', 'resend_invitation', 'copy_message'])).toEqual({ shown: 'resend_invitation', more: ['record_answer', 'copy_message'] });
		expect(rowActions(['assign_comments', 'record_answer'])).toEqual({ shown: 'assign_comments', more: ['record_answer'] });
		expect(rowActions([])).toEqual({ shown: null, more: [] });
	});

	it('the_dot_says_its_word', () => {
		const waiting = new Set(['w']);
		expect(thingToneWord({ kind: 'late_work', key: 'a' }, waiting)).toBe('Late');
		expect(thingToneWord({ kind: 'client_late', key: 'a' }, waiting)).toBe('Late');
		expect(thingToneWord({ kind: 'double_booking', key: 'a' }, waiting)).toBe('Double-booked');
		expect(thingToneWord({ kind: 'review', key: 'w' }, waiting)).toBe('Waiting on the client');
		expect(thingToneWord({ kind: 'unassigned_feedback', key: 'a' }, waiting)).toBe('Your move');
	});

	it('client_said_starts_with_the_pressed_row', () => {
		expect(subjectOf(thing({ kind: 'confirm_plan' }))).toEqual({ kind: 'plan' });
		expect(subjectOf(thing({ kind: 'decide_date_change', request_id: 'r' }))).toEqual({ kind: 'date', id: 'r' });
		expect(subjectOf(thing({ kind: 'review', version_id: 'v' }))).toEqual({ kind: 'version', id: 'v' });
		expect(subjectOf(thing({ kind: 'extra_round' }))).toBeNull();
	});

	it('health_says_why', () => {
		expect(healthText('on_track', null)).toBe('On track');
		expect(healthText('late', { code: 'milestone_late', milestone_name: 'Look', due_on: '2026-11-30' }, today)).toBe('Late: Look was due Mon 30 Nov');
		expect(healthText('at_risk', { code: 'date_change_waiting', milestone_name: 'Final', asked_date: '2026-12-29' }, today)).toBe('At risk: the move of Final to Tue 29 Dec is not answered yet');
		expect(healthText('at_risk', { code: 'milestone_overrun', milestone_name: 'Modelling', overdue_days: 1 }, today)).toBe('At risk: Modelling is 1 day late');
	});

	it('days_and_search', () => {
		expect([ago(today, today), ago('2026-12-01', today), ago('2026-11-29', today)]).toEqual(['today', 'yesterday', '3 days ago']);
		expect([dueText(today, today), dueText('2026-12-03', today), dueText('2026-12-04', today), dueText('2026-12-01', today)]).toEqual(['due today', 'due tomorrow', 'due Fri 4 Dec', '']);
		expect(matches('jun kes', 'Juniper', 'Kestrel')).toBe(true);
		expect(matches('orrin', 'Juniper', 'Kestrel')).toBe(false);
	});
});

describe('copy message', () => {
	const origin = 'https://x.test';
	it('says_what_and_by_when_with_the_link_and_never_that_they_are_late', () => {
		const review = thing({ kind: 'review', version_id: 'v1', client_number: 1, due_on: '2026-12-04' });
		expect(messageFor(review, origin, today)).toBe(
			'Juniper: Hero film, Version 1, is ready for you. Please send your comments or approve it by Fri 4 Dec: https://x.test/projects/p1/versions/v1'
		);
		const late = messageFor({ ...review, due_on: '2026-11-30', overdue_days: 2 }, origin, today);
		expect(late).not.toMatch(/late|overdue|30 Nov/);
		expect(messageFor(thing({ kind: 'confirm_plan', due_on: today }), origin, today)).toContain('/projects/p1#plan');
	});
	it('for_someone_not_signed_in_it_is_about_what_waits', () => {
		const t = thing({ kind: 'client_not_signed_in', invited: [{ name: 'Maya' }] });
		const text = messageFor(t, origin, today, [thing({ kind: 'confirm_plan' })]);
		expect(text).toContain('Hi Maya. The plan for Juniper is ready.');
		expect(text).toContain('You get a code, no password.');
	});
});

describe('screen review 13 Dec: Home rows', () => {
	it('the_project_leads_the_title_and_the_names_keep_their_capitals', () => {
		expect(thingTitle(thing({ kind: 'plan_not_sent' }), today, true)).toBe('Juniper: the plan was not sent yet');
		expect(thingTitle(thing({ kind: 'extra_round' }), today, true)).toBe('Juniper: Kestrel asks for an extra round');
		expect(thingTitle(thing({ kind: 'late_work', overdue_days: 2 }), today, true)).toBe('Juniper: Hero film is 2 days late');
		expect(thingTitle(thing({ kind: 'plan_not_sent' }), today, false)).toBe('The plan was not sent yet');
		expect(thingTitle(thing({ kind: 'double_booking', person_name: 'Arjun', from: '2026-12-07', to: '2026-12-07' }), today, true)).toBe('Arjun is double-booked, Mon 7 Dec');
	});
	it('a_client_step_keeps_its_title_short_and_names_the_project_under_it', () => {
		// Round 3, ui 12: "Juniper: Kestrel: answer the new date for Hero film" ran to four lines.
		const change = thing({ kind: 'decide_date_change', change_kind: 'move' });
		expect(thingTitle(change, today, true)).toBe('Kestrel: answer the new date for Hero film');
		expect(thingWhere(change, true)).toBe('Juniper');
		expect(thingTitle(thing({ kind: 'confirm_plan' }), today, true)).toBe('Kestrel: confirm the plan');
		expect(thingWhere(thing({ kind: 'review' }), true)).toBe('Juniper');
		// Elsewhere the project leads the title, and on a project's own page there is no line.
		expect(thingWhere(thing({ kind: 'plan_not_sent' }), true)).toBe('');
		expect(thingWhere(change, false)).toBe('');
	});
	it('a_double_booking_names_two_jobs_and_counts_the_rest', () => {
		const booked = [{ name: 'Light', project_name: 'A' }, { name: 'Grade', project_name: 'B' }, { name: 'Mix', project_name: 'C' }];
		expect(thingFacts(thing({ kind: 'double_booking', booked, booked_count: 4, from: today, to: today }), today)).toEqual(['Light (A), Grade (B) and 2 more overlap']);
	});
	it('the_late_chip_on_a_comment_row_says_it_is_the_review_that_is_late', () => {
		expect(lateText(thing({ kind: 'unassigned_feedback', overdue_days: 7 }))).toBe('review 7 days late');
		expect(lateText(thing({ kind: 'review', overdue_days: 1 }))).toBe('1 day late');
	});
	it('fix_says_what_it_does', () => {
		// The glossary's word (review 2.1).
		expect(actionLabel('fix_double_booking', thing({}))).toBe('Reassign');
	});
	it('headings_go_where_the_kind_changes_and_only_over_a_long_mixed_list', () => {
		const rows = ['late_work', 'plan_not_sent', 'plan_not_sent', 'plan_not_sent'].map((kind) => ({ kind })) as Thing[];
		const out = withHeadings(rows);
		expect(out.filter((o) => 'heading' in o)).toEqual([
			{ heading: kindHeading(rows[0]), count: 1 },
			{ heading: 'Plans to send', count: 3 }
		]);
		expect(withHeadings(rows.slice(0, 3)).some((o) => 'heading' in o)).toBe(false);
		expect(withHeadings(rows.slice(1)).some((o) => 'heading' in o)).toBe(false);
	});
});
