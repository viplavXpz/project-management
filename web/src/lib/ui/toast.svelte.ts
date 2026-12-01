/**
 * Short confirmations ("Saved", "Invitation sent") shown in one polite live region, so every
 * save gives visible and audible feedback without moving focus.
 */

export interface Toast {
	id: number;
	text: string;
	/** `warning`: something to look at, not a failure (the change was saved). */
	tone: 'ok' | 'error' | 'warning';
	/** Stays until the person dismisses it (`ms` of 0). */
	sticky: boolean;
}

let next = 1;

export const toasts = $state<Toast[]>([]);

/** Show a message for a few seconds, or until dismissed when `ms` is 0. */
export function toast(text: string, tone: Toast['tone'] = 'ok', ms = 3500) {
	const id = next++;
	toasts.push({ id, text, tone, sticky: ms === 0 });
	// An action often removes the very button that was clicked (a row, a dialog): if focus fell
	// back to the page body, put it on the main content so keyboard users keep their place.
	setTimeout(() => {
		if (document.activeElement === document.body) document.getElementById('main')?.focus();
	}, 400);
	if (ms > 0) setTimeout(() => dismiss(id), ms);
}

export function dismiss(id: number) {
	const i = toasts.findIndex((t) => t.id === id);
	if (i >= 0) toasts.splice(i, 1);
}
