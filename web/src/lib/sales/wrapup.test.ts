import { beforeEach, describe, expect, it } from 'vitest';
import { wrapUp } from './wrapup.svelte';

describe('the wrap-up state', () => {
	beforeEach(() => wrapUp.close());

	it('open_sets_pending', () => {
		expect(wrapUp.pending).toBeNull();
		expect(wrapUp.open({ personId: 'p1', callId: 'c1', connected: true, source: 'browser' })).toBe(true);
		expect(wrapUp.pending).toEqual({ personId: 'p1', callId: 'c1', connected: true, source: 'browser' });
	});

	it('a_second_person_is_refused_while_one_is_pending', () => {
		wrapUp.open({ personId: 'p1', source: 'phone' });
		expect(wrapUp.open({ personId: 'p2', source: 'phone' })).toBe(false);
		expect(wrapUp.pending?.personId).toBe('p1');
	});

	it('the_same_person_is_allowed_call_again', () => {
		wrapUp.open({ personId: 'p1', callId: 'c1', source: 'browser' });
		expect(wrapUp.open({ personId: 'p1', callId: 'c2', source: 'browser' })).toBe(true);
		expect(wrapUp.pending?.callId).toBe('c2');
	});

	it('close_clears', () => {
		wrapUp.open({ personId: 'p1', source: 'phone' });
		wrapUp.close();
		expect(wrapUp.pending).toBeNull();
		expect(wrapUp.open({ personId: 'p2', source: 'phone' })).toBe(true);
	});
});
