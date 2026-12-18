import { describe, expect, it } from 'vitest';
import type { ClientHome, NeedItem } from '$lib/home/types';
import type { ClientProject } from '$lib/project/types';
import { finalStarted, releaseSeen, startedFinals, type SmallStore } from './finals-seen';
import {
	approvalLine,
	answerDay,
	askSentence,
	confirmSummary,
	dateTag,
	helpAnswers,
	monthOf,
	roundsNear,
	byDay,
	cannotFinish,
	lateLine,
	mailTo,
	orNames,
	projectStatus,
	recordedLine,
	reviewDue,
	roleFor,
	roleWords,
	roundsLine,
	stepStatus,
	things,
	thingsHeading,
	turnSentence,
	waitingLine,
	withdrawnFinalLine,
	type Timeline
} from './words';

const TODAY = '2026-12-02';

function need(extra: Partial<NeedItem>): NeedItem {
	return {
		key: 'k',
		kind: 'review',
		project_id: 'p1',
		project_name: 'Alpha',
		subject_id: 's1',
		since_on: '2026-12-01',
		due_on: '2026-12-04',
		can_act: true,
		can_finish: true,
		blocked_by_plan: false,
		href: '/projects/p1',
		can_open: true,
		client_lead_present: true,
		milestone_name: 'Hero film',
		client_number: 1,
		...extra
	};
}
const plan = need({ key: 'plan', kind: 'confirm_plan', due_on: '2026-12-03', href: '/projects/p1#plan', milestone_name: undefined });
const change = need({
	key: 'change',
	kind: 'decide_date_change',
	change_kind: 'move',
	milestone_name: 'Final delivery',
	from: '2026-12-22',
	to: '2026-12-29',
	blocked_by_plan: true,
	href: '/projects/p1#change-s1'
});
const home = (needs_you: NeedItem[], projects: ClientHome['projects'] = []): ClientHome => ({
	first_name: 'Riya',
	needs_you,
	projects,
	recent: [],
	today: TODAY,
	truncated: false
});
const project = (extra: Partial<ClientProject> = {}): ClientProject => ({
	id: 'p1',
	name: 'Alpha',
	archived: false,
	extra_rounds: 0,
	round_mode: 'project',
	plan_status: 'confirmed',
	round_limit: 3,
	rounds_used: 0,
	stage: 'in_production',
	turn: 'studio',
	...extra
});

describe('the turn', () => {
	it('says what and by when, and never that the client is late', () => {
		expect(turnSentence(plan, TODAY)).toBe('Your turn: confirm the dates by Thu 3 Dec');
		expect(turnSentence({ ...plan, plan_update: true }, TODAY)).toBe('Your turn: confirm the changed dates by Thu 3 Dec');
		expect(turnSentence(change, TODAY)).toBe('Your turn: move Final delivery to Tue 29 Dec?');
		expect(turnSentence(need({}), TODAY)).toBe('Your turn: review Hero film, Version 1');
		expect(reviewDue(need({}), TODAY)).toBe('Your answer by Fri 4 Dec, 18:00 IST');
		const past = need({ due_on: '2026-12-01' });
		expect(reviewDue(past, TODAY)).toBe('Your answer was due Tue 1 Dec, 18:00 IST');
		expect(byDay('2026-12-01', TODAY)).toBe('was due Tue 1 Dec');
		for (const n of [past, { ...plan, due_on: '2026-12-01' }, { ...change, due_on: '2026-12-01' }])
			expect(`${turnSentence(n, TODAY)} ${reviewDue(n, TODAY)}`).not.toMatch(/overdue|\blate\b/i);
	});

	it('keeps the answer date beside the bar, once', () => {
		const urgency = { day: 3, total: 6, left: 3, late: 0, state: 'on_time' as const };
		expect(reviewDue(need({ urgency }), TODAY)).toBe('');
		expect(answerDay('2026-12-07', TODAY)).toBe('Your answer by Mon 7 Dec, 18:00 IST');
		expect(answerDay(null, TODAY)).toBe('');
		expect(turnSentence({ ...plan, urgency }, TODAY)).toBe('Your turn: confirm the dates');
		const rows = things(home([{ ...plan, urgency }, need({ key: 'r', urgency })]), [{ id: 'p1', name: 'Alpha' }]);
		expect(rows.map((r) => r.detail)).toEqual(['Alpha', 'Alpha']);
		expect(rows.map((r) => r.due)).toEqual(['Your answer by Thu 3 Dec, 18:00 IST', 'Your answer by Fri 4 Dec, 18:00 IST']);
		expect(rows[1].urgency).toEqual(urgency);
	});

	it('names the colleague, not a role', () => {
		expect(orNames(['Riya Shah', 'Kim', 'Asha Rao'])).toBe('Riya, Kim or Asha');
		const dev = { can_act: false, can_finish: false, waits_for: ['Riya Shah'] };
		expect(waitingLine({ ...plan, ...dev }, TODAY, null)).toBe('Riya is confirming the dates');
		expect(waitingLine({ ...change, ...dev }, TODAY, null)).toBe('Riya is answering about Tue 29 Dec for Final delivery');
		expect(cannotFinish(need({ can_finish: false, waits_for: ['Riya'] }), null)).toBe('Riya sends your comments and approves.');
	});

	it('says whom to ask when nobody at the client can', () => {
		const nobody = { ...plan, can_act: false, can_finish: false };
		expect(waitingLine(nobody, TODAY, { name: 'Lena Fischer' })).toBe('No one on your side can confirm the dates here. Ask Lena.');
		expect(waitingLine(nobody, TODAY, null)).toBe('No one on your side can confirm the dates here. Ask the studio.');
	});
});

