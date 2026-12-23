/** The reminder card of leads that need the client's email (owner's decisions, 23 Dec 2026): its
 *  words, where it shows, and how it stays folded. Pure, so it runs in the unit tests;
 *  `NeedsEmailCard.svelte` draws it. */

export interface NeedsEmailItem {
	id: string;
	name: string;
	company_name: string | null;
	status: string;
	status_label: string;
}

export interface NeedsEmail {
	total: number;
	people: NeedsEmailItem[];
}

/** "1 lead needs an email", "3 leads need an email". */
export function headline(total: number): string {
	return total === 1 ? '1 lead needs an email' : `${total} leads need an email`;
}

/** The folded card's words: "3 need an email". */
export function pillText(total: number): string {
	return total === 1 ? '1 needs an email' : `${total} need an email`;
}

/** "Showing 20 of 44" under a capped list; nothing when all are shown. */
export function moreText(shown: number, total: number): string {
	return total > shown ? `Showing ${shown} of ${total}. The People list's "Needs email" filter has them all.` : '';
}

/** The card shows on the sales pages only. */
export function onSalesPage(path: string): boolean {
	return path === '/sales' || path.startsWith('/sales/');
}

/** How the card stands: `card` (one line, the default), `open` (the list), `folded` (a small pill). */
export type Mode = 'card' | 'open' | 'folded';

const KEY = 'xp.needs-email';

/** The stored choice of `day`: a choice made on another day is forgotten (folded today, the card
 *  is back tomorrow). */
export function modeFor(stored: string | null, day: string): Mode {
	if (!stored) return 'card';
	try {
		const v = JSON.parse(stored) as { day?: unknown; mode?: unknown };
		if (v.day !== day) return 'card';
		return v.mode === 'open' || v.mode === 'folded' ? v.mode : 'card';
	} catch {
		return 'card';
	}
}

/** The value kept in the session for `mode` on `day`. */
export function stored(mode: Mode, day: string): string {
	return JSON.stringify({ day, mode });
}

/** Read the session's choice (none in a private window or when storage is blocked). */
export function readMode(day: string): Mode {
	try {
		return modeFor(sessionStorage.getItem(KEY), day);
	} catch {
		return 'card';
	}
}

/** Keep the choice for this session and day. */
export function keepMode(mode: Mode, day: string): void {
	try {
		sessionStorage.setItem(KEY, stored(mode, day));
	} catch {
		// Storage blocked: the card simply starts as a card next time.
	}
}

/** The list after one lead left it (an email added, or "won't share"). */
export function without(list: NeedsEmail, id: string): NeedsEmail {
	const people = list.people.filter((p) => p.id !== id);
	return { people, total: Math.max(0, list.total - (list.people.length - people.length)) };
}
