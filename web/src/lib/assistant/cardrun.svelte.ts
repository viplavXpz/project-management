/**
 * One change card of the helper (AI helper design 5.1, 5.3): which lines are ticked, what Confirm
 * sent, and what became of each line, in words. Kept in the store with the conversation, so
 * closing the panel or going to another page does not lose the results. No `$app/*` here.
 */
import { errorText, failedLineText } from '$lib/admin/errors';
import type { components } from '$lib/api/schema';

type S = components['schemas'];
export type Outcome = S['CardOutcomeView'];
export interface CardLine {
	n: number;
	text: string;
	warning?: string | null;
	prepared: boolean;
	edit_href?: string | null;
}
export type CardView = Omit<S['CardView'], 'lines'> & { lines: CardLine[] };
export type CardState = S['CardState'];
export type Call = (method: 'GET' | 'POST', path: string, body?: unknown) => Promise<Response>;

export type WordsKind = 'done' | 'failed' | 'not_applied' | 'unknown' | 'waiting' | 'asked' | 'record';
export interface Words {
	kind: WordsKind;
	text: string;
	/** A link the words end with (the page's own record form). */
	href?: string;
}

const UNKNOWN = 'Unknown — check the page.';
const COULD_NOT_REACH = 'We could not reach the server. Check your connection and try again.';
const NEEDS_REASON = 'Write the reason the client will read first.';

/** What became of one line, in words. */
export function outcomeWords(o: Outcome): Words {
	switch (o.outcome) {
		case 'applied':
			return { kind: 'done', text: 'Done' };
		case 'failed':
			return { kind: 'failed', text: failedLineText(o) };
		case 'not_applied':
			return { kind: 'not_applied', text: `Not applied: ${o.reason}` };
		case 'unknown':
			return { kind: 'unknown', text: o.reason || UNKNOWN };
		case 'waiting':
			return { kind: 'waiting', text: 'Waiting for the step before it.' };
		case 'asked':
			return { kind: 'asked', text: o.question };
		case 'open_record_form':
			// The page's own "Client said…" form: the project page opens it from this link.
			return {
				kind: 'record',
				text: 'Record what the client said on the project page.',
				href: `/projects/${o.project_id}#client-said`
			};
	}
}

export class CardRun {
	card = $state<CardView>() as CardView;
	state = $state<CardState>('open');
	outcomes = $state<Outcome[]>([]);
	ticked = $state<number[]>([]);
	busy = $state(false);
	/** A sentence about the card as a whole (a refusal, or what a cut-off run did). */
	message = $state('');
	/** A newer card replaced this one (it was open). */
	replaced = $state(false);
	#call: Call;

	constructor(card: CardView, call: Call) {
		this.card = card;
		this.state = card.state;
		this.outcomes = card.outcomes ?? [];
		this.ticked = card.lines.filter((l) => l.prepared).map((l) => l.n);
		this.#call = call;
	}

	get lines(): CardLine[] {
		return this.card.lines;
	}
	get open(): boolean {
		return this.state === 'open' && !this.replaced;
	}
	/** The lines Confirm would send: ticked and prepared. */
	get toConfirm(): number[] {
		return this.lines.filter((l) => l.prepared && this.ticked.includes(l.n)).map((l) => l.n);
	}
	get canConfirm(): boolean {
		return this.open && !this.busy && this.toConfirm.length > 0;
	}
	/** The line waiting for an answer, with its question. */
	get asked(): { n: number; question: string; choices: S['CardChoiceView'][] } | null {
		if (this.state !== 'asked') return null;
		for (const o of this.outcomes) if (o.outcome === 'asked') return o;
		return null;
	}
	/** One plain line for a card that is over without having run. */
	get stateLine(): string {
		if (this.replaced) return 'Replaced by a newer change list. Nothing was changed.';
		if (this.state === 'cancelled') return 'Cancelled. Nothing was changed.';
		if (this.state === 'expired') return 'Expired after 30 minutes. Nothing was changed.';
		return '';
	}

	isTicked(n: number): boolean {
		return this.ticked.includes(n);
	}
	tick(n: number, on: boolean): void {
		const line = this.lines.find((l) => l.n === n);
		if (!line?.prepared) return;
		this.ticked = on ? [...new Set([...this.ticked, n])] : this.ticked.filter((x) => x !== n);
	}

	/** What a line shows once the card has run (none before). */
	words(n: number): Words | null {
		const o = this.outcomes.find((x) => x.n === n);
		if (o) return outcomeWords(o);
		if (this.state === 'interrupted') return { kind: 'unknown', text: UNKNOWN };
		return null;
	}

	async confirm(): Promise<void> {
		if (!this.canConfirm) return;
		await this.#send(`/api/assistant/cards/${this.card.id}/confirm`, { lines: this.toConfirm });
	}

	async answer(choice: string, reason = ''): Promise<void> {
		const asked = this.asked;
		if (!asked || this.busy) return;
		const picked = asked.choices.find((c) => c.id === choice);
		if (!picked) return;
		const why = reason.trim();
		this.message = '';
		if (picked.needs_reason && !why) {
			this.message = NEEDS_REASON;
			return;
		}
		await this.#send(`/api/assistant/cards/${this.card.id}/answer`, {
			line: asked.n,
			choice,
			...(picked.needs_reason ? { reason: why } : {})
		});
	}

	async cancel(): Promise<void> {
		if (this.busy || !(this.state === 'open' || this.state === 'asked')) return;
		this.busy = true;
		this.message = '';
		try {
			const res = await this.#call('POST', `/api/assistant/cards/${this.card.id}/cancel`);
			if (res.ok) {
				this.state = 'cancelled';
				// What already ran stays as it is; the rest did not run.
			} else this.message = await errorText(res);
		} catch {
			this.message = COULD_NOT_REACH;
		} finally {
			this.busy = false;
		}
	}

	async #send(path: string, body: unknown): Promise<void> {
		this.busy = true;
		this.message = '';
		try {
			const res = await this.#call('POST', path, body);
			if (res.ok) {
				const done = (await res.json()) as { outcomes: Outcome[]; state: CardState };
				this.outcomes = done.outcomes;
				this.state = done.state;
			} else if (res.status === 500) {
				const cut = await res.clone().json().catch(() => null);
				if (cut?.error === 'apply_interrupted') {
					if (Array.isArray(cut.outcomes)) this.outcomes = cut.outcomes;
					this.state = 'interrupted';
				}
				this.message = await errorText(res);
			} else {
				if (res.status === 410) this.state = 'expired';
				this.message = await errorText(res);
			}
		} catch {
			this.message = COULD_NOT_REACH;
		} finally {
			this.busy = false;
		}
	}
}
