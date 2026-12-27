/**
 * Find (redesign spec Part 3; Task F1): the rules of the jump box, pure so the unit tests run
 * them; `Find.svelte` draws it. Typing two letters or more lists, in groups of up to five, the
 * person's own menu items (matched here, in the page) and what `GET /api/find?q=` answers:
 * projects, companies, people in sales and studio people. It jumps; it does not filter.
 *
 * The hook between the shell's Find button and Find itself: the sidebar's Find item and the phone
 * strip's magnifier call `openFind()`; Find listens for `FIND_EVENT` on `window`.
 */
import type { components } from '$lib/api/schema';
import { rowDay } from '$lib/format';
import type { NavGroup, NavItem } from './items';

export const FIND_EVENT = 'xp:find';

export function openFind() {
	window.dispatchEvent(new CustomEvent(FIND_EVENT));
}

export type FindResults = components['schemas']['FindResults'];

/** Nothing found (and what under two letters shows). */
export const NO_RESULTS: FindResults = { projects: [], companies: [], people: [], staff: [] };

/** Two letters or more are asked about (the API answers fewer with nothing). */
export const FIND_MIN = 2;
/** The API refuses more (422). */
export const FIND_MAX = 80;
/** How long typing must pause before the request goes. */
export const FIND_DELAY = 150;
/** Each group holds up to five. */
const PER_GROUP = 5;

const norm = (s: string) => s.trim().toLowerCase();

/** Whether `label` starts with `t`, or a word of it does ("an" is in "Email and calendar" by its
 *  word "and", but not in "Companies"): only these are strong matches (Find review 3, no. 1). */
function strong(label: string, t: string): boolean {
	const words = label.toLowerCase().split(/\s+/).filter(Boolean);
	return words.some((w) => w.startsWith(t));
}

/** The person's own menu items (the main menu, then Settings) whose label, or a word of it,
 *  starts with `q` (a match inside a word is a weak one and is left out); those whose whole label
 *  starts with it first, then menu order; one row per address, five at most. */
export function places(groups: NavGroup[], settings: NavGroup[], q: string): NavItem[] {
	const t = norm(q);
	if (t.length < FIND_MIN) return [];
	const seen = new Set<string>();
	const all = [...groups, ...settings]
		.flatMap((g) => g.items)
		.filter((i) => {
			if (seen.has(i.href)) return false;
			seen.add(i.href);
			return true;
		});
	const starts = all.filter((i) => i.label.toLowerCase().startsWith(t));
	const inside = all.filter((i) => !i.label.toLowerCase().startsWith(t) && strong(i.label, t));
	return [...starts, ...inside].slice(0, PER_GROUP);
}

export type FindKind = 'place' | 'project' | 'sales-company' | 'client-company' | 'person' | 'staff';

/** One row of the list. */
export interface FindRow {
	kind: FindKind;
	/** Unique with `kind` in one list (a page's is its address). */
	id: string;
	/** Its group's heading on screen. */
	group: 'Pages' | 'Settings' | 'Projects' | 'Companies' | 'Leads' | 'Staff';
	name: string;
	/** What it is, after the name ("" for none). */
	detail: string;
	/** An icon name (`navIcon`). */
	icon: string;
	/** A page's own address (places only). */
	href?: string;
}

const join = (...parts: (string | null | undefined)[]) => parts.filter(Boolean).join(' · ');

/** The order of the list: Pages (the main menu's), Projects, Companies, People, Studio people,
 *  then Settings pages last (a day-to-day thing outranks a Settings page: Find review 3, no. 1);
 *  a group with nothing is left out. */
export function flat(result: FindResults, found: NavItem[]): FindRow[] {
	const inSettings = (p: NavItem) => p.href.startsWith('/settings');
	const page = (p: NavItem): FindRow => ({
		kind: 'place',
		// Its address: an item's id is unique only within its menu (People is in both).
		id: p.href,
		group: inSettings(p) ? 'Settings' : 'Pages',
		name: p.label,
		detail: '',
		icon: p.icon,
		href: p.href
	});
	return [
		...found.filter((p) => !inSettings(p)).map(page),
		...result.projects.map((p): FindRow => ({ kind: 'project', id: p.id, group: 'Projects', name: p.name, detail: p.company, icon: 'folder' })),
		...result.companies.map((c): FindRow => ({
			kind: c.kind === 'client' ? 'client-company' : 'sales-company',
			id: c.id,
			group: 'Companies',
			name: c.name,
			detail: c.kind === 'client' ? 'Client' : 'Prospect',
			icon: 'building'
		})),
		// A lead is "Lead" and a colleague "Colleague", so the two are told apart (review 3, no. 5).
		...result.people.map((p): FindRow => ({ kind: 'person', id: p.id, group: 'Leads', name: p.name, detail: join('Lead', p.company, p.status_label), icon: 'users' })),
		...result.staff.map((s): FindRow => ({ kind: 'staff', id: s.id, group: 'Staff', name: s.name, detail: join('Staff', s.role), icon: 'users-group' })),
		...found.filter(inSettings).map(page)
	];
}

