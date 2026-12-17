/**
 * One change card of the helper (AI helper design 5.1, 5.3): which lines are ticked, what Confirm
 * sent, and what became of each line, in words. Kept in the store with the conversation, so
 * closing the panel or going to another page does not lose the results. No `$app/*` here.
 */
import { MESSAGES, errorText, failedLineText } from '$lib/admin/errors';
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
	/** A link the words end with (the page's own record form, or what the line made). */
	href?: string;
	/** The link's words. */
	link?: string;
}

const UNKNOWN = 'Unknown — check the page.';
const COULD_NOT_REACH = 'We could not reach the server. Check your connection and try again.';
const NEEDS_REASON = 'Write the reason the client will read first.';
/** Confirm (or an answer) got no clear answer, and reading the card back failed too. */
const NOT_SURE = "We couldn't confirm what happened. Check the page.";
/** Confirm got no clear answer, and the card is still running after a minute. */
const STILL_RUNNING = 'The changes are still being made. Check the page in a moment.';
/** Confirm got no clear answer; the card, read back, shows what happened. */
const READ_BACK = 'We lost the answer from the server, so this shows what the card did.';
/** How often, and for how long, a card still running is read again. */
const POLL_MS = 2000;
const POLL_FOR_MS = 60_000;

/** Refusals that ran nothing and leave nothing to read back. */
const REFUSED = new Set([400, 401, 403, 404, 410, 422]);

export interface CardRunOptions {
	/** Wait this long (tests replace it). */
	wait?: (ms: number) => Promise<void>;
}

/** What became of one line, in words. */
export function outcomeWords(o: Outcome): Words {
	switch (o.outcome) {
		case 'applied':
			// A new project: go on from its page.
			return o.href ? { kind: 'done', text: 'Done', href: o.href, link: 'Open the project' } : { kind: 'done', text: 'Done' };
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
				href: `/projects/${o.project_id}#client-said`,
				link: 'Open the record form'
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
	#wait: (ms: number) => Promise<void>;

	constructor(card: CardView, call: Call, opts: CardRunOptions = {}) {
		this.card = card;
		this.state = card.state;
		this.outcomes = card.outcomes ?? [];
		this.ticked = card.lines.filter((l) => l.prepared).map((l) => l.n);
		this.#call = call;
		this.#wait = opts.wait ?? ((ms) => new Promise((done) => setTimeout(done, ms)));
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
	/**
	 * One plain line for a card that is over without having finished. A card cancelled or expired
	 * after some lines ran says which were done; "Nothing was changed" only when none were.
	 */
	get stateLine(): string {
		if (this.replaced) return 'Replaced by a newer change list. Nothing was changed.';
		const head =
			this.state === 'cancelled' ? 'Cancelled.' : this.state === 'expired' ? 'Expired after 30 minutes.' : '';
		if (!head) return '';
		const done = this.outcomes.filter((o) => o.outcome === 'applied').map((o) => o.n);
		if (done.length === 0) return `${head} Nothing was changed.`;
		const which =
			done.length === 1
				? `Line ${done[0]} was done.`
				: `Lines ${done.slice(0, -1).join(', ')} and ${done[done.length - 1]} were done.`;
		return `${head} ${which} The other lines were not applied.`;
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

	/**
	 * Send Confirm or an answer. Its lines may have run even when no clear answer comes back (a
	 * proxy's 502-504, a lost connection, a 409 for a card already used): then the card is read
	 * back and its real state and outcomes shown; never "nothing was changed".
	 */
	async #send(path: string, body: unknown): Promise<void> {
		this.busy = true;
		this.message = '';
		try {
			let res: Response;
			try {
				res = await this.#call('POST', path, body);
			} catch {
				await this.#readBack(null);
				return;
			}
			if (res.ok) {
				const done = (await res.json()) as { outcomes: Outcome[]; state: CardState };
				this.outcomes = done.outcomes;
				this.state = done.state;
				return;
			}
			if (REFUSED.has(res.status)) {
				if (res.status === 410) this.state = 'expired';
				this.message = await errorText(res);
				return;
			}
			const err = (await res
				.clone()
				.json()
				.catch(() => null)) as { error?: string; message?: string; outcomes?: Outcome[] } | null;
			if (res.status === 500 && err?.error === 'apply_interrupted') {
				// What each line did came with the answer.
				if (Array.isArray(err.outcomes)) this.outcomes = err.outcomes;
				this.state = 'interrupted';
				this.message = err.message || MESSAGES.apply_interrupted;
				return;
			}
			// A refusal of its own (`card_used`, `assistant_off`) keeps its sentence; anything
			// else is unclear, and the card says what happened.
			const refusal = res.status === 409 && err?.error ? await errorText(res) : null;
			await this.#readBack(refusal);
		} finally {
			this.busy = false;
		}
	}

	/**
	 * Read the card back and show where it stands, `refusal` as its message when there is one. A
	 * card still `applying` is read again every 2 seconds for up to a minute.
	 */
	async #readBack(refusal: string | null): Promise<void> {
		let waited = 0;
		for (;;) {
			let card: CardView;
			try {
				const res = await this.#call('GET', `/api/assistant/cards/${this.card.id}`);
				if (!res.ok) throw new Error(String(res.status));
				card = (await res.json()) as CardView;
			} catch {
				this.message = refusal ?? NOT_SURE;
				return;
			}
			this.state = card.state;
			this.outcomes = card.outcomes ?? [];
			if (card.state !== 'applying') break;
			if (waited >= POLL_FOR_MS) {
				this.message = STILL_RUNNING;
				return;
			}
			await this.#wait(POLL_MS);
			waited += POLL_MS;
		}
		if (refusal) this.message = refusal;
		// Still open: the request never reached the card, so nothing ran.
		else if (this.state === 'open' || this.state === 'asked') this.message = COULD_NOT_REACH;
		else if (this.state === 'done' || this.state === 'interrupted') this.message = READ_BACK;
	}
}
