/**
 * Sending a change from the schedule and handling each answer (Plan 5 D4). One flow per page.
 *
 * - The bar stays where it was dropped, "Saving…", until the answer comes (`saving`).
 * - `applied`: refetch the window, toast the warnings.
 * - `needs_consent`: `pending` opens the ConsentDialog; Confirm sends again with `accept`.
 * - a crossing of a client date: `pending.crossing` (S3 turns it into the two choices).
 * - `409`/`404`: refetch and say someone else changed it.
 * - `422`: nothing moved; the sentence is in `error`, next to the bar, and announced.
 *
 * Saves go through `mutate()` (`invalidate: false`: the window is refetched, not the page).
 */
import { postJson } from '$lib/api/client';
import { createMutator } from '$lib/ui/mutate.svelte';
import { toast } from '$lib/ui/toast.svelte';
import { buildBody, interpret, warningSentences, type Answer, type ChangeBar, type Consent, type Crossing } from './change';
import type { ChangeParts } from './drag';

export interface Pending {
	bar: ChangeBar & { name: string; projectId: string; milestoneName?: string; key: string };
	parts: ChangeParts;
	needs: Consent[];
	crossing?: Crossing;
}

export interface FlowHost {
	/** Fetch the current window again. */
	refresh: () => void;
	names: () => ReadonlyMap<string, string>;
	itemNames: () => ReadonlyMap<string, string>;
	free: (span: { start: string; end: string }) => string[];
}

export type FlowBar = Pending['bar'];

export class ChangeFlow {
	/** The key of the bar being saved. */
	saving = $state<string | null>(null);
	pending = $state<Pending | null>(null);
	/** A refusal sentence, with the bar it belongs to. */
	error = $state<{ key: string; message: string; n: number } | null>(null);
	/** The polite live region's text. */
	announcement = $state('');

	#host: FlowHost;
	#mutator = createMutator();
	#n = 0;

	constructor(host: FlowHost) {
		this.#host = host;
	}

	/** Send `parts` for `bar`, with the consents already given. Answers what happened. */
	async submit(bar: FlowBar, parts: ChangeParts, accept: Consent[] = []): Promise<Answer | null> {
		const got: { answer: Answer | null } = { answer: null };
		this.saving = bar.key;
		this.error = null;
		this.pending = null;
		const result = await this.#mutator.run(
			async () => {
				const res = await postJson(fetch, `/api/projects/${bar.projectId}/schedule/change`, buildBody(bar, parts, accept));
				got.answer = await interpret(res.clone());
				return res;
			},
			{ invalidate: false }
		);
		this.saving = null;
		if (result.status === 'skipped') {
			this.#say('Another change is still being saved. Try again in a moment.', bar.key);
			return null;
		}
		const a = got.answer;
		if (!a) {
			this.#say('We could not reach the server. Check your connection and try again.', bar.key);
			return null;
		}
		switch (a.kind) {
			case 'applied': {
				this.#host.refresh();
				toast('Saved');
				const texts = warningSentences(a.warnings, this.#host.names(), this.#host.itemNames(), this.#host.free);
				for (const t of texts) toast(t, 'error', 8000);
				for (const r of a.released) toast(`${r.name ?? 'Someone'} has no work left on this project and no longer has access to it.`, 'ok', 8000);
				this.announcement = ['Saved.', ...texts].join(' ');
				break;
			}
			case 'consent':
				this.pending = { bar, parts, needs: a.needs };
				break;
			case 'crossing':
				this.pending = { bar, parts, needs: [], crossing: a.crossing };
				break;
			case 'stale':
				this.#host.refresh();
				toast(a.message, 'error');
				this.announcement = a.message;
				break;
			case 'refused':
				this.#say(a.message, bar.key);
				break;
		}
		return a;
	}

	/** The person agreed to what the dialog said: send it again with the consents. */
	async confirm(): Promise<void> {
		const p = this.pending;
		if (!p) return;
		await this.submit(p.bar, p.parts, p.needs);
	}

	/** Cancel the question: nothing was written, so the bar is already where it was. */
	cancel() {
		this.pending = null;
	}

	#say(message: string, key: string) {
		this.error = { key, message, n: ++this.#n };
		this.announcement = message;
	}
}
