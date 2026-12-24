/**
 * The setup checklist (UI redesign spec Part 3, "Setup checklist"; Task F2): what the sidebar's
 * block says, when it is drawn (R43) and where it leads, each item's title and line, the Setup
 * page's links, who has that page (ruling R24), the
 * person's "hide it" mark, and when the block reads `GET /api/setup` again. Pure, so the unit
 * tests read it; `store.svelte.ts` holds this tab's answer.
 */
import type { components } from '$lib/api/schema';
import type { Me } from '$lib/nav';
import { LEVEL_WORD, messageFor, settingNames, withoutNames, WHO, type Level } from '$lib/admin/server-help';

export type SetupItem = Omit<components['schemas']['SetupItem'], 'href'> & { href: string | null };

/** The Setup page (Settings > System > Setup). */
export const SETUP_PAGE = '/settings/setup';
/** Where the person's "Hide from the sidebar" is kept. */
export const HIDDEN_KEY = 'xp.setup.hidden';

/** The API leaves `href` out or null when there is no page: null either way (Task A3). */
export function normalize(item: components['schemas']['SetupItem']): SetupItem {
	return { ...item, href: item.href ?? null };
}

/** What the person can fix themselves: the server's items are not theirs, so they are not counted
 *  (ruling 12). They stand in their own group below. */
export const fixable = (items: SetupItem[]): SetupItem[] => items.filter((i) => !i.owner_only);

export function progress(items: SetupItem[]): { done: number; total: number } {
	const mine = fixable(items);
	return { done: mine.filter((i) => i.done).length, total: mine.length };
}

/** R24: the Setup page is for holders of `sales.settings`, `users.manage` or `settings.manage`
 *  (the studio's people; a client's checklist is Not found). */
export function mayOpenSetup(me: Me): boolean {
	if (me.side !== 'studio') return false;
	const studio = me.studio_caps;
	return (me.sales_caps ?? []).includes('sales.settings') || studio.includes('users.manage') || studio.includes('settings.manage');
}

/**
 * Each item's title by its state (controller's words): while it is open, what to do; once done,
 * what is now true. The ids and their facts are the API's (Task A3); an id not here keeps the
 * API's label.
 */
export const TITLES: Record<string, { todo: string; done: string }> = {
	google: { todo: 'Connect your Google account', done: 'Your Google account is connected' },
	calling_reps: { todo: 'Give each rep a calling number', done: 'Every rep has a calling number' },
	calling_server: { todo: 'Connect the calling service', done: 'The calling service is connected' },
	whatsapp_real: { todo: 'Switch WhatsApp from test mode to real messages', done: 'WhatsApp sends real messages' },
	email_notices: { todo: 'Turn on email notices', done: 'Email notices are on' },
	apollo: { todo: 'Connect Apollo', done: 'Apollo is connected' },
	ai_helper: { todo: 'Give the AI helper its key', done: 'The AI helper is ready' },
	invite_team: { todo: 'Invite your team', done: 'Your team is invited' }
};

export function title(item: SetupItem): string {
	const t = TITLES[item.id];
	return t ? (item.done ? t.done : t.todo) : item.label;
}

/** What stops working while an item is open, how serious that is, and what to ask the server's owner
 *  (Setup page, ruling 12). `who` is who can fix it. Never a setting's name: those are only in the
 *  message to copy, taken from the API's own sentence (`settingNames`). */
