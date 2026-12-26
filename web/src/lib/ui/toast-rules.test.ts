import { describe, expect, it } from 'vitest';
import { closeOnLink, findRepeat, placeToast, REMINDER_SLOT, staleOkIds, staleReminders, toastCorner, toastLift, toastMs, toastText, toastShift } from './toast-rules';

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
		// The phone's keyboard: the stack rises by what it covers, with or without a bar on it.
		expect(toastLift([], 812, 8, undefined, 300)).toBe(308);
		expect(toastLift([{ top: 436, bottom: 512 }], 812, 8, undefined, 300)).toBe(384);
		expect(toastLift([], 812, 8, undefined, 0)).toBe(0);
	});
	it('goes above the call card floating at the bottom right when the card stands in its column', () => {
		const card = { top: 600, bottom: 752, left: 437, right: 737, floating: true };
		// The stack spans 208 to 608 (a folded sidebar at 768 px): above the card.
		expect(toastLift([card], 768, 8, { left: 208, right: 608 })).toBe(176);
		// Clear of it (a wide window): no lift.
		expect(toastLift([card], 768, 8, { left: 100, right: 400 })).toBe(0);
		// Without a column (an older caller) or a card that is not floating: as before.
		expect(toastLift([card], 768)).toBe(0);
		expect(toastLift([{ ...card, floating: false }], 768, 8, { left: 208, right: 608 })).toBe(0);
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

describe('toasts_never_cover_a_form', () => {
	it('sit_at_the_bottom_centre_when_no_form_is_on_the_page', () => {
		expect(toastCorner({ form: false, stacked: false })).toBe('centre');
		expect(toastCorner({ form: false, stacked: true })).toBe('centre');
	});
	it('move_to_the_bottom_left_beside_a_form_on_a_wide_screen', () => {
		expect(toastCorner({ form: true, stacked: false })).toBe('left');
	});
	it('go_to_the_top_where_the_page_stacks_phone_and_tablet', () => {
		expect(toastCorner({ form: true, stacked: true })).toBe('top');
	});
});

describe('toastShift (UI round 2, no. 10)', () => {
	const column = { left: 603, right: 1003, top: 680, bottom: 744 };
	it('steps the stack right of a card at the foot beside it', () => {
		const card = { left: 256, right: 640, top: 560, bottom: 752 };
		expect(toastShift(column, [card], 1366)).toBe(640 + 8 - 603);
	});
	it('does nothing when the card is not in the way', () => {
		expect(toastShift(column, [{ left: 256, right: 590, top: 560, bottom: 752 }], 1366)).toBe(0);
		// Above the stack, not beside it.
		expect(toastShift(column, [{ left: 256, right: 640, top: 100, bottom: 300 }], 1366)).toBe(0);
		expect(toastShift(column, [], 1366)).toBe(0);
	});
	it('never runs past the window\'s right edge', () => {
		expect(toastShift(column, [{ left: 256, right: 900, top: 560, bottom: 752 }], 1100)).toBe(1100 - 8 - 1003);
	});
});

describe('call-back reminders (round 3, sdr #6)', () => {
	const reminder = (id: number, slot: number, lead: string) => ({ id, slot, sticky: true, keep: true, text: `Call-back in 5 minutes: ${lead}`, tone: 'warning' as const, link: { href: `/sales/people/${lead}` } });
	const saved = (id: number, slot: number) => ({ id, slot, text: 'Call saved', tone: 'ok' as const });
	it('a save toast never pushes a reminder out', () => {
		const r = REMINDER_SLOT;
		// A reminder and a save toast: the next save takes the other free place; nothing goes.
		expect(placeToast([reminder(1, r, 'a'), saved(2, 1)])).toEqual({ slot: 0, drop: null });
		// Both places taken: a save pushes out the older save, never the reminder.
		expect(placeToast([reminder(1, r, 'a'), saved(2, 1), saved(4, 0)])).toEqual({ slot: 1, drop: 2 });
		// A new reminder takes the reminder's place, and the older reminder goes.
		expect(placeToast([saved(2, 0)], true)).toEqual({ slot: r, drop: null });
		expect(placeToast([reminder(1, r, 'a'), saved(2, 0)], true)).toEqual({ slot: r, drop: 1 });
	});
	it('with a reminder up, a save and an error never push each other out through it (round 4, ux #6)', () => {
		const r = REMINDER_SLOT;
		const error = { id: 3, slot: 0, sticky: true, text: 'Failed', tone: 'error' as const };
		// The reminder holds its own place: an unread error and a new save both show.
		expect(placeToast([reminder(1, r, 'a'), error])).toEqual({ slot: 1, drop: null });
		// A third toast pushes out the save that would go by itself, not the unread error.
		expect(placeToast([reminder(1, r, 'a'), error, saved(2, 1)])).toEqual({ slot: 1, drop: 2 });
		// A reminder coming in leaves the error and the save where they are.
		expect(placeToast([error, saved(2, 1)], true)).toEqual({ slot: r, drop: null });
	});
	it("a reminder's Open takes it down only once the page has moved (ux #4)", () => {
		expect(closeOnLink(reminder(1, 0, 'a'), 'https://studio.test/sales/today')).toEqual({ now: false, path: '/sales/people/a' });
		expect(closeOnLink({ link: { href: '/companies/c1' } }, 'https://studio.test/')).toEqual({ now: true });
		expect(closeOnLink({ keep: true }, 'https://studio.test/')).toEqual({ now: true });
	});
	it('a reminder goes once its lead was called or left the timed call-backs, and a newer one replaces it', () => {
		const list = [reminder(1, 0, 'a'), saved(2, 1), reminder(3, 1, 'b')];
		expect(staleReminders(list, new Set(['a', 'b']))).toEqual([]);
		expect(staleReminders(list, new Set(['b']))).toEqual([1]);
		expect(staleReminders(list, new Set())).toEqual([1, 3]);
		expect(staleReminders(list, new Set(['a', 'b']), true)).toEqual([1, 3]);
	});
});
