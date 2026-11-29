/**
 * Short confirmations ("Saved", "Invitation sent") shown in one polite live region, so every
 * save gives visible and audible feedback without moving focus.
 */

export interface Toast {
	id: number;
	text: string;
	tone: 'ok' | 'error';
}

let next = 1;

export const toasts = $state<Toast[]>([]);

/** Show a message for a few seconds. */
export function toast(text: string, tone: Toast['tone'] = 'ok', ms = 3500) {
	const id = next++;
	toasts.push({ id, text, tone });
	setTimeout(() => {
		const i = toasts.findIndex((t) => t.id === id);
		if (i >= 0) toasts.splice(i, 1);
	}, ms);
}
