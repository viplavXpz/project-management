/** The reminder of leads that need the client's email (owner's decisions, 23 Dec 2026): its words
 *  and its list. Pure, so it runs in the unit tests; `NeedsEmailCard.svelte` draws it. */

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

/** The pill's words: "3 need an email". */
export function pillText(total: number): string {
	return total === 1 ? '1 needs an email' : `${total} need an email`;
}

/** "Showing 20 of 44" under a capped list; nothing when all are shown. */
export function moreText(shown: number, total: number): string {
	return total > shown ? `Showing ${shown} of ${total}. The People list's "Needs email" filter has them all.` : '';
}

/** The reminder shows on the sales pages only. */
export function onSalesPage(path: string): boolean {
	return path === '/sales' || path.startsWith('/sales/');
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
