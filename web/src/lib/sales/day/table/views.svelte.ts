/**
 * Today's saved views (contract section 6): columns and filters only; Today's order is fixed, so
 * a view never carries a sort. The page reads them once when it opens; a preview and the sales
 * lead's read-only look at a rep's day read none (a preview read is audited, and the views are
 * the viewer's own).
 */
import { sendJson } from '$lib/api/client';
import type { ColumnDef } from '$lib/ui/table/columns';
import { addressKeeper } from '$lib/sales/people/table/query';
import type { TodayRow } from './rows';
import { renamed } from './columns';
import { toast } from '$lib/ui/toast.svelte';
import {
	type View,
	type ViewItem,
	type ViewRow,
	builtIn,
	clean,
	fromDocument,
	hasAddressView,
	fromAddress,
	merge,
	sameView,
	toDocument
} from '$lib/ui/table/view';

interface Answer {
	views: ViewRow[];
	team: ViewRow[];
	last_view_id: string | null;
	team_start_id: string | null;
}

const WORDS: Record<string, string> = {
	name_taken: 'You already have a view with that name.',
	invalid_name: 'Give the view a name of up to 60 characters.',
	too_many_views: 'That is as many views as can be kept. Delete one first.',
	forbidden: 'Only the sales manager can do that.',
	not_found: 'That view is gone.'
};

async function sentence(res: Response): Promise<string> {
	try {
		const b = (await res.json()) as { code?: string; message?: string };
		return (b.code && WORDS[b.code]) || b.message || 'That did not save. Try again.';
	} catch {
		return 'That did not save. Try again.';
	}
}

const storedView = (v: ViewRow): View => renamed(fromDocument(v.name, v.view));

export class TodayViews {
	rows = $state<ViewRow[]>([]);
	currentId = $state<string | null>(null);
	base: View;
	saved = $state<View>() as View;
	view = $state<View>() as View;
	droppedCount = $state(0);
	busy = $state(false);
	teamStartId = $state<string | null>(null);
	#columns: ColumnDef<TodayRow>[];

	constructor(columns: ColumnDef<TodayRow>[]) {
		this.#columns = columns;
		this.base = builtIn('Today', columns);
		this.saved = this.base;
		this.view = structuredClone(this.base);
	}

	get items(): ViewItem[] {
		return this.rows.map((v) => ({ id: v.id, name: v.name, team: v.team, mine: v.mine, can_edit: v.can_edit, starts_here: v.starts_here }));
	}
	get changed(): boolean {
		return !sameView(this.view, this.saved);
	}

	/** Open: a link's filters over the view last used, else the team's start view, else the built-in.
	 *  `answer` is what the page's load read (null: no saved views). */
	open(params: URLSearchParams, answer: Answer | null): void {
		let startId: string | null = null;
		if (answer) {
			this.rows = [...answer.views, ...answer.team].map((v) => ({ ...v }));
			this.teamStartId = answer.team_start_id;
			startId = answer.last_view_id ?? answer.team_start_id;
		}
		const stored = this.rows.find((v) => v.id === startId);
		const savedView = stored ? storedView(stored) : null;
		const address = hasAddressView(params) ? fromAddress(params) : null;
		const { view } = merge(this.base, savedView, address && { sort: undefined, filters: address.filters });
		const r = clean(view, this.#columns, addressKeeper({ filters: address?.filters }));
		this.currentId = stored?.id ?? null;
		this.droppedCount = r.dropped.length + (stored?.dropped?.length ?? 0);
		this.saved = clean(savedView ?? this.base, this.#columns).view;
		this.view = structuredClone(r.view);
	}

	/** null: the built-in view. */
	async pick(id: string | null, read = true): Promise<void> {
		const stored = this.rows.find((v) => v.id === id);
		const r = clean(stored ? storedView(stored) : this.base, this.#columns);
		this.currentId = stored?.id ?? null;
		this.droppedCount = r.dropped.length + (stored?.dropped?.length ?? 0);
		this.saved = r.view;
		this.view = structuredClone(r.view);
		if (read) void sendJson(fetch, 'PUT', '/api/sales/views/last', { table: 'today', view_id: this.currentId }).catch(() => {});
	}

	discard(): void {
		this.view = structuredClone($state.snapshot(this.saved)) as View;
	}

	async #send(method: 'POST' | 'PATCH' | 'DELETE', path: string, body?: unknown): Promise<ViewRow | null | false> {
		this.busy = true;
		try {
			const res = await sendJson(fetch, method, path, body);
			if (!res.ok) {
				toast(await sentence(res), 'error');
				return false;
			}
			return res.status === 204 ? null : ((await res.json()) as ViewRow);
		} catch {
			toast('We could not reach the server. Check your connection and try again.', 'error');
			return false;
		} finally {
			this.busy = false;
		}
	}

	#put(row: ViewRow) {
		const i = this.rows.findIndex((v) => v.id === row.id);
		if (i >= 0) this.rows[i] = row;
		else this.rows.push(row);
	}

	async save(): Promise<void> {
		const id = this.currentId;
		if (!id) return;
		const doc = toDocument($state.snapshot(this.view) as View);
		const row = await this.#send('PATCH', `/api/sales/views/${id}`, { view: { ...doc, sort: null } });
		if (row) {
			this.#put(row);
			this.saved = structuredClone($state.snapshot(this.view)) as View;
		}
	}

	async saveAs(name: string): Promise<void> {
		const doc = toDocument($state.snapshot(this.view) as View);
		const row = await this.#send('POST', '/api/sales/views', { table: 'today', name, view: { ...doc, sort: null }, team: false });
		if (row) {
			this.#put(row);
			this.currentId = row.id;
			this.saved = structuredClone($state.snapshot(this.view)) as View;
			void sendJson(fetch, 'PUT', '/api/sales/views/last', { table: 'today', view_id: row.id }).catch(() => {});
		}
	}

	async rename(id: string, name: string): Promise<void> {
		const row = await this.#send('PATCH', `/api/sales/views/${id}`, { name });
		if (row) this.#put(row);
	}

	async remove(id: string): Promise<void> {
		const done = await this.#send('DELETE', `/api/sales/views/${id}`);
		if (done === false) return;
		this.rows = this.rows.filter((v) => v.id !== id);
		if (this.currentId === id) await this.pick(null);
	}

	async share(id: string, team: boolean): Promise<void> {
		const row = await this.#send('PATCH', `/api/sales/views/${id}`, { team });
		if (row) this.#put(row);
	}

	async startHere(id: string): Promise<void> {
		const row = await this.#send('PATCH', `/api/sales/views/${id}`, { starts_here: true });
		if (!row) return;
		for (const v of this.rows) if (v.team) v.starts_here = false;
		this.#put(row);
	}
}