export const INFO: Record<string, { level: Level; effect: string; who: keyof typeof WHO; ask?: string }> = {
	google: { level: 'soon', effect: 'Your mail and meetings with each lead will not show on the lead.', who: 'you' },
	calling_reps: { level: 'soon', effect: 'Reps cannot make calls from the portal until each has a calling number.', who: 'you' },
	calling_server: { level: 'soon', effect: 'Nobody can make or receive calls from the portal.', who: 'server', ask: 'Finish the calling settings on the server.' },
	whatsapp_real: {
		level: 'soon',
		effect: 'WhatsApp messages are not really being sent: the portal is in test mode, so nobody receives them.',
		who: 'server',
		ask: 'Switch WhatsApp from test mode to the real provider.'
	},
	email_notices: {
		level: 'now',
		effect: 'Email notices reach nobody. People only see them inside the portal.',
		who: 'server',
		ask: 'Switch email notices on and connect the real email provider.'
	},
	apollo: { level: 'fyi', effect: 'Lists cannot be filled from Apollo.', who: 'server', ask: 'Add the Apollo key.' },
	ai_helper: { level: 'fyi', effect: 'The AI helper cannot answer anyone.', who: 'server', ask: "Add the AI helper's key." },
	invite_team: { level: 'fyi', effect: 'You are the only person in the studio so far.', who: 'you' }
};

/** How serious an open item is. */
export const levelOf = (item: SetupItem): Level => INFO[item.id]?.level ?? 'soon';
export const levelWord = (item: SetupItem): string => LEVEL_WORD[levelOf(item)];

/** What stops working: our own words for an item the server's owner fixes (the API's sentence
 *  carries setting names), the API's sentence otherwise. */
export function effectOf(item: SetupItem): string {
	return INFO[item.id]?.effect ?? withoutNames(item.detail);
}

/** Who can fix it, in words. A person who is not the Admin is told to ask the owner. */
export function whoOf(item: SetupItem, admin: boolean): string {
	const who = INFO[item.id]?.who ?? (item.owner_only ? 'server' : 'you');
	if (who === 'server') return admin ? WHO.server : WHO.owner;
	return WHO.you;
}

/** The title an open server item has for someone who is not the Admin: they ask, they do not do. */
export function titleFor(item: SetupItem, admin: boolean): string {
	if (!item.owner_only || item.done || admin) return title(item);
	if (item.id === 'apollo') return 'Ask the owner to connect Apollo (needed to fill lists)';
	return `Ask the owner: ${title(item).replace(/^./, (c) => c.toLowerCase())}`;
}

/** The message to copy for the person who runs the server (an Admin) or for the owner (anyone else).
 *  It may name the settings, taken from the API's own sentence. */
export function copyFor(item: SetupItem, admin: boolean, from?: string): string {
	const info = INFO[item.id];
	const msg = messageFor({
		what: info?.effect ?? withoutNames(item.detail),
		ask: info?.ask ?? title(item),
		names: settingNames(item.detail),
		from
	});
	return admin ? msg : msg.replace('A change is needed on the Xperienz server.', 'The Xperienz server needs a change that only you can ask for.');
}

/** The groups the Setup page draws: what the person can do now, what is the server's (the owner's
 *  for a sales lead), what is done of the person's own, and what is done on the server. `done` is the
 *  set the page's "1 of 3 done" counts (`progress`), so "Done (n)" never disagrees with it (UI audit
 *  24 Dec, no. 16); the server's done items are told apart, as its open ones are. */
export function groupItems(items: SetupItem[]): { you: SetupItem[]; server: SetupItem[]; done: SetupItem[]; serverDone: SetupItem[] } {
	return {
		you: items.filter((i) => !i.done && !i.owner_only),
		server: items.filter((i) => !i.done && i.owner_only),
		done: items.filter((i) => i.done && !i.owner_only),
		serverDone: items.filter((i) => i.done && i.owner_only)
	};
}

/** The fold's words: "Done (1)", and the server's done items beside it ("Done (1), and 2 on the server"). */
export function doneLabel(done: number, serverDone: number): string {
	if (serverDone === 0) return `Done (${done})`;
	return done === 0 ? `Done on the server (${serverDone})` : `Done (${done}), and ${serverDone} on the server`;
}

/** Done items whose detail adds a fact to the title ("14 people are active in the studio.",
 *  "4 of 4 reps are set up"); the others' done detail only says the title again. */