describe('the home', () => {
	it('folds a date question into the plan it waits for', () => {
		const rows = things(home([plan, change, need({ key: 'r' })]), [{ id: 'p1', name: 'Alpha' }]);
		// Review 11.4: the question first, in plain words.
		expect(rows.map((r) => r.title)).toEqual(['Answer a date change for Final delivery, and confirm the dates', 'Review Hero film, Version 1']);
		expect(rows[0].detail).toBe('Alpha, by Thu 3 Dec');
		expect(rows[0].name.startsWith(rows[0].button)).toBe(true);
		expect(thingsHeading(rows.length)).toBe('2 things for you');
		expect(thingsHeading(0)).toBe('Nothing for you right now');
	});

	it('keeps the question on its own when the plan is not waiting, and leaves out what a colleague does', () => {
		const rows = things(home([{ ...change, blocked_by_plan: false }, { ...plan, can_act: false }]), []);
		expect(rows.map((r) => r.title)).toEqual(['Move Final delivery to Tue 29 Dec?']);
	});

	it('lists final files', () => {
		const v = { project_id: 'p1', steps: [], needs: 0, detailed: true, files_ready_on: '2026-12-01' };
		expect(things(home([], [v]), [{ id: 'p1', name: 'Alpha' }])[0]).toMatchObject({
			title: 'Your final files are ready',
			detail: 'Alpha',
			files: '2026-12-01'
		});
	});

	it('says one state per project, and never "At risk"', () => {
		// Review 11.2: amber "Running late", never a bare red "Late".
		const late = projectStatus(project({ late: { milestone_name: 'x', agreed_date: '2026-11-30' } }), [need({})], false);
		expect(late).toEqual({ kind: 'at_risk', text: 'Running late' });
		expect(projectStatus(project(), [need({})], false).text).toBe('Waiting for you');
		expect(projectStatus(project(), [{ ...plan, can_act: false, waits_for: ['Riya'] }], false).text).toBe('With Riya');
		expect(projectStatus(project(), [], true).text).toBe('Delivered');
		expect(projectStatus(project(), [], false).text).toBe('With the studio');
	});
});

