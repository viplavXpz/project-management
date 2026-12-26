import { describe, expect, it } from 'vitest';
import { mayHaveGone } from './Thread.svelte';

describe('the thread', () => {
	it('a_send_that_may_have_gone_asks_before_retry', () => {
		// The rep's own words (round 5, 4.3), and the reminder job's.
		expect(mayHaveGone("WhatsApp didn't answer, so it may have gone. Check the conversation before sending again.")).toBe(true);
		expect(mayHaveGone('it may or may not have gone out, so it was not sent again')).toBe(true);
		// A plain refusal sent nothing: Retry sends at once.
		expect(mayHaveGone('WhatsApp is limiting messages from our number for now. Try again later.')).toBe(false);
		expect(mayHaveGone(null)).toBe(false);
	});
});
