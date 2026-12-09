import { describe, expect, it } from 'vitest';
import { ABANDONED_MS, AUTO_ANSWER_MS, createCallMachine, formatTimer } from './phone.svelte';

function clock(start = 1_000_000) {
	let t = start;
	return {
		now: () => t,
		move: (ms: number) => {
			t += ms;
		}
	};
}

describe('the call state', () => {
	it('goes_idle_starting_ringing_on_call_ended_wrap_up', () => {
		const c = clock();
		const m = createCallMachine(c.now);
		expect(m.phase).toBe('idle');
		expect(m.press({ personId: 'p1', name: 'Anita Rao' })).toBe(true);
		expect(m.phase).toBe('starting');
		// A second press while one is starting does nothing.
		expect(m.press({ personId: 'p2', name: 'Rohan Shah' })).toBe(false);
		m.started({ callId: 'c1', providerCallId: 'sid-1' });
		expect(m.phase).toBe('ringing');
		expect(m.invite('sid-1')).toBe('answer');
		m.connected();
		expect(m.phase).toBe('on_call');
		c.move(134_000);
		expect(formatTimer(m.seconds())).toBe('02:14');
		m.ended();
		expect(m.phase).toBe('ended');
		const w = m.settled(false);
		expect(m.phase).toBe('wrap_up');
		expect(w).toEqual({ personId: 'p1', callId: 'c1', connected: false, source: 'browser' });
		m.reset();
		expect(m.phase).toBe('idle');
		expect(m.call).toBeNull();
	});

	it('an_unknown_result_opens_the_wrap_up_with_both_forms', () => {
		const m = createCallMachine(clock().now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		m.started({ callId: 'c1', providerCallId: null });
		m.connected();
		m.ended();
		expect(m.settled(null)).toEqual({ personId: 'p1', callId: 'c1', connected: undefined, source: 'browser' });
	});

	it('a_start_reply_after_our_leg_was_answered_still_gives_the_call_its_id', () => {
		// Exotel can ring the rep's own leg before the "call started" reply reaches the tab.
		const m = createCallMachine(clock().now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		expect(m.invite(null)).toBe('answer');
		m.connected();
		expect(m.phase).toBe('on_call');
		m.started({ callId: 'c1', providerCallId: 'sid-1' });
		expect(m.phase).toBe('on_call');
		expect(m.call?.callId).toBe('c1');
		m.ended();
		expect(m.settled(false)).toEqual({ personId: 'p1', callId: 'c1', connected: false, source: 'browser' });
	});

	it('a_start_reply_after_the_call_ended_still_gives_the_call_its_id', () => {
		const m = createCallMachine(clock().now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		m.connected();
		m.ended();
		m.started({ callId: 'c1', providerCallId: null });
		expect(m.phase).toBe('ended');
		expect(m.settled(null)).toEqual({ personId: 'p1', callId: 'c1', connected: undefined, source: 'browser' });
	});

	it('a_refused_start_goes_back_to_idle', () => {
		const m = createCallMachine(clock().now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		m.failed();
		expect(m.phase).toBe('idle');
		expect(m.call).toBeNull();
	});

	it('our_own_leg_within_45_seconds_is_answered_by_itself', () => {
		const c = clock();
		const m = createCallMachine(c.now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		m.started({ callId: 'c1', providerCallId: 'sid-1' });
		c.move(AUTO_ANSWER_MS - 1);
		expect(m.invite('sid-1')).toBe('answer');
		// No sid on the invite: still ours (the SDK has one session).
		expect(m.invite(null)).toBe('answer');
	});

	it('any_other_ring_shows_answer_and_decline', () => {
		const c = clock();
		const idle = createCallMachine(c.now);
		expect(idle.invite('sid-x')).toBe('ring');
		const m = createCallMachine(c.now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		m.started({ callId: 'c1', providerCallId: 'sid-1' });
		expect(m.invite('sid-2')).toBe('ring');
		c.move(AUTO_ANSWER_MS + 1);
		expect(m.invite('sid-1')).toBe('ring');
	});

	it('an_incoming_call_is_answered_or_declined', () => {
		const m = createCallMachine(clock().now);
		expect(m.invite('sid-9')).toBe('ring');
		m.incoming({ callId: 'c9', personId: 'p9', name: 'Sana Iqbal' });
		expect(m.phase).toBe('incoming');
		m.connected();
		expect(m.phase).toBe('on_call');
		expect(m.call?.direction).toBe('in');
		m.ended();
		expect(m.settled(true)).toEqual({ personId: 'p9', callId: 'c9', connected: true, source: 'browser' });
		m.reset();
		m.incoming({ callId: 'c10', personId: null, name: 'Unknown caller' });
		m.declined();
		expect(m.phase).toBe('idle');
	});

	it('a_call_started_in_another_tab_is_answered_here', () => {
		const c = clock();
		const m = createCallMachine(c.now);
		m.dialledElsewhere({ personId: 'p1', name: 'Anita Rao', callId: 'c1', providerCallId: 'sid-1' });
		expect(m.phase).toBe('ringing');
		expect(m.invite('sid-1')).toBe('answer');
	});

	it('our_leg_arriving_after_the_rep_hung_up_is_turned_away', () => {
		const c = clock();
		const m = createCallMachine(c.now);
		m.press({ personId: 'p1', name: 'Anita Rao' });
		m.started({ callId: 'c1', providerCallId: 'sid-1' });
		// Hung up while Exotel was still dialling: the invitation can come seconds later.
		m.ended();
		m.settled(false);
		m.reset();
		c.move(5_000);
		expect(m.invite('sid-1')).toBe('refuse');
		expect(m.invite(null)).toBe('refuse');
		// Another call, or much later: it rings.
		expect(m.invite('sid-9')).toBe('ring');
		c.move(ABANDONED_MS);
		expect(m.invite('sid-1')).toBe('ring');
	});
});
