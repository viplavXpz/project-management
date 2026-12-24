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

/** The stored choice on `day` and page `path`. The card "comes back on the next page or day"
 *  (plan, 23 Dec): the list ("Show") and a fold hold on the page they were made on only, and any
 *  choice made on another day is forgotten. The open list held across pages stood over the lead
 *  page's own work (UI review, 23 Dec), so the next page shows the one line again. */
export function modeFor(stored: string | null, day: string, path: string, start: Mode = 'card'): Mode {
	if (!stored) return start;
	try {
		const v = JSON.parse(stored) as { day?: unknown; mode?: unknown; path?: unknown };
		if (v.day !== day || v.path !== path) return start;
		return v.mode === 'open' || v.mode === 'folded' || v.mode === 'card' ? v.mode : start;
	} catch {
		return start;
	}
}

/** How the card starts where nothing was chosen: on a phone the small pill (UI audit, 23 Dec: the
 *  one-line card lay over a row and its Call button all the time), elsewhere the one line. */
export function startMode(phone: boolean): Mode {
	return phone ? 'folded' : 'card';
}

/** The value kept in the session for `mode` on `day` and page `path`. */
export function stored(mode: Mode, day: string, path: string): string {
	return JSON.stringify({ day, mode, path });
}

/** Read the session's choice (none in a private window or when storage is blocked). */
export function readMode(day: string, path: string, start: Mode = 'card'): Mode {
	try {
		return modeFor(sessionStorage.getItem(KEY), day, path, start);
	} catch {
		return start;
	}
}

/** Keep the choice for this session, day and page. */
export function keepMode(mode: Mode, day: string, path: string): void {
	try {
		sessionStorage.setItem(KEY, stored(mode, day, path));
	} catch {
		// Storage blocked: the card simply starts as a card next time.
	}
}

/** The rep's zone arrived and moved the day (a browser in another zone than the rep's, test
 *  coverage round 2 no. 19): a choice kept under the browser's day `from` on page `path` was
 *  made this very moment, so it is kept under the rep's day `to`. A day that changes with the
 *  clock does not come here: it forgets the choice, as it should. */
export function carryMode(from: string, to: string, path: string): void {
	try {
		const raw = sessionStorage.getItem(KEY);
		if (!raw || from === to) return;
		const v = JSON.parse(raw) as { day?: unknown; mode?: unknown; path?: unknown };
		if (v.day !== from || v.path !== path) return;
		if (v.mode === 'open' || v.mode === 'folded' || v.mode === 'card') sessionStorage.setItem(KEY, stored(v.mode, to, path));
	} catch {
		// Storage blocked or a value of another shape: the card starts afresh.
	}
}

/** Where the focus goes once lead `id` left the list: the next lead's email box, else the one
 *  before, else none (the card's heading, or nothing once the card is gone). */
export function nextFocus(list: NeedsEmail, id: string): string | null {
	const i = list.people.findIndex((p) => p.id === id);
	if (i < 0) return null;
	return list.people[i + 1]?.id ?? list.people[i - 1]?.id ?? null;
}

/** The list after one lead left it (an email added, or "won't share"). */
export function without(list: NeedsEmail, id: string): NeedsEmail {
	const people = list.people.filter((p) => p.id !== id);
	return { people, total: Math.max(0, list.total - (list.people.length - people.length)) };
}

/** The list with a lead put back at `index` (its "won't share" was undone); as it was when the
 *  lead is listed already. */
export function putBack(list: NeedsEmail, item: NeedsEmailItem, index: number): NeedsEmail {
	if (list.people.some((p) => p.id === item.id)) return list;
	const people = [...list.people];
	people.splice(Math.max(0, Math.min(index, people.length)), 0, item);
	return { people, total: list.total + 1 };
}
