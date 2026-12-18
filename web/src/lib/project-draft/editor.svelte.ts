/**
 * The Create screen's one state: the draft as the person edits it and the server's preview of it.
 * Every edit replaces the draft; the preview follows, at once for a press and a short while after
 * the last key for typing, so the read-only preview route is asked once per pause, not per key.
 * An answer that arrives after a newer question is dropped.
 *
 * `load(draft)` starts the screen from any draft (a fresh one, or one the helper drafted in
 * Phase 3). No `$app/*` here, so the unit tests run it in Node.
 *
 * **The stored draft.** One project being set up is one draft, kept on the server
 * (`app.assistant_drafts`). While one is open here, the person's edits are saved back to it a
 * moment after they stop (`flush` at once, before a message goes to the helper), so the helper
 * always changes what is on the screen. `adopt` takes in what someone else wrote (the helper, or
 * another tab), keeping what was changed here meanwhile (`merge.ts`). A save that fails stops
 * nothing: what is on the screen is what Create sends.
 *
 * **The plan's rows** have a key each (`rows`), which goes with a row when it is renamed or moved:
 * a field being typed in stays the same field when an answer comes.
 */
import { about, alignDelivery, onRows, onScreen, planMatches, requestOf, type DraftIssue, type DraftPlanRow, type DraftPreview, type DraftSuggestion, type PlanEdit, type ProjectDraft } from './draft';
import { filledByHelper, fillOf, moveFill, partName, type HelperDraft, type HelperFill } from './helper';
import { mergeDrafts, same, storable, type TemplateRows } from './merge';

/** How long typing pauses before the preview is asked, in ms. */
export const TYPING_PAUSE_MS = 400;

/** How long after the last edit the stored draft is saved, in ms. */
export const SAVE_PAUSE_MS = 900;
/** How long after a save that failed (offline, a server error) it is tried again, in ms. */
export const SAVE_RETRY_MS = 5000;
/** How often one save is tried again after someone else wrote the draft first. */
const SAVE_TRIES = 4;

export type PreviewCall = (body: ProjectDraft, signal: AbortSignal) => Promise<Response>;

/** The stored draft's routes. */
export interface DraftStore {
	/** `GET /api/projects/draft/{id}`. */
	read: (id: string) => Promise<Response>;
	/** `PUT /api/projects/draft/{id}`. */
	save: (id: string, body: StoredBody) => Promise<Response>;
	/** `POST /api/projects/draft/store`. */
	store: (body: StoredBody) => Promise<Response>;
}
export interface StoredBody {
	version: number;
	draft: ProjectDraft;
	helper_fields: string[];
}

/** One row of the plan on the screen: the draft's, with what the last preview says of it. */
export interface ScreenRow {
	/** Its place in the draft's plan. */
	i: number;
	key: string;
	name: string;
	kind: DraftPlanRow['kind'];
	/** The final delivery the server adds. */
	added: boolean;
	/** Its dates and people as last previewed; none yet for a row just added. */
	seen: DraftPlanRow | null;
}

export class DraftEditor {
	draft = $state<ProjectDraft>({});
	preview = $state<DraftPreview | null>(null);
	/** The screen's client rows of the people the preview was asked about (see `requestOf`). */
	clientRows = $state<number[]>([]);
	/** What Create refused that the preview did not say (an invitation's own refusal), until the next edit. */
	refused = $state<DraftIssue[]>([]);
	/** The last preview could not be had (offline, a server error): the one shown may be old. */
	stale = $state(false);
	/** A preview is on its way. */
	loading = $state(false);
	/** Bumped by `load`: the screen's own fields (the company typed, what was shown) start again. */
	loads = $state(0);
	/** The helper's draft this one started from: what it filled in is marked while it stays. */
	helper = $state<HelperFill | null>(null);
	/** Bumped by `adopt`: the draft changed in place, the screen's own fields follow it. */
	adopted = $state(0);
	/** What both sides changed at the last `adopt`, in words; the screen's stayed. */
	kept = $state('');
	/** A key for each row of the plan the draft holds, and for each of the last preview's. */
	#keys = $state<string[]>([]);
	#shown = $state<string[]>([]);
	#nextKey = 1;
	/** The template's milestones as last previewed for a plan that held none of its own, and the template. */
	#templateRows: (TemplateRows & { usual: boolean }) | null = null;
	#gone = false;
	/** The stored draft open here, and what it held when last read or saved (one object per draft opened). */
	#stored: { id: string; version: number; base: ProjectDraft } | null = null;
	#store: DraftStore | null;
	#saveTimer: ReturnType<typeof setTimeout> | null = null;
	#saving: Promise<boolean> | null = null;

