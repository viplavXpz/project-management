/**
 * The review page's comment store (D28): the comments of one version as this audience sees them,
 * kept fresh by polling `GET …/comments?since=` every 20 s while the tab is visible and on focus.
 * Plan 7 (D24): a live hint for this project's comments or review polls at once, and while
 * live updates are healthy the timer slows to every 5 minutes (the endpoint stays as the
 * gap-recovery read).
 *
 * Writes go through the page's `mutate()` with `invalidate: false` and then refresh only this
 * store, so the player and the manifests never reload while someone writes (Global
 * Constraints). Slice B's send, approve and record dialogs call `refresh()` the same way.
 */
import { api, sendJson } from '$lib/api/client';
import type { Mutator, MutateResult } from '$lib/ui/mutate.svelte';
import { isLiveHealthy, onLive } from '$lib/live/connection.svelte';
import { createPoller, createReadOrder, mergePage, type Row } from './store-core';
import type {
	AnchorBody,
	Comment,
	CommentsClient,
	CommentsStudio,
	Composer,
	ConflictFlag,
	Dispute
} from './types';

type Answer = CommentsClient | CommentsStudio;

export interface StoreOptions {
	project: string;
	version: string;
	side: 'client' | 'studio';
	fetch: typeof fetch;
	/** The first page, from the page load (`depends('app:comments')`). */
	initial?: Answer | null;
}

export interface NewCommentInput {
	item_id: string;
	body: string;
	anchor: AnchorBody;
	/** Logged comments only: the addressed comment the client said still needs work. */
	reopens?: string | null;
}

export class CommentStore {
	readonly project: string;
	readonly version: string;
	readonly side: 'client' | 'studio';
	comments = $state<Row[]>([]);
	conflicts = $state<ConflictFlag[]>([]);
	/** Client: who disagrees with what, whole on every answer. */
	disputes = $state<Dispute[]>([]);
	composer = $state<Composer>({ allowed: false });
	/** Client: may leave drafts out of the send. */
	mayHoldBack = $state(false);
	/** Studio: holds `client_decision.record` (the "Log client feedback" mode). */
	mayLog = $state(false);
	/** Studio: whether logging is possible on this version now. */
	log = $state<Composer>({ allowed: false });
	currentVersion = $state<{ id: string; client_number: number } | null>(null);
	selected = $state<string | null>(null);
	lastUpdated = $state<Date | null>(null);
	failed = $state(false);
	private cursor: string | null = null;
	private fetcher: typeof fetch;
	private polling: Promise<void> | null = null;
	private refreshing: Promise<void> | null = null;
	private order = createReadOrder();

	constructor(o: StoreOptions) {
		this.project = o.project;
		this.version = o.version;
		this.side = o.side;
		this.fetcher = o.fetch;
		if (o.initial) this.apply(o.initial);
	}

	/** Unsent comments: the client team's drafts, or the studio's logged feedback. */
	get drafts(): Row[] {
		return this.comments.filter((c) => ('author' in c ? c.status === 'logged' : c.status === 'draft'));
	}

	get logged(): Row[] {
		return this.side === 'studio' ? this.drafts : [];
	}

	/** Sent client comments and studio comments. */
	get sent(): Row[] {
		return this.comments.filter((c) => ('author' in c ? c.status !== 'logged' : c.status !== 'draft'));
	}

	byItem(item: string): Row[] {
		return this.comments.filter((c) => c.item_id === item);
	}

	select(id: string | null) {
		this.selected = id;
	}

	private apply(a: Answer) {
		this.comments = mergePage(this.comments, {
			comments: a.comments as Comment[],
			removed: 'removed' in a ? a.removed : [],
			full: a.full
		});
		this.cursor = a.cursor;
		this.conflicts = a.conflicts;
		if ('disputes' in a) this.disputes = a.disputes;
		this.composer = a.composer;
		this.currentVersion = a.current_version ?? null;
		if ('may_hold_back' in a) this.mayHoldBack = a.may_hold_back;
		if ('may_log' in a) {
			this.mayLog = a.may_log;
			this.log = a.log;
		}
		this.lastUpdated = new Date();
		this.failed = false;
		if (this.selected && !this.comments.some((c) => c.id === this.selected)) this.selected = null;
	}

	private url(since: string | null): string {
		const base = `/api/projects/${encodeURIComponent(this.project)}/versions/${encodeURIComponent(this.version)}/comments`;
		return since ? `${base}?since=${encodeURIComponent(since)}` : base;
	}

	private async load(since: string | null): Promise<void> {
		const read = this.order.start();
		try {
			const res = await api(this.fetcher, this.url(since), { headers: { accept: 'application/json' } });
			if (!res.ok) {
				this.failed = true;
				return;
			}
			const answer = (await res.json()) as Answer;
			if (this.order.accept(read)) this.apply(answer);
		} catch {
			this.failed = true;
		}
	}

	/** The changes since the last read (one request at a time). */
	poll(): Promise<void> {
		// After a full read under way: its answer says more than the changes do (a "Looks good" is not
		// part of the comment), so a quicker poll must not push it out of the order.
		this.polling ??= (async () => {
			await this.refreshing;
			await this.load(this.cursor);
		})().finally(() => (this.polling = null));
		return this.polling;
	}

