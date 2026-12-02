import { describe, expect, it } from 'vitest';
import { reviewLine, shortDay, versionDueLine, type ReviewStudio } from './review-summary';

const TODAY = '2026-12-05';

const line = (extra: Partial<ReviewStudio>) =>
	reviewLine(
		{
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
			feedback_due_on: '2026-12-08',
			...extra
		} as ReviewStudio,
		TODAY
	);

describe('the review of a milestone, for the studio', () => {
	it('names the day as "Tue 1 Dec"', () => {
		expect(shortDay('2026-12-01')).toBe('Tue 1 Dec');
	});

	it('with the client: since when, when feedback is due, how late', () => {
		expect(line({})).toEqual({ text: 'With client since Tue 1 Dec, feedback due Tue 8 Dec (18:00 IST)', tone: 'neutral' });
		expect(line({ client_overdue_days: 2 })).toEqual({ text: 'With client since Tue 1 Dec, 2 days late', tone: 'warn' });
		expect(line({ client_overdue_days: 1 }).text).toContain('1 day late');
	});

	it('changes requested, an extra round, nothing yet', () => {
		expect(line({ state: 'with_studio', last_round: 2 }).text).toBe('Changes requested (round 2)');
		expect(line({ state: 'extra_pending' })).toEqual({ text: 'The client asks for an extra round', tone: 'warn' });
		expect(line({ state: 'not_shared', current_version: undefined }).text).toBe('Nothing shared for review yet');
	});

	it('approved in the portal, or told to the studio: how, when and who added it', () => {
		expect(line({ state: 'approved', approved_on: '2026-12-04' })).toEqual({ text: 'Approved 4 Dec', tone: 'good' });
		expect(
			line({
				state: 'approved',
				approved_on: '2026-12-04',
				approved_on_behalf: {
					via: 'call',
					agreed_on: '2026-12-04',
					note: 'Approved on the call.',
					recorded_by: { name: 'Lena' },
					recorded_at: '2026-12-04T10:00:00Z'
				}
			} as Partial<ReviewStudio>)
		).toEqual({ text: 'Approved on a call, 4 Dec. Added by Lena', detail: '“Approved on the call.”', tone: 'good' });
	});

	it('reopened (gate P-8, C-6): with the reason, never as approved', () => {
		const s = line({ reopened: true, reopened_at: '2026-12-04T06:30:00Z', reopen_reason: 'The brand colour changed.' });
		expect(s.text).toMatch(/^Reopened .*with the client again$/);
		expect(s.detail).toBe('“The brand colour changed.”');
		expect(s.text).not.toContain('Approved');
	});
});

describe('the due line of the review room', () => {
	const ms = [
		{ current_version: 'v3', state: 'with_client', feedback_due_on: '2026-12-08' },
		{ current_version: 'v9', state: 'approved', feedback_due_on: '2026-12-08' }
	];
	it('shows the due day while the version waits on the client, for the current version only (P-10)', () => {
		expect(versionDueLine(ms, 'v3', TODAY)).toBe('Feedback due Tue 8 Dec (18:00 IST)');
		expect(versionDueLine(ms, 'v3', '2026-12-10')).toBe('Feedback was due Tue 8 Dec');
		expect(versionDueLine(ms, 'v9', TODAY)).toBe('');
		expect(versionDueLine(ms, 'v1', TODAY)).toBe('');
		expect(versionDueLine([{ current_version: 'v3', state: 'with_client' }], 'v3', TODAY)).toBe('');
	});
});
