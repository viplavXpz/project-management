import { describe, expect, it } from 'vitest';
import { findRepeat, placeToast, staleOkIds, toastLift, toastMs, toastText } from './toast-rules';

describe('toast_rules', () => {
	const list = [
		{ id: 1, text: 'Saved', tone: 'ok' as const },
		{ id: 2, text: 'Saved', tone: 'error' as const }
	];
	it('collapses an identical toast and keeps different tones apart (QA-5)', () => {
		expect(findRepeat(list, 'Saved', 'ok')).toBe(0);
		expect(findRepeat(list, 'Saved', 'error')).toBe(1);
		expect(findRepeat(list, 'Sent', 'ok')).toBe(-1);
		expect(toastText({ id: 1, text: 'Saved', tone: 'ok' })).toBe('Saved');
		expect(toastText({ id: 1, text: 'Saved', tone: 'ok', count: 3 })).toBe('Saved (×3)');
	});

	it('lifts the stack above a bar at the bottom edge, ignores bars in the page (QA-5)', () => {
		// 812 px tall phone: the item bar is 64 px (748-812) and the actions bar 100 px above it.
		expect(toastLift([{ top: 748, bottom: 812 }], 812)).toBe(72);
		// The review actions are stacked on the item bar: the toast clears both.
		expect(toastLift([{ top: 748, bottom: 812 }, { top: 648, bottom: 748 }], 812)).toBe(172);
		expect(toastLift([{ top: 648, bottom: 812 }], 812)).toBe(172);
		// A bar scrolled into the middle of the page does not count; neither does one below the fold.
		expect(toastLift([{ top: 300, bottom: 400 }, { top: 900, bottom: 960 }], 812)).toBe(0);
		expect(toastLift([], 812)).toBe(0);
	});
});

describe('stale_done_toasts', () => {
	it('lists the done toasts only, so a failure clears "saved" and keeps itself (STUDIO-10)', () => {
		const list = [
			{ id: 1, text: 'Milestone saved.', tone: 'ok' as const },
			{ id: 2, text: 'Could not save', tone: 'error' as const },
			{ id: 3, text: 'Heads up', tone: 'warning' as const }
		];
		expect(staleOkIds(list)).toEqual([1]);
	});
});

describe('toast_places', () => {
	const t = (id: number, slot: number, sticky = false) => ({ id, slot, sticky, text: `t${id}`, tone: 'ok' as const });
	it('two_places_and_a_third_takes_the_oldest_that_would_go_by_itself', () => {
		expect(placeToast([])).toEqual({ slot: 0, drop: null });
		expect(placeToast([t(1, 1)])).toEqual({ slot: 0, drop: null });
		expect(placeToast([t(1, 1, true), t(2, 0)])).toEqual({ slot: 0, drop: 2 });
		expect(placeToast([t(1, 1, true), t(2, 0, true)])).toEqual({ slot: 1, drop: 1 });
	});
	it('undo_has_8_seconds_and_an_error_waits_to_be_closed', () => {
		expect(toastMs('ok', true)).toBe(8000);
		expect(toastMs('ok', false)).toBe(4000);
		expect(toastMs('error', false)).toBe(0);
	});
});