	/** The whole list again (after a write of one's own). */
	async refresh(): Promise<void> {
		const before = this.polling;
		const mine = (async () => {
			await before;
			await this.load(null);
		})();
		this.refreshing = mine;
		await mine;
		if (this.refreshing === mine) this.refreshing = null;
	}

	/** Poll while the page is open; returns the function that stops it. */
	start(): () => void {
		if (typeof document === 'undefined') return () => {};
		return createPoller({
			tick: () => void this.poll(),
			visible: () => document.visibilityState === 'visible',
			target: window,
			extra: document,
			live: isLiveHealthy,
			wake: (fn) =>
				onLive(['comments', 'review', 'versions'], (changes, reset) => {
					if (reset || changes.some((c) => c.p === this.project)) fn();
				})
		});
	}

	// -------------------------------------------------------------------------------------------
	// Writes (through the page's mutator; never reload the page)
	// -------------------------------------------------------------------------------------------

	private async write<T>(
		m: Mutator,
		call: () => Promise<Response>,
		done?: string,
		undo?: () => Promise<Response>
	): Promise<MutateResult<T>> {
		const result = await m.run<T>(call, {
			done,
			invalidate: false,
			undo: undo
				? async () => {
						const res = await undo();
						void this.refresh();
						return res;
					}
				: undefined
		});
		if (result.status === 'ok' || result.status === 'error') await this.refresh();
		return result;
	}

	create(m: Mutator, input: NewCommentInput, log = false) {
		const p = encodeURIComponent(this.project);
		const v = encodeURIComponent(this.version);
		const url = log ? `/api/projects/${p}/versions/${v}/logged-comments` : `/api/projects/${p}/versions/${v}/comments`;
		// No toast (S14): the comment itself appears in the list and on the picture.
		return this.write<{ id: string }>(m, () => sendJson(this.fetcher, 'POST', url, input));
	}

	edit(m: Mutator, c: Row, patch: { body?: string; anchor?: AnchorBody }) {
		const p = encodeURIComponent(this.project);
		const logged = 'author' in c && c.status === 'logged';
		const url = logged
			? `/api/projects/${p}/versions/${encodeURIComponent(c.version_id)}/logged-comments/${encodeURIComponent(c.id)}`
			: `/api/projects/${p}/comments/${encodeURIComponent(c.id)}`;
		return this.write(m, () => sendJson(this.fetcher, 'PATCH', url, patch));
	}

	remove(m: Mutator, c: Row) {
		const p = encodeURIComponent(this.project);
		const logged = 'author' in c && c.status === 'logged';
		const url = logged
			? `/api/projects/${p}/versions/${encodeURIComponent(c.version_id)}/logged-comments/${encodeURIComponent(c.id)}`
			: `/api/projects/${p}/comments/${encodeURIComponent(c.id)}`;
		// Undo writes it again as it was (same words, same spot).
		const a = c.anchor;
		const anchor = { kind: a.kind, x: a.x, y: a.y, w: a.w, h: a.h, frame: a.frame, range: a.range, pin: a.pin };
		const again = { item_id: c.item_id, body: c.body, anchor };
		const v = `/api/projects/${p}/versions/${encodeURIComponent(c.version_id)}`;
		const undo = () =>
			logged
				? sendJson(this.fetcher, 'POST', `${v}/logged-comments`, { ...again, reopens: c.reopens ?? null })
				: c.reopens
					? sendJson(this.fetcher, 'POST', `/api/projects/${p}/comments/${encodeURIComponent(c.reopens)}/reopen`, again)
					: sendJson(this.fetcher, 'POST', `${v}/comments`, again);
		return this.write(m, () => sendJson(this.fetcher, 'DELETE', url), 'Comment deleted', undo);
	}

	holdBack(m: Mutator, c: Row, held: boolean) {
		const url = `/api/projects/${encodeURIComponent(this.project)}/comments/${encodeURIComponent(c.id)}/held-back`;
		return this.write(m, () => sendJson(this.fetcher, 'PUT', url, { held }));
	}

	/** Flag a colleague's comment, sent or not (M3: the flag stays through the send). */
	disagree(m: Mutator, c: Row, disagree: boolean) {
		const url = `/api/projects/${encodeURIComponent(this.project)}/comments/${encodeURIComponent(c.id)}/disagree`;
		return this.write(m, () => sendJson(this.fetcher, 'PUT', url, { disagree }));
	}

	flag(m: Mutator, a: string, b: string, note?: string) {
		const url = `/api/projects/${encodeURIComponent(this.project)}/conflicts`;
		return this.write(m, () => sendJson(this.fetcher, 'POST', url, { a, b, note: note || null }), 'Marked as conflicting.');
	}

	clearFlag(m: Mutator, id: string) {
		const url = `/api/projects/${encodeURIComponent(this.project)}/conflicts/${encodeURIComponent(id)}`;
		return this.write(m, () => sendJson(this.fetcher, 'DELETE', url), 'Conflict cleared.');
	}
}

export function createCommentStore(o: StoreOptions): CommentStore {
	return new CommentStore(o);
}