describe('the project page', () => {
	const row = (extra: Partial<Timeline>): Timeline => ({
		milestone_id: 'm',
		name: 'Hero film',
		kind: 'review',
		state: 'with_you',
		agreed: true,
		...extra
	});

	it('gives "Late" its one sentence', () => {
		// Review 11.2: it says it runs late, the reason, the studio's new date and a delivery still planned.
		const late = { milestone_name: 'Wide stills', agreed_date: '2026-11-30' };
		expect(lateLine(late, TODAY)).toBe('Wide stills is running late: it was agreed for Mon 30 Nov.');
		expect(lateLine({ ...late, reason: 'You have it by Wed 9 Dec.' }, TODAY)).toBe(
			'Wide stills is running late: it was agreed for Mon 30 Nov. You have it by Wed 9 Dec.'
		);
		expect(lateLine({ ...late, reason: 'The renders took longer', expected_on: '2026-12-09' }, TODAY, '2026-12-23')).toBe(
			'Wide stills is running late: it was agreed for Mon 30 Nov. The renders took longer. We now expect it by Wed 9 Dec. Delivery is still planned for Wed 23 Dec.'
		);
	});

	it('words every state of a step', () => {
		expect(stepStatus(row({}), { late: false }).text).toBe('With you');
		expect(stepStatus(row({}), { late: false, need: need({ can_act: false, waits_for: ['Riya'] }) }).text).toBe('With Riya');
		expect(stepStatus(row({}), { late: true }).text).toBe('Running late');
		expect(stepStatus(row({ kind: 'delivery', state: 'done' }), { late: false, delivered: true }).text).toBe('Delivered');
		const extra = { version_id: 'v', shared_on: TODAY, state: 'extra_pending' as const };
		expect(stepStatus(row({ state: 'with_studio', version: extra }), { late: false, asks: 'Lena' }).text).toBe("Waiting for Lena's answer");
	});

	it('never shows a recorded approval as the reader’s own (M1)', () => {
		const recorded = { how: 'recorded' as const, via: 'call' as const, agreed_on: TODAY, note: 'ok', added_by: 'Lena Fischer' };
		expect(approvalLine(recorded, TODAY, TODAY)).toBe('Approved on a call, Wed 2 Dec. Added by Lena');
		expect(approvalLine({ ...recorded, added_by: undefined }, TODAY, TODAY)).toBe('Approved on a call, Wed 2 Dec. Added by the studio');
		expect(approvalLine({ how: 'portal', name: 'Riya Shah', by_you: false }, TODAY, TODAY)).toBe('Approved by Riya Shah, Wed 2 Dec');
		expect(approvalLine({ how: 'portal', name: 'Riya', by_you: true }, TODAY, TODAY)).toBe('Approved by you, Wed 2 Dec');
		expect(recordedLine('Dates agreed', { via: 'whatsapp', agreed_on: TODAY }, TODAY)).toBe(
			'Dates agreed on WhatsApp, Wed 2 Dec. Added by the studio'
		);
	});

	it('says the studio took a final back, when and why, never who', () => {
		const f = { client_number: 1, label: 'Hero cut', withdrawn_on: '2026-12-03', reason: 'The colour grade was wrong.' };
		// Review 11.5: the client's words, "Final files (set 1)", "replaced".
		expect(withdrawnFinalLine(f, TODAY)).toBe('Final files (set 1): Hero cut were replaced on 3 Dec: “The colour grade was wrong.”');
		expect(withdrawnFinalLine({ ...f, label: undefined }, TODAY)).toMatch(/^Final files \(set 1\) were replaced/);
	});

	it('writes to the contact with the project in the subject, only when there is an address', () => {
		expect(mailTo({ name: 'Lena Lead', email: 'lena@xperie.nz' }, 'About Hero film & more')).toBe(
			'mailto:lena@xperie.nz?subject=About%20Hero%20film%20%26%20more'
		);
		expect(mailTo({ name: 'Lena', email: '  ' }, 'x')).toBeNull();
		expect(mailTo({ name: 'Lena' }, 'x')).toBeNull();
		expect(mailTo(null, 'x')).toBeNull();
	});

	it('counts rounds', () => {
		expect(roundsLine({ rounds_used: 1, round_limit: 3, extra_rounds: 0 })).toBe('1 of 3 feedback rounds used');
		expect(roundsLine({ rounds_used: 4, round_limit: 3, extra_rounds: 1 })).toBe('3 of 3 feedback rounds used, and 1 extra');
		// S5: an extra round that waits is named, and never counted into the agreed ones.
		expect(roundsLine({ rounds_used: 3, round_limit: 2, extra_rounds: 0 }, 'Lena')).toBe('2 of 2 feedback rounds used. Extra round asked, Lena will answer');
		expect(roundsLine({ rounds_used: 3, round_limit: 2, extra_rounds: 0 })).toBe('2 of 2 feedback rounds used');
	});

	it('counts rounds on each review step (0125)', () => {
		const p = {
			rounds_used: 3,
			round_limit: 2,
			extra_rounds: 1,
			round_mode: 'milestone',
			step_rounds: [
				{ milestone_id: 'm1', rounds_used: 3, extra_rounds: 1 },
				{ milestone_id: 'm2', rounds_used: 0, extra_rounds: 0 }
			]
		};
		const names = { m1: 'Look', m2: 'Hero film' };
		expect(roundsLine(p, '', names)).toBe('You get 2 feedback rounds on each review step. Look: 2 of 2 used, and 1 extra; Hero film: 0 of 2 used');
		expect(roundsLine({ ...p, step_rounds: [] })).toBe('You get 2 feedback rounds on each review step');
		expect(roundsLine({ ...p, round_limit: 0 }, '', names)).toBe('The studio says yes to each round of changes you send');
		expect(roundsNear(p, { id: 'm1', name: 'Look' })).toBe('Feedback rounds on Look: 2 of 2 used, and 1 extra');
		expect(roundsNear(p, { id: 'm3', name: 'Delivery' })).toBe('You get 2 feedback rounds on Delivery: each time you send changes uses one. None used yet.');
		expect(roundsNear(p)).toBe('You get 2 feedback rounds on each review step: each time you send changes uses one.');
	});
});

