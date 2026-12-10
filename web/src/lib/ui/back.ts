/**
 * The back link of a detail page: where it goes, and what it says.
 *
 * Back goes to the page the person came from when that page is one of ours, and to the page's
 * parent otherwise (opened in a new tab, from an email or a notification link, after sign-in).
 * It never leaves the app and never lands on a blank page. Pure, so it is easy to test; the
 * previous page is tracked by `back-history.svelte.ts`.
 */

export interface BackParent {
	/** The place's name, as in "Back to People". */
	label: string;
	href: string;
}

export interface BackLink {
	/** Where the link points (a real `href`, so it works without JavaScript and in a new tab). */
	href: string;
	label: string;
	/** True when the click should step back in history rather than follow `href` as a new entry. */
	viaHistory: boolean;
}

/** Paths that are not a place to go back to: the sign-in pages, the API, the public pages. */
const NOT_A_PLACE = /^\/(sign-in|api|unsubscribe)(\/|$)/;

function inApp(url: string | null, origin: string): URL | null {
	if (!url) return null;
	let u: URL;
	try {
		u = new URL(url);
	} catch {
		return null;
	}
	if (u.origin !== origin || NOT_A_PLACE.test(u.pathname)) return null;
	return u;
}

const pathOf = (href: string) => href.split(/[?#]/)[0];

export function backLink(input: {
	parent: BackParent;
	/** The URL of the previous page in this tab, when the app saw one. */
	previous: string | null;
	current: string;
	origin: string;
}): BackLink {
	const { parent, current, origin } = input;
	const previous = inApp(input.previous, origin);
	const now = inApp(current, origin);
	const sameAsHere = previous && now && previous.pathname + previous.search === now.pathname + now.search;
	const named = parent.label.trim() ? `Back to ${parent.label.trim()}` : 'Back';
	if (!previous || sameAsHere) return { href: parent.href, label: named, viaHistory: false };
	const href = previous.pathname + previous.search + previous.hash;
	// It is the parent itself (perhaps with a filter on it): say its name. Another page: just "Back".
	return { href, label: previous.pathname === pathOf(parent.href) ? named : 'Back', viaHistory: true };
}
