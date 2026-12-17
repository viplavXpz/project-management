/**
 * The menu's counts (spec Part 1, the sidebar table; `GET /api/me/nav-counts`): read once when
 * the page loads and again after the live hints that can change one, a burst of hints read once.
 * In a role preview only the first read (R15: every preview read writes an audit row). A failed
 * read shows no count rather than a wrong one. The unread notices are the bell's own.
 */
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import { onLive } from '$lib/live/connection.svelte';
import type { Topic } from '$lib/live/topics';
import type { CountKey } from './items';

export type NavCounts = components['schemas']['NavCounts'];

/** The hints after which a count may have changed: My work, the sales board, Today, the Inbox,
 *  the notices, and Home's things (plans, reviews, versions, comments: R15). */
export const COUNT_HINTS: readonly Topic[] = ['work', 'sales_board', 'sales_today', 'sales_inbox', 'notices', 'planning', 'review', 'versions', 'comments'];

/** Hints this close together are one burst: one read. */
export const BURST_MS = 400;

export interface CountsDeps {
	/** The counts, or null when the server said no. May throw (offline). */
	read: () => Promise<NavCounts | null>;
	/** Subscribe to live hints; returns the way to stop. */
	listen: (topics: readonly Topic[], fn: () => void) => () => void;
}

export class Counts {
	value = $state<NavCounts>({});
	#deps: CountsDeps;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#asked = 0;
	/** A preview has read once on this page load (R15): it never reads again until the next load. */
	#previewRead = false;

	constructor(deps: CountsDeps) {
		this.#deps = deps;
	}

	/** Read now. An older answer never replaces a newer one. */
	async refresh() {
		const asked = ++this.#asked;
		let next: NavCounts | null = null;
		try {
			next = await this.#deps.read();
		} catch {
			next = null;
		}
		if (asked === this.#asked) this.value = next ?? {};
	}

	/**
	 * The page loaded: read, then follow the hints. Returns the way to stop. A preview reads once
	 * per page load and never again, not on a hint and not when the sidebar comes back after the
	 * review room's top bar (R15: each read in a preview writes an audit row).
	 */
	start({ preview }: { preview: boolean }): () => void {
		if (preview) {
			if (!this.#previewRead) {
				this.#previewRead = true;
				void this.refresh();
			}
			return () => {};
		}
		void this.refresh();
		const off = this.#deps.listen(COUNT_HINTS, () => this.soon());
		return () => {
			off();
			if (this.#timer) clearTimeout(this.#timer);
			this.#timer = null;
		};
	}

	/** Read again shortly: a hint, or the page reloaded its own data (a burst is read once). */
	soon() {
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = setTimeout(() => {
			this.#timer = null;
			void this.refresh();
		}, BURST_MS);
	}
}

/** The chip a count draws (numbers only) and the words it adds to the item's name. */
export interface CountView {
	chip: string;
	words: string;
	/** The Inbox: waiting for the person's reply (drawn with the "your move" mark). */
	accent: boolean;
}

function number(n: number | null | undefined, word: string, accent = false): CountView | null {
	if (!n || n <= 0) return null;
	return { chip: n > 99 ? '99+' : String(n), words: `${n} ${word}`, accent };
}

/** What an item with this count shows; null for no count (zero, unknown, or none). `problems`:
 *  the Admin's system problems (Health: "Health, 1 problem", as the foot's Settings). */
export function countView(key: CountKey | undefined, c: NavCounts, problems = 0): CountView | null {
	switch (key) {
		case 'problems':
			return number(problems, problems === 1 ? 'problem' : 'problems');
		case 'home':
			return number(c.home, 'need you');
		case 'my_work':
			return number(c.my_work, 'open');
		case 'inbox':
			return number(c.inbox, 'waiting', true);
		case 'parked':
			return number(c.parked, 'waiting');
		// Ruling 9: Today's "called of target" is progress, not something waiting: it is on the Today
		// page, never in the menu. The menu shows a plain number only when follow-ups are due
		// (`today.due`, if the server gives it: asked of Lane LA; absent, nothing shows).
		case 'today': {
			const due = (c.today as { due?: number | null } | null | undefined)?.due;
			// D9 (owner, 16 Dec): the chip says "due" itself ("1 due"), so it never reads as the
			// page's "14 leads ready".
			const v = number(due, 'due');
			return v ? { ...v, chip: `${v.chip} due` } : null;
		}
		default:
			return null;
	}
}

/**
 * What the phone's More button says about the counts that live inside More (the items not on the
 * bar, and Settings' problems): a dot, and the words for its name, each count after its item's
 * label ("More, Parked 2 waiting, Settings 1 problem"). Null when nothing inside has a count.
 */
export function moreMark(items: { label: string; count?: CountKey }[], c: NavCounts, problems = 0): { words: string; accent: boolean } | null {
	const parts: string[] = [];
	let accent = false;
	for (const item of items) {
		const view = countView(item.count, c, problems);
		if (!view) continue;
		parts.push(`${item.label} ${view.words}`);
		accent ||= view.accent;
	}
	return parts.length ? { words: parts.join(', '), accent } : null;
}

/** An item's accessible name: "{label}, {words}" (R23), or the label. */
export function countLabel(label: string, view: CountView | null): string {
	return view ? `${label}, ${view.words}` : label;
}

/** The counts of this tab. */
export const counts = new Counts({
	read: async () => {
		const res = await api(fetch, '/api/me/nav-counts');
		return res.ok ? ((await res.json()) as NavCounts) : null;
	},
	listen: (topics, fn) => onLive([...topics], () => fn())
});
