import { describe, expect, it } from 'vitest';
import { render } from 'svelte/server';
import { mayHaveGone } from './FailedMessage.svelte';
import FailedMessage from './FailedMessage.svelte';
import Thread from './Thread.svelte';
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

/** The attributes of the first tag whose attributes include `attr="value"`, in any order (round 7,
 *  tc #14: a regex over attribute order broke on a harmless reorder). */
function tagWith(html: string, attr: string, value: string): Record<string, string> | null {
	for (const m of html.matchAll(/<([a-z][\w-]*)((?:\s+[^\s=>/]+(?:="[^"]*")?)*)\s*\/?>/gi)) {
		const attrs: Record<string, string> = { '': m[1] };
		for (const a of m[2].matchAll(/([^\s=>/]+)(?:="([^"]*)")?/g)) attrs[a[1]] = a[2] ?? '';
		if (attrs[attr] === value) return attrs;
	}
	return null;
}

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
		expect(tagWith(body, 'data-testid', 'wa-retry')?.['aria-disabled']).toBe('true');
		const idle = render(FailedMessage, { props: { message: failed(), onretry: () => {} } }).body;
		expect(tagWith(idle, 'data-testid', 'wa-retry')).not.toHaveProperty('aria-disabled');
		// No onretry (read only): no button at all.
		expect(render(FailedMessage, { props: { message: failed() } }).body).not.toContain('wa-retry');
	});

	it('each_retry_is_described_by_its_own_error', () => {
		// Round 7 (4.8): two rows in one thread, each Retry pointing at its own message's error.
		const messages = [failed({ id: 'm2', error: 'Not on WhatsApp.', at: '2026-12-26T10:05:00Z' }), failed()];
		const { body } = render(Thread, { props: { messages, onretry: () => {} } });
		const retries = [...body.matchAll(/<button\b[^>]*>/g)].map((m) => m[0]).filter((t) => t.includes('data-testid="wa-retry"'));
		expect(retries).toHaveLength(2);
		const errors = retries.map((tag) => {
			const id = tagWith(tag, 'data-testid', 'wa-retry')?.['aria-describedby'] ?? '';
			const target = tagWith(body, 'id', id);
			expect(target?.role).toBe('alert');
			const at = body.indexOf(`id="${id}"`);
			return body.slice(body.indexOf('>', at) + 1, body.indexOf('</p>', at)).trim();
		});
		expect(new Set(errors).size).toBe(2);
		expect(errors.some((e) => e.includes('Not on WhatsApp.'))).toBe(true);
	});
});
