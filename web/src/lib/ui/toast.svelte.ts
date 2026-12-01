/**
 * Short confirmations ("Saved", "Invitation sent") shown in one polite live region, so every
 * save gives visible and audible feedback without moving focus. The same message shown again
 * while it is still up does not stack: it keeps one toast, counts it ("Saved (×2)") and keeps
 * it for a few seconds more.
 */
import { findRepeat, type ToastLike } from './toast-rules';

export interface Toast extends ToastLike {
	tone: 'ok' | 'error';
}

let next = 1;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export const toasts = $state<Toast[]>([]);

function expire(id: number, ms: number) {
	clearTimeout(timers.get(id));
	timers.set(
		id,
		setTimeout(() => {
			timers.delete(id);
			const i = toasts.findIndex((t) => t.id === id);
			if (i >= 0) toasts.splice(i, 1);
		}, ms)
	);
}

/** Show a message for a few seconds. */
export function toast(text: string, tone: Toast['tone'] = 'ok', ms = 3500) {
	const again = findRepeat(toasts, text, tone);
	let id: number;
	if (again >= 0) {
		id = toasts[again].id;
		toasts[again].count = (toasts[again].count ?? 1) + 1;
	} else {
		id = next++;
		toasts.push({ id, text, tone });
	}
	// An action often removes the very button that was clicked (a row, a dialog): if focus fell
	// back to the page body, put it on the main content so keyboard users keep their place.
	setTimeout(() => {
		if (document.activeElement === document.body) document.getElementById('main')?.focus();
	}, 400);
	expire(id, ms);
}
