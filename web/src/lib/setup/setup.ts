/**
 * The setup checklist (UI redesign spec Part 3, "Setup checklist"; Task F2): what the sidebar's
 * block says and where it leads, the Setup page's links, who has that page (ruling R24), the
 * person's "hide it" mark, and when the block reads `GET /api/setup` again. Pure, so the unit
 * tests read it; `store.svelte.ts` holds this tab's answer.
 */
import type { components } from '$lib/api/schema';
import type { Me } from '$lib/nav';

export type SetupItem = Omit<components['schemas']['SetupItem'], 'href'> & { href: string | null };

/** The Setup page (Settings > System > Setup). */
export const SETUP_PAGE = '/settings/setup';
/** Where the person's "Hide from the sidebar" is kept. */
export const HIDDEN_KEY = 'xp.setup.hidden';
/** An item only the person who runs the server can fix (spec Part 3; "Calls I made" 2). */
export const OWNER_ONLY = 'Only the person who runs the server can change this.';

/** The API leaves `href` out or null when there is no page: null either way (Task A3). */
export function normalize(item: components['schemas']['SetupItem']): SetupItem {
	return { ...item, href: item.href ?? null };
}

export function progress(items: SetupItem[]): { done: number; total: number } {
	return { done: items.filter((i) => i.done).length, total: items.length };
}

/** The block is drawn while something is still open and the person has not hidden it. */
export function visible(items: SetupItem[], hidden: boolean): boolean {
	return !hidden && items.some((i) => !i.done);
}

/** R24: the Setup page is for holders of `sales.settings`, `users.manage` or `settings.manage`
 *  (the studio's people; a client's checklist is Not found). */
export function mayOpenSetup(me: Me): boolean {
	if (me.side !== 'studio') return false;
	const studio = me.studio_caps;
	return (me.sales_caps ?? []).includes('sales.settings') || studio.includes('users.manage') || studio.includes('settings.manage');
}

/** What the sidebar's block shows. */
export interface Block {
	text: string;
	href: string;
	/** A menu icon's name (`navIcon`). */
	icon: string;
	/** The thin line's share done (0 to 1); null for a single thing to do. */
	progress: number | null;
}

/** The icon of an item's own block (a person without the Setup page). */
const ITEM_ICON: Record<string, string> = { google: 'mail', calling_reps: 'phone', invite_team: 'users' };

/**
 * The block, or null when it is not drawn. With the Setup page: "Setup: 1 of 3", opening it.
 * Without it (a rep, whose only item is Google): the first open item they can act on, by its own
 * label ("Connect your Google account"), opening its page. They cannot hide it (there would be
 * no page to show it again from), and an item only the server's owner can fix gives them none.
 */
export function block(items: SetupItem[], hidden: boolean, mayOpenPage: boolean): Block | null {
	if (mayOpenPage) {
		if (!visible(items, hidden)) return null;
		const { done, total } = progress(items);
		return { text: `Setup: ${done} of ${total}`, href: SETUP_PAGE, icon: 'list-check', progress: done / total };
	}
	const next = items.find((i) => !i.done && !i.owner_only && i.href);
	if (!next?.href) return null;
	return { text: next.label, href: next.href, icon: ITEM_ICON[next.id] ?? 'list-check', progress: null };
}

/** The settings pages an item is fixed in, by the name the Settings menu gives them. */
const PLACE: Record<string, string> = {
	'/settings/email': 'Email and calendar',
	'/settings/sales/calling': 'Calling',
	'/settings/people': 'People'
};

/** The item's link on the Setup page, named for the place ("Open Calling"); null when only the
 *  server's owner can fix it, or there is no page. */
export function linkName(item: SetupItem): string | null {
	if (item.owner_only || !item.href) return null;
	const place = PLACE[item.href.split(/[?#]/)[0]];
	return place ? `Open ${place}` : 'Open the page';
}

/** The ids of the people who hid the block on this browser (the stored value; anything it cannot
 *  read is nobody). */
function hiders(raw: string | null): string[] {
	if (!raw) return [];
	try {
		const v: unknown = JSON.parse(raw);
		return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
	} catch {
		return [];
	}
}

/** Whether this person hid the block. Kept per person: on a shared browser one person's choice is
 *  not the next person's, and an Admin's own choice is not the person they preview. */
export function hiddenFor(raw: string | null, person: string): boolean {
	return hiders(raw).includes(person);
}

/** The stored value with this person's mark set or cleared. */
export function withHidden(raw: string | null, person: string, hidden: boolean): string {
	const rest = hiders(raw).filter((p) => p !== person);
	return JSON.stringify(hidden ? [...rest, person] : rest);
}

/**
 * Whether the block reads `/api/setup` again after a move from `from` to `to` (paths). Every item
 * is fixed on a Settings page (Google on Email and calendar, a rep's phone on Calling, an
 * invitation on People), so it reads again once the person leaves one; the Setup page reads its
 * own and hands it over. Coming back from Google is a page load, which reads anyway.
 */
export function rereadAfter(from: string | null, to: string): boolean {
	if (!from || from === to) return false;
	return (from === '/settings' || from.startsWith('/settings/')) && to !== SETUP_PAGE;
}
