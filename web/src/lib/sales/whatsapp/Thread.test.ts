import { describe, expect, it } from 'vitest';
import { render } from 'svelte/server';
import { mayHaveGone } from './FailedMessage.svelte';
import FailedMessage from './FailedMessage.svelte';
import type { WaMessage } from './types';

const failed = (over: Partial<WaMessage & { may_have_gone: boolean }> = {}) => ({
	id: 'm1',
	direction: 'out' as const,
	body: 'Hello',
	template: null,
	status: 'failed' as const,
	error: "WhatsApp didn't answer, so it may have gone. Check the conversation before sending again.",
	sent_by: null,
	at: '2026-12-26T10:00:00Z',
	media: null,
	...over
});

describe('the thread', () => {
	it('a_send_that_may_have_gone_asks_before_retry', () => {
		// The server's flag decides (round 6, 4.8), never the words.
		expect(mayHaveGone(failed({ may_have_gone: true }))).toBe(true);
		expect(mayHaveGone(failed({ may_have_gone: false }))).toBe(false);
		// A thread from before the flag: Retry sends at once, as for a plain refusal.
		expect(mayHaveGone(failed())).toBe(false);
	});

	it('a_failed_message_keeps_its_question_out_of_the_alert', () => {
		// Round 6 (4.3, 4.4): one row for Activity and the thread; the error is the alert, Retry
		// sits beside it, outside it.
		const { body } = render(FailedMessage, { props: { message: failed({ may_have_gone: true }), onretry: () => {} } });
		expect(body).toContain('role="alert"');
		const alert = body.slice(body.indexOf('role="alert"'), body.indexOf('</p>', body.indexOf('role="alert"')));
		expect(alert).toContain('may have gone');
		expect(alert).not.toContain('Retry');
		expect(body).toContain('data-testid="wa-retry"');
	});

	it('a_send_on_its_way_greys_retry', () => {
		const { body } = render(FailedMessage, { props: { message: failed(), busy: true, onretry: () => {} } });
		expect(body).toMatch(/aria-disabled="true"[^>]*data-testid="wa-retry"/);
		// No onretry (read only): no button at all.
		expect(render(FailedMessage, { props: { message: failed() } }).body).not.toContain('wa-retry');
	});
});
