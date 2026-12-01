import { describe, expect, it } from 'vitest';
import { versionDueLine, clientActions, reviewLine, roundsText, shortDay, turnText, type ReviewClient, type ReviewStudio } from './review-summary';

const TODAY = '2026-12-05';

function studio(extra: Partial<ReviewStudio>): ReviewStudio {
	return {
		milestone_id: 'm1',
		milestone_name: 'Hero film',
		milestone_kind: 'review',
		milestone_status: 'in_progress',
		state: 'with_client',
		items_total: 2,
		items_approved: 0,
		addressed_total: 0,
		addressed_checked: 0,
		logged_count: 0,
		client_started: false,
		current_version: 'v3',
		client_number: 3,
		with_client_since: '2026-12-01',
		feedback_due_on: '2026-12-03',
		...extra
	} as ReviewStudio;
}

function client(extra: Partial<ReviewClient>): ReviewClient {
	return {
		milestone_id: 'm1',
		milestone_name: 'Hero film',
		milestone_kind: 'review',
		milestone_status: 'in_progress',
		state: 'with_client',
		items_total: 2,
		items_approved: 0,
		addressed_total: 0,
		addressed_checked: 0,
		drafts: 0,
		current_version: 'v3',
		client_number: 3,
		with_client_since: '2026-12-01',
		feedback_due_on: '2026-12-08',
		...extra
	} as ReviewClient;
}

const call = { via: 'call' as const, agreed_on: '2026-12-04', note: 'Approved on the call.' };

describe('review_summary_lines', () => {
	it('names the day as "Tue 1 Dec"', () => {
		expect(shortDay('2026-12-01')).toBe('Tue 1 Dec');
	});

	it('with the client: since when and when feedback is due', () => {
		expect(reviewLine(studio({ feedback_due_on: '2026-12-08' }), 'studio', TODAY)).toEqual({
			text: 'With client since Tue 1 Dec · feedback due Tue 8 Dec',
			tone: 'neutral'
		});
		expect(reviewLine(client({}), 'client', TODAY)).toEqual({
			text: 'Version 3 is waiting on you · feedback due Tue 8 Dec',
			tone: 'neutral'
		});
	});

	it('overdue: the studio reads how late; the client only when it was due, with no penalty', () => {
		expect(reviewLine(studio({ client_overdue_days: 2 }), 'studio', TODAY)).toEqual({
			text: 'With client since Tue 1 Dec · Client · 2 days overdue',
			tone: 'warn'
		});
		expect(reviewLine(studio({ client_overdue_days: 1 }), 'studio', TODAY).text).toContain('1 day overdue');
		expect(reviewLine(client({ feedback_due_on: '2026-12-03' }), 'client', TODAY)).toEqual({
			text: 'Version 3 is waiting on you · feedback was due Thu 3 Dec',
			tone: 'neutral'
		});
	});

	it('changes requested and extra rounds', () => {
		expect(reviewLine(studio({ state: 'with_studio', last_round: 2 }), 'studio', TODAY).text).toBe(
			'Changes requested (round 2)'
		);
		expect(reviewLine(client({ state: 'with_studio', last_round: 2 }), 'client', TODAY).text).toBe(
			'Your feedback is with the studio (round 2)'
		);
		expect(reviewLine(studio({ state: 'extra_pending' }), 'studio', TODAY)).toEqual({
			text: 'Extra round waiting for a Lead',
			tone: 'warn'
		});
		expect(reviewLine(client({ state: 'extra_pending' }), 'client', TODAY).text).toBe(
			'Waiting for the studio to accept your extra round'
		);
	});

	it('approved, given in the portal or recorded for the client', () => {
		expect(reviewLine(studio({ state: 'approved', approved_on: '2026-12-04' }), 'studio', TODAY)).toEqual({
			text: 'Approved 4 Dec',
			tone: 'good'
		});
		const recorded = studio({
			state: 'approved',
			approved_on: '2026-12-04',
			approved_on_behalf: { ...call, recorded_by: { name: 'Lena' }, recorded_at: '2026-12-04T10:00:00Z' }
		});
		expect(reviewLine(recorded, 'studio', TODAY)).toEqual({
			text: 'Approved for the client by Lena · agreed on a call, 4 Dec',
			detail: '“Approved on the call.”',
			tone: 'good'
		});
		const mine = client({ state: 'approved', approved_on: '2026-12-04', approved_on_behalf: call });
		expect(reviewLine(mine, 'client', TODAY)).toEqual({
			text: 'Approved by the studio on your behalf · agreed on a call, 4 Dec',
			detail: '“Approved on the call.”',
			tone: 'good'
		});
	});

	it('not shared yet', () => {
		expect(reviewLine(studio({ state: 'not_shared', current_version: undefined }), 'studio', TODAY).text).toBe(
			'Nothing shared for review yet'
		);
	});
});

