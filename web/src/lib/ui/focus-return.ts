/**
 * Where the focus goes back to when a dialog closes and the control that opened it is gone: the
 * page drew that row again while the dialog was open (a list that refreshed after an assignment),
 * so the old button is no longer in the page and the focus fell to <body> (UI audit 24 Dec, no. 30).
 *
 * `spotOf` notes how to find the opener again: its id, its test id and name, and its place in its
 * list. `findSpot` looks for the same control in the page as it is now: by id; then, in its list,
 * the same kind of control with the same name (and test id) in the row at its place, else nearest
 * to it, else the first control of the row that took its place; with no list (or the list gone),
 * the same control by name anywhere in the page.
 */

export interface Spot {
	id: string;
	tag: string;
	testid: string | null;
	name: string;
	/** The list the opener's row was in, found again by its own id, test id or name. */
	list: { el: Element; key: string | null } | null;
	/** The row's place in that list. */
	index: number;
}

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
const LIST = 'ul, ol, [role="list"], [role="grid"], table';
const ROWS = ':scope > li, :scope > tr, :scope > [role="row"], :scope > tbody > tr';

/** The name a person would use for it: its label, else its text. */
export function nameOf(el: Element): string {
	return (el.getAttribute('aria-label') ?? el.textContent ?? '').replace(/\s+/g, ' ').trim();
}

function listKey(list: Element): string | null {
	if (list.id) return `#${CSS.escape(list.id)}`;
	const testid = list.getAttribute('data-testid');
	if (testid) return `[data-testid="${CSS.escape(testid)}"]`;
	const label = list.getAttribute('aria-label');
	return label ? `[aria-label="${CSS.escape(label)}"]` : null;
}

/** Whether it can take the focus now: in the page and drawn. */
export function usable(el: Element | null | undefined): el is HTMLElement {
	if (!el || !el.isConnected || !(el instanceof HTMLElement)) return false;
	return el.getClientRects().length > 0;
}

export function spotOf(el: Element | null | undefined): Spot | null {
	if (!el || !(el instanceof HTMLElement) || el === el.ownerDocument.body) return null;
	const row = el.closest('li, tr, [role="row"]');
	const list = row?.parentElement?.closest(LIST) ?? null;
	const rows = list ? [...list.querySelectorAll(ROWS)] : [];
	return {
		id: el.id,
		tag: el.tagName.toLowerCase(),
		testid: el.getAttribute('data-testid'),
		name: nameOf(el),
		list: list ? { el: list, key: listKey(list) } : null,
		index: row ? rows.indexOf(row) : -1
	};
}

/** The opener as the page is now; never inside `closing` (the dialog that is closing).
 *  Round 3 (ux 7, reg 6): when the opener was in a list, its own row is looked at first, so a
 *  button of the same name in another row ("Assign, Lumen Park" three times) never wins; the
 *  whole page is searched by name only when there was no list or the list is gone. */
export function findSpot(spot: Spot | null, closing: Element | null = null, doc: Document = document): HTMLElement | null {
	if (!spot) return null;
	const ok = (e: Element | null | undefined): e is HTMLElement => usable(e) && !closing?.contains(e);
	if (spot.id) {
		const same = doc.getElementById(spot.id);
		if (ok(same)) return same;
	}
	const selector = spot.testid ? `${spot.tag}[data-testid="${CSS.escape(spot.testid)}"]` : spot.tag;
	/** The same kind of control with the same name, under `root`. */
	const named = (root: ParentNode): HTMLElement[] =>
		spot.name ? ([...root.querySelectorAll(selector)].filter((e) => nameOf(e) === spot.name && ok(e)) as HTMLElement[]) : [];
	const list = spot.list ? (spot.list.el.isConnected ? spot.list.el : spot.list.key ? doc.querySelector(spot.list.key) : null) : null;
	if (list && spot.index >= 0) {
		const rows = [...list.querySelectorAll(ROWS)];
		// Its own row, at the same place.
		const own = rows[spot.index] ? named(rows[spot.index])[0] : undefined;
		if (own) return own;
		// The same control elsewhere in the list (its row moved): the one nearest its old place.
		const moved = named(list);
		if (moved.length > 0) {
			const at = (e: Element) => rows.findIndex((r) => r.contains(e));
			return moved.reduce((best, e) => (Math.abs(at(e) - spot.index) < Math.abs(at(best) - spot.index) ? e : best));
		}
		// The row that took its place.
		const row = rows[Math.min(spot.index, rows.length - 1)];
		const first = row ? [...row.querySelectorAll(FOCUSABLE)].find((e) => ok(e)) : null;
		return (first as HTMLElement | undefined) ?? null;
	}
	// No list, or it is gone: the same control anywhere in the page.
	return named(doc)[0] ?? null;
}
