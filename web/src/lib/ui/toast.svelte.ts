/**
 * Short confirmations ("Saved", "Invitation sent"), so every save gives visible and audible
 * feedback without moving focus. `toast('Hero film moved to Arjun', { undo })` adds Undo for 8 s:
 * `undo` sends the opposite change. The same reversal must also be possible from the page itself
 * (WCAG 2.2.1). The same message shown again while it is still up does not stack: it keeps one
 * toast and counts it ("Saved (×2)"). At most two show, plus a call-back reminder in a place of
 * its own; an error stays until it is closed.
 */
import { findRepeat, placeToast, staleOkIds, toastMs, type ToastLike } from './toast-rules';

/** A link at the end of a toast ("Priya Shah added · Open"): where it goes. */
export interface ToastLink {
	label: string;
	href: string;
}

export interface Toast extends ToastLike {
	sticky: boolean;
	undo?: () => void;
	link?: ToastLink;
	/** Not about the page in view (a call-back reminder): `clearToasts` leaves it. */
	keep?: boolean;
}

export interface ToastOptions {
	tone?: Toast['tone'];
	/** Milliseconds; 0 stays until dismissed. Default: 8 s with Undo or a link, 4 s without, errors stay. */
	ms?: number;
	undo?: () => void;
	/** A link after the words ("Open"), for what was made somewhere else than the page in view. */
	link?: ToastLink;
	/** Not about the page in view (a call-back reminder): the next lead's `clearToasts` leaves it
	 *  up (UX round 2, no. 10). */
	keep?: boolean;
}

let next = 1;
/** The running clock of each toast: what is left, and since when. */
const clocks = new Map<number, { timer?: ReturnType<typeof setTimeout>; left: number; since: number }>();

export const toasts = $state<Toast[]>([]);

function start(id: number, ms: number) {
	clearTimeout(clocks.get(id)?.timer);
	clocks.delete(id);
	if (ms > 0) clocks.set(id, { timer: setTimeout(() => dismiss(id), ms), left: ms, since: Date.now() });
}

/** Show a message. `toast(text, 'error')` and `toast(text, 'warning', 8000)` are short forms. */
export function toast(text: string, how: Toast['tone'] | ToastOptions = 'ok', time?: number) {
	const { tone = 'ok', ms = time, undo, link, keep } = typeof how === 'string' ? { tone: how } as ToastOptions : how;
	const stay = ms ?? toastMs(tone, !!undo || !!link);
	const again = findRepeat(toasts, text, tone);
	let id: number;
	if (again >= 0) {
		id = toasts[again].id;
		toasts[again].count = (toasts[again].count ?? 1) + 1;
		toasts[again].undo = undo;
		toasts[again].link = link;
		if (stay === 0) toasts[again].sticky = true;
	} else {
		const place = placeToast(toasts, !!keep);
		if (place.drop !== null) dismiss(place.drop);
		id = next++;
		toasts.push({ id, text, tone, sticky: stay === 0, undo, link, keep, slot: place.slot });
	}
	// An action often removes the very button that was clicked (a row, a dialog): if focus fell
	// back to the page body, put it on the main content so keyboard users keep their place.
	setTimeout(() => {
		if (document.activeElement === document.body) document.getElementById('main')?.focus();
	}, 400);
	start(id, stay);
}

/** The pointer or the focus is on it: its time stands still. */
export function hold(id: number) {
	const c = clocks.get(id);
	if (!c?.timer) return;
	clearTimeout(c.timer);
	c.timer = undefined;
	c.left = Math.max(1000, c.left - (Date.now() - c.since));
}

export function release(id: number) {
	const c = clocks.get(id);
	if (c && !c.timer) start(id, c.left);
}

/** Take the newest change back, if its toast still offers it. */
export function undoToast(id?: number): boolean {
	const t = id === undefined ? toasts.findLast((x) => x.undo) : toasts.find((x) => x.id === id);
	if (!t?.undo) return false;
	const undo = t.undo;
	dismiss(t.id);
	undo();
	return true;
}

/** A failure is about to be shown: take down the "saved" toasts that are still up. */
export function dismissDone() {
	for (const id of staleOkIds(toasts)) dismiss(id);
}

/** What could be taken back no longer can (the version was approved): no toast offers it. */
export function dismissUndo() {
	for (const t of toasts.filter((x) => x.undo)) dismiss(t.id);
}

/** Take every toast down: the next lead opens with a clean page (the last one's "Saved" is not
 *  about this one). A toast kept on purpose (a call-back reminder) stays. */
export function clearToasts() {
	for (const t of [...toasts]) if (!t.keep) dismiss(t.id);
}

export function dismiss(id: number) {
	start(id, 0);
	const i = toasts.findIndex((t) => t.id === id);
	if (i >= 0) toasts.splice(i, 1);
}
