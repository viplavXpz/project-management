import { describe, expect, it } from 'vitest';
import {
	CLIENT_STATUSES,
	clientStatusText,
	dueLine,
	loggedLine,
	studioStatusText
} from './vocabulary';

describe('vocabulary_table', () => {
	it('words every client status (D14)', () => {
		const words = Object.fromEntries(CLIENT_STATUSES.map((s) => [s, clientStatusText(s, 3, 'Out of scope')]));
		expect(words).toEqual({
			draft: 'Not sent yet',
			with_studio: 'With the studio',
			being_changed: 'Being worked on',
			changed: 'Fixed in Version 3',
			confirmed: 'Looks good',
			reopened: 'Sent back',
			not_changing: 'Not changing: Out of scope'
		});
		expect(clientStatusText('changed', null)).toBe('Fixed in a newer version');
		expect(clientStatusText('not_changing', null, null)).toBe('Not changing');
	});

	it('shows the stored words to the studio', () => {
		expect(studioStatusText('logged')).toBe('From the client, not recorded yet');
		expect(studioStatusText('open')).toBe('Not started');
		expect(studioStatusText('in_progress')).toBe('In progress');
		expect(studioStatusText('not_changing')).toBe('Not changing');
		expect(studioStatusText('resolved')).toBe('Resolved');
	});

	it('says how the studio logged feedback, never who', () => {
		const today = '2026-12-05';
		expect(loggedLine({ via: 'call', agreed_on: '2026-12-02', note: 'x' }, today)).toBe(
			'Added by the studio from your call, 2 Dec'
		);
		expect(loggedLine({ via: 'whatsapp', agreed_on: '2025-12-02', note: 'x' }, today)).toBe(
			'Added by the studio from your WhatsApp message, 2 Dec 2025'
		);
		expect(loggedLine({ via: 'other', agreed_on: '2026-12-02', note: '' }, today)).toBe(
			'Added by the studio from your conversation, 2 Dec'
		);
	});

	it('words the feedback due date before and after it', () => {
		expect(dueLine('2026-12-02', '2026-12-01')).toBe('Feedback due Wed 2 Dec (18:00 IST)');
		expect(dueLine('2026-12-02', '2026-12-02')).toBe('Feedback due today (18:00 IST)');
		expect(dueLine('2026-12-02', '2026-12-04')).toBe('Feedback was due Wed 2 Dec');
		expect(dueLine(null, '2026-12-04')).toBe('');
	});
});