describe('client_your_action_items', () => {
	const powers = { comment: true, send: true, approve: true, request_extra: true };
	it('lists the review to do and the drafts to send; a pending extra round is the studio move, not an action (P-5)', () => {
		const items = clientActions(
			'p1',
			[
				client({ drafts: 5 }),
				client({ milestone_id: 'm2', milestone_name: 'Packshots', state: 'extra_pending', client_number: 1 }),
				client({ milestone_id: 'm3', state: 'approved' })
			],
			powers,
			TODAY
		);
		expect(items).toEqual([
			{
				key: 'review-m1',
				text: 'Review Version 3 of Hero film · feedback due Tue 8 Dec',
				href: '/projects/p1/versions/v3',
				action: 'Open the review'
			},
			{
				key: 'drafts-m1',
				text: 'Your team has 5 draft comments waiting to be sent',
				href: '/projects/p1/versions/v3',
				action: 'Open the drafts'
			}
		]);
	});

	it('drafts are mentioned only to people who can send; one draft is singular', () => {
		const one = [client({ drafts: 1 })];
		expect(clientActions('p1', one, { ...powers, send: false }, TODAY).map((i) => i.key)).toEqual(['review-m1']);
		expect(clientActions('p1', one, powers, TODAY)[1].text).toBe('Your team has 1 draft comment waiting to be sent');
	});
});

describe('projects_home_turn_and_rounds_cells', () => {
	it('whose turn with the time left, as text', () => {
		expect(turnText({ turn: 'client', turn_due_on: '2026-12-07' }, TODAY)).toBe('Client · due in 2 days');
		expect(turnText({ turn: 'client', turn_due_on: '2026-12-06' }, TODAY)).toBe('Client · due tomorrow');
		expect(turnText({ turn: 'client', turn_due_on: TODAY }, TODAY)).toBe('Client · due today');
		expect(turnText({ turn: 'client', turn_due_on: '2026-12-03', client_overdue_days: 2 }, TODAY)).toBe(
			'Client · 2 days overdue'
		);
		expect(turnText({ turn: 'client' }, TODAY)).toBe('Client');
		expect(turnText({ turn: 'studio' }, TODAY)).toBe('Studio');
	});

	it('rounds as 1/3 with the approved extra rounds', () => {
		expect(roundsText({ rounds_used: 1, round_limit: 3, extra_rounds: 0 })).toBe('1/3');
		expect(roundsText({ rounds_used: 4, round_limit: 3, extra_rounds: 1 })).toBe('3/3 (+1 extra)');
	});
});

describe('review_page_due_line', () => {
	const ms = [
		{ current_version: 'v3', state: 'with_client', feedback_due_on: '2026-12-08' },
		{ current_version: 'v9', state: 'approved', feedback_due_on: '2026-12-08' }
	];
	it('shows the due day while the version waits on the client, for the current version only (P-10)', () => {
		expect(versionDueLine(ms, 'v3', TODAY)).toBe('Feedback due Tue 8 Dec');
		expect(versionDueLine(ms, 'v3', '2026-12-10')).toBe('Feedback was due Tue 8 Dec');
		expect(versionDueLine(ms, 'v9', TODAY)).toBe('');
		expect(versionDueLine(ms, 'v1', TODAY)).toBe('');
		expect(versionDueLine([{ current_version: 'v3', state: 'with_client' }], 'v3', TODAY)).toBe('');
	});
});

describe('reopened review (gate P-8, C-6)', () => {
	const reopened = { reopened: true, reopened_at: '2026-12-04T06:30:00Z', reopen_reason: 'The brand colour changed.' };

	it('both sides read it as reopened, with the reason, never as approved', () => {
		const s = reviewLine(studio({ ...reopened, milestone_status: 'in_progress' }), 'studio', TODAY);
		expect(s.text).toMatch(/^Reopened /);
		expect(s.text).toContain('with the client again');
		expect(s.detail).toBe('“The brand colour changed.”');
		const c = reviewLine(client({ ...reopened }), 'client', TODAY);
		expect(c.text).toMatch(/^Reopened by the studio /);
		expect(c.text).toContain('you can comment again');
		expect(c.detail).toBe('“The brand colour changed.”');
		expect(`${s.text} ${c.text}`).not.toContain('Approved');
	});
});