	#call: PreviewCall;
	#pause: number;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#asked = 0;
	#abort: AbortController | null = null;

	constructor(
		call: PreviewCall,
		start: { draft?: ProjectDraft; preview?: DraftPreview | null; helper?: HelperFill | null } = {},
		pause = TYPING_PAUSE_MS,
		store: DraftStore | null = null
	) {
		this.#call = call;
		this.#store = store;
		this.#pause = pause;
		this.draft = start.draft ?? {};
		this.preview = start.preview ?? null;
		this.helper = start.helper ?? null;
		if (start.preview) this.clientRows = requestOf(this.draft).clientRows;
		this.#openStored(this.helper);
		this.#keys = this.#fresh(this.#planLength());
		this.#shown = [...this.#keys];
		this.#rememberTemplate(this.draft, this.preview);
	}

	#rememberTemplate(draft: ProjectDraft, preview: DraftPreview | null): void {
		if (draft.milestones || !preview || !planMatches(draft, preview)) return;
		const id = preview.template?.id ?? null;
		const before = this.#templateRows;
		// The usual one stays known as that once the draft names it (people were put on it).
		const usual = draft.template_id === undefined || (!!before?.usual && before.id === id);
		this.#templateRows = { id, usual, rows: preview.plan.map(({ name, kind, length_days }) => ({ name, kind, length_days })) };
	}

	/** The milestones of a plan that is its template's: the stored draft's as it was previewed, else those seen here. */
	#planOfTemplate(h: HelperDraft, seen = this.#templateRows): (d: ProjectDraft) => TemplateRows | null {
		const theirs = storable(h.draft);
		const there: TemplateRows = { id: h.preview.template?.id ?? null, rows: h.preview.plan };
		return (d) => {
			if (same(d, theirs)) return there;
			const known = seen && (d.template_id === undefined ? seen.usual || seen.id === there.id : d.template_id === seen.id);
			return known ? { id: seen.id, rows: seen.rows } : null;
		};
	}

	#openStored(helper: HelperFill | null): void {
		this.#stored = helper ? { id: helper.id, version: helper.version, base: storable(helper.draft) } : null;
	}

	// ---- the plan's rows

	#fresh(n: number): string[] {
		return Array.from({ length: Math.max(0, n) }, () => `row-${this.#nextKey++}`);
	}
	/** The rows the draft's plan has: its own and the added final delivery, else the previewed ones. */
	#planLength(): number {
		const plan = this.preview?.plan ?? [];
		const own = this.draft.milestones;
		if (!own) return plan.length;
		return own.length + (plan.some((r) => r.added) && !own.some((m) => m.kind === 'delivery') ? 1 : 0);
	}
	/** Keys for `n` rows: those there are, and new ones for the rest. */
	#grown(keys: string[], n: number): string[] {
		return keys.length >= n ? keys.slice(0, n) : [...keys, ...this.#fresh(n - keys.length)];
	}

	/** The plan as the screen draws it: the draft's rows at once, each with what was last previewed of it. */
	get rows(): ScreenRow[] {
		const plan = this.preview?.plan ?? [];
		const own = this.draft.milestones;
		if (!own) return plan.map((r, i) => ({ i, key: this.#shown[i] ?? `seen-${i}`, name: r.name, kind: r.kind, added: r.added, seen: r }));
		const rows: ScreenRow[] = own.map((m, i) => {
			const key = this.#keys[i] ?? `own-${i}`;
			return { i, key, name: m.name, kind: m.kind, added: false, seen: plan[this.#shown.indexOf(key)] ?? null };
		});
		const last = plan.find((r) => r.added);
		if (last && !own.some((m) => m.kind === 'delivery')) {
			rows.push({ i: own.length, key: this.#keys[own.length] ?? 'added', name: last.name, kind: last.kind, added: true, seen: last });
		}
		return rows;
	}

	/** The screen's place of the preview's row. */
	#placeOf = (row: number): number | null => {
		if (!this.draft.milestones) return row;
		const at = this.#keys.indexOf(this.#shown[row] ?? '');
		return at < 0 ? null : at;
	};

	/** The plan's rows changed: everything kept beside them goes where they go. */
	changePlan(edit: PlanEdit, how: { typing?: boolean } = {}): void {
		const keys = this.rows.map((r) => r.key);
		this.#keys = edit.order.map((from) => (from === null ? undefined : keys[from]) ?? this.#fresh(1)[0]);
		if (edit.order.some((from, i) => from !== i)) this.helper = moveFill(this.helper, edit.order);
		this.#changed(edit.draft, how);
	}

	/** Start again from `draft` (and its preview, when it is already known; `helper`: the helper filled it in). */
	load(draft: ProjectDraft, preview: DraftPreview | null = null, helper: HelperFill | null = null): void {
		// Another draft: what was changed in this one is kept first.
		this.#saveNow();
		this.#cancel();
		this.#asked++;
		this.loading = false;
		this.stale = false;
		this.loads++;
		this.draft = draft;
		this.helper = helper;
		this.kept = '';
		this.refused = [];
		this.preview = preview;
		this.#openStored(helper);
		this.#keys = this.#fresh(this.#planLength());
		this.#shown = [...this.#keys];
		this.#rememberTemplate(draft, preview);
		if (preview) this.clientRows = requestOf(draft).clientRows;
		else void this.refresh();
	}

	/**
	 * Take in the stored draft as it is now (the helper changed it, or another tab did), in place:
	 * what was changed here since it was last saved stays.
	 */
	adopt(h: HelperDraft): void {
		const theirs = storable(h.draft);
		const was = this.rows;
		const mine = $state.snapshot(this.draft) as ProjectDraft;
		const { draft, kept } = mergeDrafts(this.#stored?.base ?? {}, storable(mine), theirs, this.#planOfTemplate(h));
		const screen = mine.client_people ?? [];
		const people = draft.client_people ?? [];
		// The empty row ready to fill stays, unless the helper's people took its place.
		const empty = screen.filter((p) => !p.name.trim() && !p.contact.trim());
		const keepEmpty = people.length === 0 || screen.length > empty.length;
		// Nobody changed them: the rows stay as they are on the screen, spaces being typed and all.
		const untouched = same(people, storable(mine).client_people);
		this.draft = { ...draft, client_people: untouched ? screen : keepEmpty ? [...people, ...empty] : people, helper_draft_id: h.id };
		// The marks are by the stored rows' places: each goes to its milestone's place here.
		const there = h.draft.milestones ?? h.preview.plan;
		const place = (name: string) => {
			const found = there.flatMap((r, i) => (r.name.trim() === name.trim() ? [i] : []));
			return found.length === 1 ? found[0] : null;
		};
		const own = draft.milestones;
		const order = own?.map((m) => place(m.name));
		const moved = !!own && (own.length !== there.length || own.some((m, i) => m.name.trim() !== there[i].name.trim()));
		this.helper = moved && order ? moveFill(fillOf(h), order) : fillOf(h);
		if (this.#stored?.id === h.id) Object.assign(this.#stored, { version: h.version, base: theirs });
		else this.#stored = { id: h.id, version: h.version, base: theirs };
		const parts = [...new Set(kept.map(partName))];
		this.kept = parts.length > 0 ? `This draft was changed somewhere else too. What you have here was kept: ${parts.join(', ')}.` : '';
		this.refused = [];
		this.adopted++;
		this.#cancel();
		this.#asked++;
		this.loading = false;
		// Rows keep their key by name, so a field in use is the same field.
		const left = [...was];
		const names = this.draft.milestones?.map((m) => m.name) ?? h.preview.plan.map((r) => r.name);
		this.#keys = names.map((name) => {
			const at = left.findIndex((r) => r.name.trim() === name.trim());
			return at < 0 ? this.#fresh(1)[0] : left.splice(at, 1)[0].key;
		});
		if (same(draft, theirs)) {
			this.preview = h.preview;
			this.stale = false;
			this.clientRows = requestOf($state.snapshot(this.draft) as ProjectDraft).clientRows;
			this.#keys = this.#grown(this.#keys, this.#planLength());
			this.#shown = [...this.#keys];
			this.#rememberTemplate(this.draft, this.preview);
		} else {
			void this.refresh();
			this.#saveSoon();
		}
	}

	/** The draft after an edit. `typing`: wait for a pause before asking for the preview. */
	change(next: ProjectDraft, how: { typing?: boolean } = {}): void {
		const own = !!this.draft.milestones;
		// Another plan: its rows are other rows. (Naming the template the plan is already from is not one.)
		const from = (d: ProjectDraft) => (d.template_id === undefined ? (this.preview?.template?.id ?? null) : d.template_id);
		if (!next.milestones && (own || from(next) !== from(this.draft))) this.#keys = [];
		// The template's rows written into the draft (one's dates set) are the rows shown.
		else if (next.milestones && !own) this.#keys = this.rows.map((r) => r.key);
		this.#changed(next, how);
	}

	#changed(next: ProjectDraft, { typing = false }: { typing?: boolean }): void {
		this.draft = alignDelivery(next);
		this.refused = [];
		this.#saveSoon();
		this.#cancelTimer();
		if (typing) this.#timer = setTimeout(() => void this.refresh(), this.#pause);
		else void this.refresh();
	}

	/** Ask for the preview of the draft as it is now. */
	async refresh(): Promise<void> {
		this.#cancel();
		const asked = ++this.#asked;
		const abort = new AbortController();
		this.#abort = abort;
		const { body, clientRows } = requestOf($state.snapshot(this.draft) as ProjectDraft);
		const keys = [...this.#keys];
		this.loading = true;
		try {
			const res = await this.#call(body, abort.signal);
			if (asked !== this.#asked) return;
			if (!res.ok) {
				this.stale = true;
				return;
			}
			const preview = (await res.json()) as DraftPreview;
			if (asked !== this.#asked) return;
			this.preview = preview;
			this.clientRows = clientRows;
			// The rows are still those asked about (adding, removing or moving one asks again at once,
			// and this answer is dropped): one key each, the added final delivery's last.
			this.#shown = this.#grown(keys, preview.plan.length);
			this.#keys = [...this.#shown];
			this.#rememberTemplate(body, preview);
			this.stale = false;
		} catch {
			if (asked === this.#asked && !abort.signal.aborted) this.stale = true;
		} finally {
			if (asked === this.#asked) this.loading = false;
		}
	}

	/** Every issue, the preview's and Create's, with client rows as the screen numbers them. */
	get issues(): DraftIssue[] {
		const shown = onRows(onScreen(this.preview?.issues ?? [], this.clientRows), this.#placeOf);
		const more = this.refused.filter((r) => !shown.some((s) => s.code === r.code && s.field === r.field));
		return [...shown, ...more];
	}

	get suggestions(): DraftSuggestion[] {
		return onRows(onScreen(this.preview?.suggestions ?? [], this.clientRows), this.#placeOf);
	}

	/** The helper filled this part in, and it still holds what the helper put there. */
	filled(field: string): boolean {
		return filledByHelper(this.helper, this.draft, field);
	}

	/** The issues about one part of the draft. */
	issuesAt(field: string): DraftIssue[] {
		return about(this.issues, field);
	}

	/** The suggestions about one part of the draft. */
	suggestionsAt(field: string): DraftSuggestion[] {
		return about(this.suggestions, field);
	}

	/** Create refused: show its reasons in place. `sentRows` maps the rows it was sent. */
	refuse(issues: DraftIssue[], sentRows: number[]): void {
		this.refused = onScreen(issues, sentRows);
	}

	destroy(): void {
		this.#saveNow();
		this.#gone = true;
		this.#cancel();
	}

	// ---- the stored draft

	/** The stored draft open here; none for a project begun by hand. */
	get storedId(): string | null {
		return this.#stored?.id ?? null;
	}

	/** The draft is this project's no more (made, or made their own): nothing is saved to it. */
	detach(): void {
		this.#cancelSave();
		this.#stored = null;
	}

	#dirty(): boolean {
		return !!this.#stored && !same(storable($state.snapshot(this.draft) as ProjectDraft), this.#stored.base);
	}

	#saveSoon(pause = SAVE_PAUSE_MS): void {
		if (!this.#stored || !this.#store || this.#gone) return;
		this.#cancelSave();
		this.#saveTimer = setTimeout(() => void this.flush(), pause);
	}

	#cancelSave(): void {
		if (this.#saveTimer) clearTimeout(this.#saveTimer);
		this.#saveTimer = null;
	}

	/** Leaving this draft: what is not saved yet goes now (after a save still running), and nobody waits for it. */
	#saveNow(): void {
		this.#cancelSave();
		const at = this.#stored;
		const store = this.#store;
		if (!at || !store || this.#gone || !this.#dirty()) return;
		const running = this.#saving;
		let last = this.#body();
		const seen = this.#templateRows;
		void (async () => {
			await running;
			// Nothing else was opened: the save that ran has the rest, put together with any other writer's.
			if (this.#stored === at) {
				if (!this.#dirty()) return;
				last = this.#body();
			}
			let res = await store.save(at.id, { ...last, version: at.version });
			if (res.status !== 409) return;
			// Written by someone else in between: both sides are put together, as `adopt` does.
			const read = await store.read(at.id);
			if (!read.ok) return;
			const now = (await read.json()) as HelperDraft;
			const { draft } = mergeDrafts(at.base, last.draft, storable(now.draft), this.#planOfTemplate(now, seen));
			res = await store.save(at.id, { version: now.version, draft, helper_fields: now.helper_fields });
		})().catch(() => null);
	}

	#body(): StoredBody {
		return {
			version: this.#stored?.version ?? 0,
			draft: storable($state.snapshot(this.draft) as ProjectDraft),
			helper_fields: (this.helper?.fields ?? []).filter((f) => this.filled(f))
		};
	}

	/** Save what is on the screen to the stored draft now. False when it could not be. */
	async flush(): Promise<boolean> {
		this.#cancelSave();
		// One save at a time; what changed while it ran goes in the next.
		while (this.#saving) await this.#saving;
		if (!this.#stored || !this.#store || !this.#dirty()) return true;
		const run = this.#save(this.#store).finally(() => (this.#saving = null));
		this.#saving = run;
		const saved = await run;
		// It could not go just now: again in a while, or with the next edit.
		if (!saved && this.#saveTimer === null && this.#dirty()) this.#saveSoon(SAVE_RETRY_MS);
		return saved;
	}

	async #save(store: DraftStore): Promise<boolean> {
		for (let i = 0; i < SAVE_TRIES; i++) {
			const at = this.#stored;
			if (!at) return false;
			if (!this.#dirty()) return true;
			const body = this.#body();
			const res = await store.save(at.id, body).catch(() => null);
			if (res?.ok) {
				const saved = (await res.json().catch(() => null)) as { version?: number } | null;
				if (!saved?.version) return false;
				Object.assign(at, { version: saved.version, base: body.draft });
			}
			// Another draft was opened here meanwhile.
			if (this.#stored !== at) return false;
			if (res?.ok) continue;
			const code = res?.status === 409 ? ((await res.json().catch(() => null)) as { error?: string } | null)?.error : undefined;
			if (code === 'draft_changed') {
				// Written since it was read here: both sides are put together, then saved.
				const read = await store.read(at.id).catch(() => null);
				const now = read?.ok ? ((await read.json().catch(() => null)) as HelperDraft | null) : null;
				if (!now || this.#stored !== at) return false;
				this.adopt(now);
				this.#cancelSave();
				continue;
			}
			// It made its project, expired, or is gone: Create says so; nothing more is saved to it.
			if (res && [404, 409, 410].includes(res.status)) this.detach();
			return false;
		}
		return !this.#dirty();
	}

	/**
	 * Before a message goes to the helper: the stored draft as the screen has it. A page begun by
	 * hand is stored first, so the helper goes on from it. Null: nothing here to go on from.
	 */
	async handOver(): Promise<string | null> {
		if (!this.#store) return null;
		if (this.#stored) {
			await this.flush();
			if (this.#stored) return this.storedId;
		}
		const body: StoredBody = { version: 0, draft: storable($state.snapshot(this.draft) as ProjectDraft), helper_fields: [] };
		if (same(body.draft, {})) return null;
		const res = await this.#store.store(body).catch(() => null);
		const saved = res?.ok ? ((await res.json().catch(() => null)) as { id?: string; version?: number } | null) : null;
		if (!saved?.id || !saved.version || this.#stored) return this.storedId;
		this.#stored = { id: saved.id, version: saved.version, base: body.draft };
		this.#saveSoon();
		return saved.id;
	}

	/** The helper made or changed the draft `id`: true when it is the one here, which now shows it. */
	async refreshFrom(id: string): Promise<boolean> {
		if (!this.#store) return false;
		while (this.#saving) await this.#saving;
		if (this.#stored && this.#stored.id !== id) return false;
		const res = await this.#store.read(id).catch(() => null);
		const now = res?.ok ? ((await res.json().catch(() => null)) as HelperDraft | null) : null;
		if (!now || (this.#stored && this.#stored.id !== id)) return false;
		// A save that ended since took this in already.
		if (!this.#stored || now.version > this.#stored.version) this.adopt(now);
		return true;
	}

	#cancelTimer(): void {
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = null;
	}

	#cancel(): void {
		this.#cancelTimer();
		this.#abort?.abort();
		this.#abort = null;
	}
}
