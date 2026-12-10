import { describe, expect, it } from 'vitest';
import { draftLine, GROUP_LABEL, STATUS_OPTIONS, clientDateLabel, doneHint, dueLabel, fixPlaceLabel, fixSourceLabel, placeholderLabel, startLabel } from './labels';

describe('startLabel', () => {
	it('says nothing for a planned start before today', () => {
		expect(startLabel('2026-12-02', '2026-12-05')).toBe('');
	});
	it('says starts today on the day', () => {
		expect(startLabel('2026-12-05', '2026-12-05')).toBe('starts today');
	});
	it('says starts with the weekday for a later start', () => {
		expect(startLabel('2026-12-08', '2026-12-05')).toBe('starts Tue 8 Dec');
	});
});

describe('dueLabel', () => {
	it('counts calendar days overdue', () => {
		expect(dueLabel('2026-12-04', '2026-12-05', 0)).toBe('1 day overdue');
		expect(dueLabel('2026-12-03', '2026-12-05', 0)).toBe('2 days overdue');
	});
	it('says due today on the day', () => {
		expect(dueLabel('2026-12-05', '2026-12-05', 1)).toBe('due today');
	});
	it('counts working days left', () => {
		expect(dueLabel('2026-12-09', '2026-12-05', 1)).toBe('1 working day left');
		expect(dueLabel('2026-12-12', '2026-12-05', 5)).toBe('5 working days left');
		expect(dueLabel('2026-12-07', '2026-12-05', 0)).toBe('no working days left');
	});
});

describe('clientDateLabel', () => {
	it('names the client date', () => {
		expect(clientDateLabel('2026-12-12')).toBe('client date 12 Dec');
	});
});

describe('labels', () => {
	it('names the four groups in order and the three statuses', () => {
		expect(Object.values(GROUP_LABEL)).toEqual(['Overdue', 'Today', 'This week', 'Later']);
		expect(STATUS_OPTIONS.map((s) => s.label)).toEqual(['Not started', 'In progress', 'Done']);
	});
});

describe('doneHint', () => {
	it('is null when Done may be chosen', () => {
		expect(doneHint({ can_set_done: true, milestone: { kind: 'internal' } })).toBeNull();
	});
	it('explains a review task', () => {
		expect(doneHint({ can_set_done: false, milestone: { kind: 'review' } })).toBe('Done when the client approves');
	});
	it('explains a delivery task', () => {
		expect(doneHint({ can_set_done: false, milestone: { kind: 'delivery' } })).toBe('Done when the files are delivered');
	});
});

describe('placeholderLabel', () => {
	it('says dates are not set for template dates only', () => {
		expect(placeholderLabel({ is_placeholder: true })).toBe('Dates not set yet');
		expect(placeholderLabel({ is_placeholder: false })).toBeNull();
	});
});

describe('fixSourceLabel', () => {
	it('reads from the clients call, with the day', () => {
		expect(fixSourceLabel({ via: 'call', agreed_on: '2026-12-02' })).toBe("From the client's call, 2 Dec");
		expect(fixSourceLabel({ via: 'meeting', agreed_on: '2026-12-02' })).toBe("From the client's meeting, 2 Dec");
		expect(fixSourceLabel({ via: 'email', agreed_on: '2026-12-02' })).toBe("From the client's email, 2 Dec");
		expect(fixSourceLabel({ via: 'whatsapp', agreed_on: '2026-12-02' })).toBe("From the client's WhatsApp message, 2 Dec");
		expect(fixSourceLabel({ via: 'other', agreed_on: '2026-12-02' })).toBe('From the client, 2 Dec');
	});
	it('says plainly it is the clients when nothing was recorded', () => {
		expect(fixSourceLabel(undefined)).toBe("From the client's review");
	});
});

describe('fixPlaceLabel', () => {
	it('names the number and the frame or pin', () => {
		expect(fixPlaceLabel({ number: 4, frame: 120, is_pin: false })).toBe('Fix #4, frame 121');
		expect(fixPlaceLabel({ number: 5, is_pin: true })).toBe('Fix #5, 3D pin');
		expect(fixPlaceLabel({ is_pin: false })).toBe('Fix');
	});
});

import { fixState, fixesHeading, inDraftLabel, nextVersionLabel, versionOfLink } from './labels';
describe('fixes in My work', () => {
	it('Done wins, then started', () => {
		expect(fixState({ done: true, status: 'in_progress' })).toBe('done');
		expect(fixState({ done: false, status: 'in_progress' })).toBe('in_progress');
		expect(fixState({ done: false, status: 'reopened' })).toBe('not_started');
	});
	it('words and links', () => {
		expect(fixesHeading(1)).toBe('1 comment from the client to fix');
		expect(fixesHeading(10)).toBe('10 comments from clients to fix');
		expect(fixesHeading(0)).toBe('Comments from clients, nothing left to fix');
		expect(inDraftLabel({ number: 2, with: 'Lena Fischer' })).toBe('In Draft 2, with Lena');
		expect(inDraftLabel({ number: 3 })).toBe('In Draft 3, with the Lead Artist');
		expect(versionOfLink('/projects/p1/versions/v9?item=i&comment=c')).toBe('v9');
		expect(nextVersionLabel(null, true)).toBe('Dates not set yet');
	});
});

describe('draftLine: what came back from QC', () => {
	const d = { state: 'needs_work' as const, checker: 'Meera Nair', may_share: true };
	it('says who said what, and what is next', () => {
		expect(draftLine(d)).toBe('Needs work, says Meera');
		expect(draftLine({ ...d, state: 'passed' })).toBe('QC passed by Meera. Ready to share with the client.');
		expect(draftLine({ ...d, state: 'passed', may_share: false })).toBe('QC passed by Meera. A colleague shares it.');
		expect(draftLine({ ...d, checker: 'Studio' })).toBe('Needs work, says a colleague');
	});
});
