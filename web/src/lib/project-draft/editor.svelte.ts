/**
 * The Create screen's one state: the draft as the person edits it and the server's preview of it.
 * Every edit replaces the draft; the preview follows, at once for a press and a short while after
 * the last key for typing, so the read-only preview route is asked once per pause, not per key.
 * An answer that arrives after a newer question is dropped.
 *
 * `load(draft)` starts the screen from any draft (a fresh one, or one the helper drafted in
 * Phase 3). No `$app/*` here, so the unit tests run it in Node.
 */
import { about, onScreen, requestOf, type DraftIssue, type DraftPreview, type DraftSuggestion, type ProjectDraft } from './draft';
import { filledByHelper, type HelperFill } from './helper';

/** How long typing pauses before the preview is asked, in ms. */
export const TYPING_PAUSE_MS = 400;

export type PreviewCall = (body: ProjectDraft, signal: AbortSignal) => Promise<Response>;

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

	#call: PreviewCall;
	#pause: number;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#asked = 0;
	#abort: AbortController | null = null;

	constructor(call: PreviewCall, start: { draft?: ProjectDraft; preview?: DraftPreview | null; helper?: HelperFill | null } = {}, pause = TYPING_PAUSE_MS) {
		this.#call = call;
		this.#pause = pause;
		this.draft = start.draft ?? {};
		this.preview = start.preview ?? null;
		this.helper = start.helper ?? null;
		if (start.preview) this.clientRows = requestOf(this.draft).clientRows;
	}

	/** Start again from `draft` (and its preview, when it is already known; `helper`: the helper filled it in). */
	load(draft: ProjectDraft, preview: DraftPreview | null = null, helper: HelperFill | null = null): void {
		this.#cancel();
		this.#asked++;
		this.loading = false;
		this.stale = false;
		this.loads++;
		this.draft = draft;
		this.helper = helper;
		this.refused = [];
		this.preview = preview;
		if (preview) this.clientRows = requestOf(draft).clientRows;
		else void this.refresh();
	}

	/** The draft after an edit. `typing`: wait for a pause before asking for the preview. */
	change(next: ProjectDraft, { typing = false } = {}): void {
		this.draft = next;
		this.refused = [];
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
			this.stale = false;
		} catch {
			if (asked === this.#asked && !abort.signal.aborted) this.stale = true;
		} finally {
			if (asked === this.#asked) this.loading = false;
		}
	}

	/** Every issue, the preview's and Create's, with client rows as the screen numbers them. */
	get issues(): DraftIssue[] {
		const shown = onScreen(this.preview?.issues ?? [], this.clientRows);
		const more = this.refused.filter((r) => !shown.some((s) => s.code === r.code && s.field === r.field));
		return [...shown, ...more];
	}

	get suggestions(): DraftSuggestion[] {
		return onScreen(this.preview?.suggestions ?? [], this.clientRows);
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
		this.#cancel();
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
