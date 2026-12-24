/**
 * Where the focus goes back to when a dialog closes and the control that opened it is gone: the
 * page drew that row again while the dialog was open (a list that refreshed after an assignment),
 * so the old button is no longer in the page and the focus fell to <body> (UI audit 24 Dec, no. 30).
 *
 * `spotOf` notes how to find the opener again: its id, its test id and name, and its place in its
 * list. `findSpot` looks for the same control in the page as it is now: by id, then the same kind
 * of control with the same name (and test id), then the first control of the row at the same place
 * in the same list (the row that took its place, when the opener's own row is gone).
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
	const rows = list ? [...list.querySelectorAll(':scope > li, :scope > tr, :scope > [role="row"], :scope > tbody > tr')] : [];
	return {
		id: el.id,
		tag: el.tagName.toLowerCase(),
		testid: el.getAttribute('data-testid'),
		name: nameOf(el),
		list: list ? { el: list, key: listKey(list) } : null,
		index: row ? rows.indexOf(row) : -1
	};
}

/** The opener as the page is now; never inside `closing` (the dialog that is closing). */
export function findSpot(spot: Spot | null, closing: Element | null = null, doc: Document = document): HTMLElement | null {
	if (!spot) return null;
	const ok = (e: Element | null | undefined): e is HTMLElement => usable(e) && !closing?.contains(e);
	if (spot.id) {
		const same = doc.getElementById(spot.id);
		if (ok(same)) return same;
	}
	if (spot.name) {
		const selector = spot.testid ? `${spot.tag}[data-testid="${CSS.escape(spot.testid)}"]` : spot.tag;
		const same = [...doc.querySelectorAll(selector)].find((e) => nameOf(e) === spot.name && ok(e));
		if (same) return same as HTMLElement;
	}
	if (spot.list && spot.index >= 0) {
		const list = spot.list.el.isConnected ? spot.list.el : spot.list.key ? doc.querySelector(spot.list.key) : null;
		if (list) {
			const rows = [...list.querySelectorAll(':scope > li, :scope > tr, :scope > [role="row"], :scope > tbody > tr')];
			const row = rows[Math.min(spot.index, rows.length - 1)];
			const first = row ? [...row.querySelectorAll(FOCUSABLE)].find((e) => ok(e)) : null;
			if (first) return first as HTMLElement;
		}
	}
	return null;
}
