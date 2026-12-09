import { describe, expect, it } from 'vitest';
import { inboxTitle, replyNotice } from './notify';

describe('inbox notices', () => {
	it('the_title_shows_the_count_only_when_something_waits', () => {
		expect(inboxTitle(3)).toBe('Inbox (3)');
		expect(inboxTitle(0)).toBeNull();
	});

	it('a_toast_in_front_and_a_browser_notice_in_the_background', () => {
		const base = { previous: 2, count: 3, permission: 'granted' as const };
		expect(replyNotice({ ...base, visible: true })).toEqual({ via: 'toast', text: 'New reply in your Inbox.' });
		const hidden = replyNotice({ ...base, visible: false });
		expect(hidden).toEqual({ via: 'browser', title: 'Inbox · New reply', body: '3 are waiting.' });
	});

	it('nothing_when_the_count_did_not_go_up_or_alerts_are_off', () => {
		expect(replyNotice({ previous: 3, count: 3, visible: true, permission: 'granted' })).toBeNull();
		expect(replyNotice({ previous: 3, count: 1, visible: false, permission: 'granted' })).toBeNull();
		expect(replyNotice({ previous: 0, count: 1, visible: false, permission: 'denied' })).toBeNull();
		expect(replyNotice({ previous: 0, count: 1, visible: false, permission: 'default' })).toBeNull();
	});

	it('no_name_and_no_message_ever_appears_in_a_notice', () => {
		const names = ['Anita Rao', 'Brightleaf', 'Interested, call me'];
		for (const visible of [true, false]) {
			const n = replyNotice({ previous: 0, count: 1, visible, permission: 'granted' });
			const text = JSON.stringify(n);
			for (const name of names) expect(text).not.toContain(name);
		}
	});
});