const DONE_FACT = new Set(['calling_reps', 'invite_team']);

/** The line under the title: what is missing and why while open; once done, only a fact the title
 *  does not give (else nothing). */
export function shownDetail(item: SetupItem): string | null {
	if (!item.done) return item.detail;
	return DONE_FACT.has(item.id) ? item.detail : null;
}

/** Whether the person may open a settings address (its path is in their own Settings menu,
 *  `settingsPlace` in `$lib/shell/items`). */
export type Reachable = (href: string) => boolean;

/** The item's page, when the person may open it (I1: a custom role may hold the item's right but
 *  not the page's, which would be Not found). */
export function placeOf(item: SetupItem, reachable: Reachable): string | null {
	if (item.owner_only || !item.href || !reachable(item.href)) return null;
	return item.href;
}

/** An open item the person can fix themselves. */
export function actionable(item: SetupItem, reachable: Reachable): boolean {
	return !item.done && placeOf(item, reachable) !== null;
}

/** Who looks at the block. */
export interface Viewer {
	/** Has the Setup page (R24). */
	page: boolean;
	/** Holds `settings.manage` (an Admin, who sees the server's items as theirs to chase: R43). */
	admin: boolean;
	reachable: Reachable;
}

/**
 * Whether the block is drawn (R43): not hidden (the mark counts only for someone with the Setup
 * page, where they can show it again), and something open: for an Admin any open item, server
 * items included; for anyone else an open item they can fix themselves. When only the server's
 * items are left it goes away; the Setup page still lists everything.
 */
export function visible(items: SetupItem[], hidden: boolean, viewer: Viewer): boolean {
	if (hidden && viewer.page) return false;
	const open = items.filter((i) => !i.done);
	if (open.length === 0) return false;
	return viewer.admin || open.some((i) => actionable(i, viewer.reachable));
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
 * The block, or null when it is not drawn (`visible`). With the Setup page: "Setup: 1 of 3"
 * (what the person can fix, `progress`: the page says the same count), opening it. Without it (a rep, whose only item is
 * Google): the first open item they can fix, by its title ("Connect your Google account"),
 * opening its page.
 */
export function block(items: SetupItem[], hidden: boolean, viewer: Viewer): Block | null {
	if (!visible(items, hidden, viewer)) return null;
	if (viewer.page) {
		const { done, total } = progress(items);
		// Only the server's items are left: the count of what the person can fix is complete, so say what waits.
		if (total === 0 || done === total) {
			const waiting = items.filter((i) => !i.done).length;
			return { text: `Setup: ${waiting} left for your server person`, href: SETUP_PAGE, icon: 'list-check', progress: null };
		}
		return { text: `Setup: ${done} of ${total}`, href: SETUP_PAGE, icon: 'list-check', progress: done / total };
	}
	const next = items.find((i) => actionable(i, viewer.reachable));
	if (!next?.href) return null;
	return { text: title(next), href: next.href, icon: ITEM_ICON[next.id] ?? 'list-check', progress: null };
}

/** The settings pages an item is fixed in, by the name the Settings menu gives them. */
const PLACE: Record<string, string> = {
	'/settings/email': 'Email and calendar',
	'/settings/sales/calling': 'Calling',
	'/settings/people': 'Staff'
};

/** The item's link on the Setup page, named for the place ("Open Calling"); null when only the
 *  server's owner can fix it, there is no page, or the person may not open it. */
export function linkName(item: SetupItem, reachable: Reachable): string | null {
	const href = placeOf(item, reachable);
	if (!href) return null;
	const place = PLACE[href.split(/[?#]/)[0]];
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
 *  not the next person's. `null`: a preview, where the mark is ignored (M3, R43). */
export function hiddenFor(raw: string | null, person: string | null): boolean {
	return person !== null && hiders(raw).includes(person);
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
