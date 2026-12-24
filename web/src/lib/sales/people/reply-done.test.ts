import { describe, expect, it } from 'vitest';
import { REPLY_DONE_LABEL, replyDoneBody } from './reply-done';

describe("the lead page's Mark reply done (round 2, 24 Dec)", () => {
	it('clears only the reply the banner names, never the missed call', () => {
		expect(replyDoneBody({ replied_on: 'whatsapp', replied_at: '2026-12-08T03:30:00Z' })).toEqual({ seen_at: '2026-12-08T03:30:00Z', channels: ['whatsapp'] });
		expect(replyDoneBody({ replied_on: 'email', replied_at: '2026-12-08T03:30:00Z' })).toEqual({ seen_at: '2026-12-08T03:30:00Z', channels: ['email'] });
	});
	it('sends nothing without a reply on screen', () => {
		expect(replyDoneBody({ replied_on: null, replied_at: '2026-12-08T03:30:00Z' })).toBeNull();
		expect(replyDoneBody({ replied_on: 'whatsapp', replied_at: null })).toBeNull();
	});
	it('says which flag it clears', () => {
		expect(REPLY_DONE_LABEL).toBe('Mark reply done');
	});
});