describe('people', () => {
	const roles = [
		{ name: 'Client lead', can_confirm: true },
		{ name: 'Viewer', can_confirm: false },
		{ name: 'Client reviewer', can_confirm: false }
	];
	it('a new colleague can comment; approving needs the tick', () => {
		expect(roleFor(roles, false)?.name).toBe('Client reviewer');
		expect(roleFor(roles, true)?.name).toBe('Client lead');
		expect(roleFor(roles.slice(0, 1), false)).toBeUndefined();
		expect(roleWords({ role_name: 'Client reviewer', can_confirm: false })).toBe('Can comment');
		expect(roleWords({ role_name: 'Legal', can_confirm: false })).toBe('Legal');
	});
});

describe('final files already fetched on this device', () => {
	it('is kept per person and project, and survives missing or broken storage', () => {
		const map = new Map<string, string>();
		const s: SmallStore = { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => void map.set(k, v) };
		finalStarted('riya', 'p1', 'f1', TODAY, s);
		finalStarted('riya', 'p1', `all:${TODAY}`, TODAY, s);
		expect(startedFinals('riya', 'p1', s).f1).toBe(TODAY);
		expect(releaseSeen('riya', 'p1', TODAY, s)).toBe(true);
		expect(releaseSeen('riya', 'p1', '2026-12-09', s)).toBe(false);
		expect(startedFinals('dev', 'p1', s)).toEqual({});
		map.set('xp:finals:dev:p1', 'not json');
		expect(startedFinals('dev', 'p1', s)).toEqual({});
		expect(startedFinals('riya', 'p1', null)).toEqual({});
	});
});

describe('the date question (review 06, 13 Dec)', () => {
	const move = { kind: 'move' as const, milestone_name: 'Final delivery', from_date: '2027-01-01', to_date: '2027-01-08' };
	it('asks one plain question', () => {
		expect(askSentence(move, '2026-12-02')).toBe('Can Final delivery move from Fri 1 Jan 2027 to Fri 8 Jan 2027?');
		expect(askSentence({ ...move, kind: 'remove' as const, to_date: null }, '2026-12-02')).toBe('Can Final delivery come off the plan?');
	});
	it('says what Confirm will lock, and what is still to choose', () => {
		const asks = [{ id: 'a', ...move }];
		expect(confirmSummary(asks, {}, '2026-12-02')).toEqual({ missing: 1, lines: [] });
		expect(confirmSummary(asks, { a: true }, '2026-12-02').lines).toEqual(['Final delivery moves to Fri 8 Jan 2027']);
		expect(confirmSummary(asks, { a: false }, '2026-12-02').lines).toEqual(['Final delivery stays on Fri 1 Jan 2027']);
	});
	it('tags a date as agreed, waiting for a yes, or not agreed', () => {
		expect(dateTag({ agreed: true, due_on: '2026-12-14', state: 'with_studio' } as never, false)?.text).toBe('Agreed');
		expect(dateTag({ agreed: false, due_on: '2026-12-14', state: 'not_started' } as never, true)?.text).toBe('Waiting for your yes');
		expect(dateTag({ agreed: false, due_on: '2026-12-14', state: 'not_started' } as never, false)?.text).toBe('Not agreed yet');
		expect(dateTag({ agreed: true, due_on: null, state: 'not_started' } as never, false)).toBeNull();
		expect(dateTag({ agreed: true, due_on: '2026-12-14', state: 'done' } as never, false)).toBeNull();
	});
	it('names the rounds beside the Review button and the month of a history entry', () => {
		// Review 11.5: before the first round it says what a round is.
		expect(roundsNear({ rounds_used: 0, round_limit: 3, extra_rounds: 0 })).toBe(
			'You get 3 feedback rounds: each time you send changes uses one. None used yet.'
		);
		expect(roundsNear({ rounds_used: 1, round_limit: 3, extra_rounds: 0 })).toBe('Feedback rounds: 1 of 3 used');
		expect(monthOf('2026-12-07')).toBe('December 2026');
	});
});

describe("the client's help", () => {
	it('has six short answers, the real round count, and nothing about prices or terms', () => {
		const answers = helpAnswers({ limit: 3 });
		expect(answers).toHaveLength(6);
		const all = JSON.stringify(answers).toLowerCase();
		expect(all).toContain('3 feedback rounds');
		// Whole words: 'fee' sits inside 'feedback', 'pay' would sit inside 'repay'.
		for (const word of ['price', 'prices', 'cost', 'costs', 'pay', 'paid', 'fee', 'fees', 'charge', 'contract', 'terms']) {
			expect(all).not.toMatch(new RegExp(`\\b${word}\\b`));
		}
		for (const sign of ['₹', '$']) expect(all).not.toContain(sign);
	});
});