/** The projects of an answer that read alike (the same name at the same company), by id: they get
 *  the day each was started, as the Projects list writes it (UI audit 23 Dec, no. 53). */
export function twinProjects(r: FindResults): string[] {
	const key = (p: FindResults['projects'][number]) => `${p.name.trim().toLowerCase()}\u0000${p.company.trim().toLowerCase()}`;
	const seen = new Map<string, number>();
	for (const p of r.projects) seen.set(key(p), (seen.get(key(p)) ?? 0) + 1);
	return r.projects.filter((p) => (seen.get(key(p)) ?? 0) > 1).map((p) => p.id);
}

/** The answer with those projects named as the Projects list names them: "Alpha (started Mon 23 Nov)".
 *  `started`: each one's first day, by id (one it lacks keeps its name). */
export function withStarted(r: FindResults, started: Record<string, string>, today?: string): FindResults {
	return { ...r, projects: r.projects.map((p) => (started[p.id] ? { ...p, name: `${p.name.trim()} (started ${rowDay(started[p.id], today)})` } : p)) };
}

/** Where a row opens. A company, prospect or client, opens on its own page; a studio person
 *  on their page in Settings > People (both for exactly the people the API gives them to). */
export function hrefOf(row: FindRow): string {
	const id = encodeURIComponent(row.id);
	switch (row.kind) {
		case 'place':
			return row.href ?? '/';
		case 'project':
			return `/projects/${id}`;
		case 'sales-company':
		case 'client-company':
			// One company page for both (a prospect and a client are the same record).
			return `/companies/${id}`;
		case 'person':
			return `/sales/people/${id}`;
		case 'staff':
			return `/settings/people/${id}/data`;
	}
}

/** The row Enter opens before the arrows move: the first whose name, or a word of it, starts
 *  with what was typed ("ani" opens Anita Rao, not the page Companies); else the first. -1 for none. */
export function bestRow(rows: FindRow[], q: string): number {
	if (rows.length === 0) return -1;
	const t = norm(q);
	const starts = (name: string) => {
		const words = name.toLowerCase().split(/\s+/).filter(Boolean);
		return words.some((_, n) => words.slice(n).join(' ').startsWith(t));
	};
	const i = rows.findIndex((r) => starts(r.name));
	return i === -1 ? 0 : i;
}

/** What the live region says once an answer is in. */
export function countWords(n: number): string {
	return n === 0 ? 'No results' : n === 1 ? '1 result' : `${n} results`;
}

/** The parts of a key event read here. */
export interface FindKeyEvent {
	key: string;
	/** The physical key: `KeyK` on a keyboard whose K types another letter (Cyrillic, Greek…). */
	code?: string;
	ctrlKey: boolean;
	metaKey: boolean;
	altKey: boolean;
	shiftKey: boolean;
	target: EventTarget | { tagName: string; isContentEditable: boolean } | null;
}

/** Whether the caret is in a text field (A11Y-6: Ctrl K is then the field's). */
function typing(el: FindKeyEvent['target']): boolean {
	if (!el || typeof el !== 'object' || !('tagName' in el)) return false;
	const e = el as { tagName: string; isContentEditable: boolean };
	return e.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(e.tagName);
}

/** Ctrl K (Cmd K on a Mac) opens Find, never while the caret is in a text field. */
export function findKey(e: FindKeyEvent): boolean {
	return (e.key.toLowerCase() === 'k' || e.code === 'KeyK') && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && !typing(e.target);
}

/** An answer for what was typed: `idle` under two letters (nothing asked), `done`, or `failed`. */
export interface FindAnswer {
	q: string;
	state: 'idle' | 'done' | 'failed';
	results: FindResults;
}

/**
 * Asks `ask(q)` once typing has paused for `delay` ms, and hands each answer to `onanswer`, but
 * only the answer to what was typed last: an older answer never replaces a newer one, whether it
 * comes before or after it. Under two letters it answers at once, with nothing, and asks nothing.
 */
export function finder(ask: (q: string) => Promise<FindResults>, onanswer: (a: FindAnswer) => void, delay = FIND_DELAY) {
	let latest = 0;
	let timer: ReturnType<typeof setTimeout> | undefined;
	return {
		type(text: string) {
			const mine = ++latest;
			clearTimeout(timer);
			const q = text.trim();
			if (q.length < FIND_MIN) {
				onanswer({ q, state: 'idle', results: NO_RESULTS });
				return;
			}
			timer = setTimeout(() => {
				ask(q).then(
					(results) => {
						if (mine === latest) onanswer({ q, state: 'done', results });
					},
					() => {
						if (mine === latest) onanswer({ q, state: 'failed', results: NO_RESULTS });
					}
				);
			}, delay);
		},
		stop() {
			latest++;
			clearTimeout(timer);
		}
	};
}
