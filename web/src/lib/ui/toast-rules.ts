/**
 * The toasts' rules, pure so they are tested (QA-5): a repeated identical toast collapses into
 * one with a count, and the stack sits above any bar fixed to the bottom of the screen.
 */

export interface ToastLike {
	id: number;
	text: string;
	/** `warning`: something to look at, not a failure (the change was saved). */
	tone: 'ok' | 'error' | 'warning';
	count?: number;
	/** Which place on the screen it has (0 and 1; a kept reminder has its own, `REMINDER_SLOT`); it
	 *  keeps it until it goes. */
	slot?: number;
	/** Stays until dismissed. */
	sticky?: boolean;
	/** Not about the page in view (a call-back reminder): never pushed out by a save's toast. */
	keep?: boolean;
	/** Where its link goes (a reminder's lead). */
	link?: { href: string };
}

/** The place a kept toast (a call-back reminder) has, beside the two for everything else. */
export const REMINDER_SLOT = 2;

/** The place for a new toast, and the id of the toast that makes room.
 *
 * - Two places for saves, Undo and errors: when both are taken, the oldest that would go by itself
 *   makes room, else the oldest.
 * - A kept toast (a call-back reminder) has a place of its own (`REMINDER_SLOT`), so it never takes
 *   one of the two (round 4, ux #6: with a reminder up, a save's toast pushed out an unread error)
 *   and nothing pushes it out (round 3, sdr #6). A newer reminder takes the older one's place. */
export function placeToast(list: ToastLike[], keep = false, max = 2): { slot: number; drop: number | null } {
	if (keep) return { slot: REMINDER_SLOT, drop: list.find((t) => t.keep || t.slot === REMINDER_SLOT)?.id ?? null };
	const own = list.filter((t) => !t.keep && t.slot !== REMINDER_SLOT);
	const taken = new Set(own.map((t) => t.slot));
	for (let slot = 0; slot < max; slot++) if (!taken.has(slot)) return { slot, drop: null };
	const out = own.find((t) => !t.sticky) ?? own[0];
	return { slot: out.slot ?? 0, drop: out.id };
}

/** Where pressing a toast's link takes it down: at once, or for a kept toast (a reminder's Open)
 *  only once the page has moved to this path (round 3, ux #4: "Keep editing" on a half-logged
 *  outcome stopped the move and the reminder was gone for good). */
export function closeOnLink(t: Pick<ToastLike, 'keep' | 'link'>, base: string): { now: true } | { now: false; path: string } {
	if (!t.keep || !t.link) return { now: true };
	return { now: false, path: new URL(t.link.href, base).pathname };
}

/** The call-back reminders to take down (round 3, sdr #6): every kept toast whose lead is no
 *  longer one to remind about (`due`: the lead ids of the timed call-backs still to make), and,
 *  when a new reminder comes (`incoming`), the older ones, so a newer reminder replaces an older
 *  one instead of both holding the two places. */
export function staleReminders(list: ToastLike[], due: ReadonlySet<string>, incoming = false): number[] {
	const lead = (t: ToastLike) => /\/sales\/people\/([^/?#]+)/.exec(t.link?.href ?? '')?.[1] ?? null;
	return list.filter((t) => t.keep).filter((t) => incoming || !due.has(lead(t) ?? '')).map((t) => t.id);
}

/** How long it stays: 8 s with Undo, 4 s without; an error stays until closed (0). */
export function toastMs(tone: ToastLike['tone'], undo: boolean): number {
	return tone === 'error' ? 0 : undo ? 8000 : 4000;
}

/** The index of a toast already showing the same text and tone, or -1. */
export function findRepeat(list: ToastLike[], text: string, tone: ToastLike['tone']): number {
	return list.findIndex((t) => t.text === text && t.tone === tone);
}

/** The ids of the "done" toasts still showing: a failure removes them, so the live region never
 *  reads "Milestone saved." next to the error that followed (STUDIO-10). */
export function staleOkIds(list: ToastLike[]): number[] {
	return list.filter((t) => t.tone === 'ok').map((t) => t.id);
}

/** "Saved" or "Saved (×3)". */
export function toastText(t: ToastLike): string {
	return t.count && t.count > 1 ? `${t.text} (×${t.count})` : t.text;
}

/**
 * How many pixels the toast stack must be raised so it does not cover the bars stacked at the
 * bottom edge: `bars` are the bounding boxes (viewport pixels) of the page's bottom bars. A bar
 * counts when it touches the bottom edge or the top of a bar that does (the item bar with the
 * review actions stacked on it); bars in the page flow, away from the edge, are ignored. A
 * `floating` bar (fixed, a little above the foot: the call card) counts when it overlaps the
 * stack's `column`. `cover` is what the phone's on-screen keyboard covers at the foot (`--keyboard-cover`):
 * the stack never stands lower than the keyboard's top, with or without a bar.
 */
export function toastLift(
	bars: { top: number; bottom: number; left?: number; right?: number; floating?: boolean }[],
	viewportHeight: number,
	gap = 8,
	column?: { left: number; right: number },
	cover = 0
): number {
	const foot = viewportHeight - Math.max(0, cover);
	let edge = foot;
	for (const b of [...bars].sort((x, y) => y.bottom - x.bottom)) {
		if (b.bottom >= edge - 2 && b.top < edge) edge = b.top;
	}
	// A card that floats a little above the foot (the call card at the bottom right of a wide
	// window) counts too when it stands in the stack's column: the stack goes above it.
	if (column) {
		for (const b of bars) {
			const across = b.left !== undefined && b.right !== undefined && b.left < column.right && b.right > column.left;
			if (b.floating && across && b.top < edge && b.bottom > viewportHeight / 2) edge = b.top;
		}
	}
	return edge < viewportHeight ? viewportHeight - edge + gap : 0;
}

/**
 * How many pixels the stack moves right so it clears a card floating at the window's foot beside
 * it (`data-toast-beside`: the needs-email card at the bottom left, UI round 2, no. 10). `column`
 * is the stack's box as it stands with no shift; a card counts when it meets that box both ways.
 * The stack then starts `gap` past the card's right edge, but never runs past the window's right
 * edge (`viewportWidth`, less `gap`). 0 when nothing is in the way.
 */
export function toastShift(
	column: { left: number; right: number; top: number; bottom: number },
	cards: { left: number; right: number; top: number; bottom: number }[],
	viewportWidth: number,
	gap = 8
): number {
	let need = 0;
	for (const c of cards) {
		const meets = c.left < column.right && c.right > column.left && c.top < column.bottom && c.bottom > column.top;
		if (meets) need = Math.max(need, c.right + gap - column.left);
	}
	return Math.max(0, Math.min(need, viewportWidth - gap - column.right));
}

/**
 * Where the stack sits so it never covers a form the rep is filling in (a part of the page marked
 * `data-toast-clear`: the outcome form). Beside it on a wide screen (the form is the right-hand
 * column, so the stack goes bottom left); where the page stacks (1023 px and below: the form is
 * a block under the history, or a sheet on a phone), at the top.
 */
export function toastCorner(s: { form: boolean; stacked: boolean }): 'centre' | 'left' | 'top' {
	if (!s.form) return 'centre';
	return s.stacked ? 'top' : 'left';
}
