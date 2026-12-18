/**
 * The helper's conversation (AI helper design 5.1): what is on the panel, what the API sent
 * back to send next time, and whether the Ask button shows. Kept in memory for this tab only:
 * a reload or a sign-out starts a new conversation (nothing is written to the browser).
 *
 * No `$app/*` here, so the unit tests run it in Node; `instance.ts` wires the real one.
 */
import { CardRun, type CardView } from './cardrun.svelte';
import type { DraftScreen } from '$lib/project-draft/helper';
import type { PageContext } from './types';

export interface Turn {
	id: number;
	role: 'user' | 'model';
	text: string;
	/** A walk-through the answer points to (a Show me button). */
	guide?: { id: string; title: string };
	/** The change card of a reply: its ticks and results live here, so the panel can close and open. */
	card?: CardRun;
	/** A new project the helper drafted: the Create screen opens it (`href` holds its id only). */
	draft?: { id: string; href: string; ready: boolean; missing: string[] };
	/** The draft is the one on the Create screen, which shows the change already. */
	onPage?: boolean;
	/** The question could not be answered (not sent to the model next time). */
	failed?: boolean;
}

export interface AssistantDeps {
	/** An API call as the person; resolves with the raw response. */
	call: (method: 'GET' | 'POST', path: string, body?: unknown) => Promise<Response>;
	/** The page the person is on, as the helper is told. */
	context: () => PageContext;
	/** Start a walk-through; false for an unknown one. */
	startGuide: (id: string) => boolean;
}

const COULD_NOT_ANSWER = 'The helper could not answer just now. Please try again.';
const COULD_NOT_REACH = 'We could not reach the server. Check your connection and try again.';

export class Assistant {
	/** From `GET /api/assistant/status` only: never guessed from the person's rights. */
	available = $state(false);
	/** Why it is not available ("off", "not_configured", …), as the API said; null when it is, or unknown. */
	reason = $state<string | null>(null);
	/** The panel is open. */
	shown = $state(false);
	turns = $state<Turn[]>([]);
	busy = $state(false);

	#deps: AssistantDeps;
	/** The Create screen, while the person is on it. */
	#screen: DraftScreen | null = null;
	/** The conversation as the API last sent it back (text only), sent again with the next question. */
	#wire: unknown[] = [];
	#next = 1;
	/** Bumped by `clear`, so an answer that arrives after a sign-out is dropped. */
	#epoch = 0;

	constructor(deps: AssistantDeps) {
		this.#deps = deps;
	}

	/** Swap what the store reads (the layout sets the page's context once it is mounted). */
	bind(deps: Partial<AssistantDeps>): void {
		this.#deps = { ...this.#deps, ...deps };
	}

	/** The Create screen is open (the draft on it is the one the helper changes) until the answer is called. */
	onScreen(screen: DraftScreen): () => void {
		this.#screen = screen;
		return () => {
			if (this.#screen === screen) this.#screen = null;
		};
	}

	/** The same draft was changed again further down the conversation: only the last hands it over. */
	changedSince(turn: Turn): boolean {
		return !!turn.draft && this.turns.some((t) => t.id > turn.id && t.draft?.id === turn.draft?.id);
	}

	/** Open the panel. Does nothing while the helper is not available. */
	open(): void {
		if (this.available) this.shown = true;
	}

	close(): void {
		this.shown = false;
	}

	toggle(): void {
		if (this.shown) this.close();
		else this.open();
	}

	/** Ask the API whether this person has the helper (once per page load, and after the admin's switch). */
	async refreshStatus(): Promise<void> {
		try {
			const res = await this.#deps.call('GET', '/api/assistant/status');
			const body = res.ok ? ((await res.json()) as { available?: boolean; reason?: string | null }) : null;
			this.available = body?.available === true;
			this.reason = this.available ? null : (body?.reason ?? null);
		} catch {
			this.available = false;
			this.reason = null;
		}
		if (!this.available) this.shown = false;
	}

	/** Ask a question; the answer joins the conversation. Returns false when nothing was sent. */
	async send(text: string): Promise<boolean> {
		const question = text.trim();
		if (!question || this.busy || !this.available) return false;
		const epoch = this.#epoch;
		this.turns.push({ id: this.#next++, role: 'user', text: question });
		this.busy = true;
		try {
			const context = this.#deps.context();
			const screen = this.#screen;
			const open = screen ? await screen.ready().catch(() => null) : null;
			const res = await this.#deps.call('POST', '/api/assistant/chat', {
				context: open ? { ...context, draftId: open } : context,
				history: this.#wire,
				text: question
			});
			if (epoch !== this.#epoch) return false;
			if (!res.ok) {
				this.#fail(COULD_NOT_ANSWER);
				return false;
			}
			const answer = (await res.json()) as {
				reply: string;
				guide?: { id: string; title: string } | null;
				card?: CardView | null;
				draft?: { id: string; href: string; ready: boolean; missing: string[] } | null;
				history?: unknown[];
			};
			if (epoch !== this.#epoch) return false;
			this.#wire = answer.history ?? [];
			// Only the screen this question went from: one opened meanwhile is about something else.
			const onPage = answer.draft && screen && screen === this.#screen ? await screen.drafted(answer.draft).catch(() => false) : false;
			if (epoch !== this.#epoch) return false;
			const made = answer.card ? new CardRun(answer.card, this.#deps.call) : null;
			// A newer card replaces an earlier open one (the server cancels it); one that asked a
			// question stays, and can still be answered.
			if (made) for (const t of this.turns) if (t.card?.state === 'open') t.card.replaced = true;
			this.turns.push({
				id: this.#next++,
				role: 'model',
				text: answer.reply,
				...(answer.guide ? { guide: answer.guide } : {}),
				...(made ? { card: made } : {}),
				...(answer.draft ? { draft: answer.draft } : {}),
				...(onPage ? { onPage } : {})
			});
			return true;
		} catch {
			if (epoch === this.#epoch) this.#fail(COULD_NOT_REACH);
			return false;
		} finally {
			if (epoch === this.#epoch) this.busy = false;
		}
	}

	/** Show me: close the panel and start the walk-through. */
	showMe(id: string): boolean {
		this.close();
		return this.#deps.startGuide(id);
	}

	/** Forget the conversation (sign-out, or another person on this tab). The panel closes. */
	clear(): void {
		this.#epoch++;
		this.turns = [];
		this.#wire = [];
		this.busy = false;
		this.shown = false;
		this.available = false;
	}

	#fail(text: string): void {
		// The question did not go: drop it, so a retry does not show it twice.
		const last = this.turns[this.turns.length - 1];
		if (last?.role === 'user') this.turns.pop();
		this.turns.push({ id: this.#next++, role: 'model', text, failed: true });
	}
}
