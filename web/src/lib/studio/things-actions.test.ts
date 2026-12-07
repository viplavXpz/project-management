import { describe, expect, it } from 'vitest';
import { orderActions, splitActions, thingTone } from './things';

describe('one visible action per row', () => {
	it('splits_the_first_from_the_rest', () => {
		expect(splitActions<string>([])).toEqual({ shown: null, more: [] });
		expect(splitActions(['a'])).toEqual({ shown: 'a', more: [] });
		expect(splitActions(['a', 'b', 'c'])).toEqual({ shown: 'a', more: ['b', 'c'] });
	});

	it('copy_message_is_never_the_shown_one_when_something_else_can_be_done', () => {
		expect(orderActions(['copy_message', 'resend_invitation'])).toEqual(['resend_invitation', 'copy_message']);
		expect(orderActions(['record_answer', 'copy_message', 'ask_new_date'])).toEqual(['record_answer', 'ask_new_date', 'copy_message']);
		expect(orderActions(['copy_message'])).toEqual(['copy_message']);
		expect(orderActions([])).toEqual([]);
	});
});

describe('the dot of a row', () => {
	const waiting = new Set(['w']);
	it('is_red_for_trouble_blue_for_the_client_and_orange_for_your_move', () => {
		expect(thingTone({ kind: 'late_work', key: 'a' }, waiting)).toBe('red');
		expect(thingTone({ kind: 'double_booking', key: 'a' }, waiting)).toBe('red');
		expect(thingTone({ kind: 'review', key: 'w' }, waiting)).toBe('blue');
		expect(thingTone({ kind: 'unassigned_feedback', key: 'a' }, waiting)).toBe('orange');
	});
});
