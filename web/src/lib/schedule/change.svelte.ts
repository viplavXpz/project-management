/**
 * Sending a change from the schedule and handling each answer (Plan 5 D4). One flow per page.
 *
 * - The bar stays where it was dropped, "Saving…", until the answer comes (`saving`).
 * - `applied`: refetch the window, toast the warnings.
 * - `needs_consent`: `pending` opens the ConsentDialog; Confirm sends again with `accept`.
 * - a crossing of a client date: `pending.crossing` opens the CrossingDialog (S3): `ask(reason)`
 *   raises a move request (the bar stays), `record(agreed)` records the client's agreement and
 *   moves the bar in one transaction.
 * - `409`/`404`: refetch and say someone else changed it.
 * - `422`: nothing moved; the sentence is in `error`, next to the bar, and announced.
 *
 * Saves go through `mutate()` (`invalidate: false`: the window is refetched, not the page).
 */
import { postJson } from '$lib/api/client';
import { createMutator } from '$lib/ui/mutate.svelte';
import { toast } from '$lib/ui/toast.svelte';
import type { AgreementBody } from '$lib/project/types';
import type { RecordOutcome } from '$lib/ui/record.svelte';
import {
	buildBody,
	interpret,
	warningSentences,
	type Answer,
	type ChangeBar,
	type Consent,
	type Crossing,
	type CrossingChoice
} from './change';
import { askedSentence, recordedSentence } from './crossing';
import { savedSentence, staysUntilDismissed } from './toasts';
import type { ChangeParts } from './drag';

export interface Pending {
	bar: ChangeBar & { name: string; projectId: string; milestoneName?: string; key: string; canAssign?: boolean };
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
	async submit(
		bar: FlowBar,
		parts: ChangeParts,
		accept: Consent[] = [],
		crossing?: CrossingChoice
	): Promise<Answer | null> {
		const was = this.pending?.crossing;
		const got: { answer: Answer | null; shifted: number } = { answer: null, shifted: 0 };
		this.saving = bar.key;
		this.error = null;
		this.pending = null;
		const result = await this.#mutator.run(
			async () => {
				const res = await postJson(
					fetch,
					`/api/projects/${bar.projectId}/schedule/change`,
					buildBody(bar, parts, accept, crossing)
				);
				got.answer = await interpret(res.clone());
				if (res.ok) {
					// `shifted_tasks`: the tasks that moved with a milestone (the toast says how many).
					got.shifted = ((await res.clone().json().catch(() => ({}))) as { shifted_tasks?: number }).shifted_tasks ?? 0;
				}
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
				const said = a.requested && was ? askedSentence(was) : a.recorded && was ? recordedSentence(was) : savedSentence(bar.name, got.shifted);
				toast(said);
				const texts = warningSentences(a.warnings, this.#host.names(), this.#host.itemNames(), this.#host.free);
				// A warning is not a failure: the change is saved. Ones that name people wait to be dismissed.
				texts.forEach((t, i) => toast(t, 'warning', a.warnings[i] && staysUntilDismissed(a.warnings[i]) ? 0 : 8000));
				for (const r of a.released) toast(`${r.name ?? 'Someone'} has no work left on this project and no longer has access to it.`, 'ok', 8000);
				this.announcement = [said.endsWith('.') ? said : `${said}.`, ...texts].join(' ');
				break;
			}
			case 'consent':
				this.pending = { bar, parts, needs: a.needs };
				break;
			case 'crossing':
				this.pending = { bar, parts, needs: a.needs, crossing: a.crossing };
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

	/** "Ask the client": send the change again with the reason. The bar stays until they agree. */
	async ask(reason: string): Promise<Answer | null> {
		const p = this.pending;
		if (!p?.crossing) return null;
		const a = await this.submit(p.bar, p.parts, [], { mode: 'ask', reason });
		if (a?.kind === 'refused') {
			// The person fixes it in the dialog, which stays open on this crossing.
			this.pending = p;
			this.error = null;
		}
		return a;
	}

	/**
	 * "They already agreed: record it", for `recordDecision()`'s submit: send the change again
	 * with the agreement (and the consents the record needs, which the dialog named). A refusal
	 * the person can fix keeps the record dialog open; anything else closes it.
	 */
	async record(agreed: AgreementBody): Promise<RecordOutcome> {
		const p = this.pending;
		if (!p?.crossing) return { done: false, message: 'Nothing is waiting to be recorded.', keepOpen: false };
		const a = await this.submit(p.bar, p.parts, p.needs, { mode: 'record', agreed });
		if (a?.kind === 'applied') return { done: true };
		if (a?.kind === 'refused') {
			// The crossing stays open behind the record dialog, so the person can fix it.
			this.pending = p;
			this.error = null;
			return { done: false, message: a.message, keepOpen: true };
		}
		if (a?.kind === 'stale') return { done: false, message: a.message, keepOpen: false };
		return { done: false, message: 'This changed meanwhile. Look at it again on the schedule.', keepOpen: false };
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
