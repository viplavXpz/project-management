import { describe, expect, it } from 'vitest';
import { findRepeat, staleOkIds, toastLift, toastText } from './toast-rules';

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
