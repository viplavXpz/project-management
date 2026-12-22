/**
 * Saving a cell: shown at once, put back with the server's sentence if it refuses, and a toast
 * with Undo (a second, opposite save, so the history shows both).
 *
 * The page gives `write` (the endpoint call; it throws an Error whose message is the sentence to
 * show) and `apply` (changes the row on screen: `Rows.patch`). Nothing here knows the endpoints.
 */
import { toast as kitToast, type ToastOptions } from '../../toast.svelte';

export interface SaveRequest<V> {
	/** Which cell: the toast and the error line belong to it. */
	key: string;
	/** "Status" */
	label: string;
	before: V;
	after: V;
	/** The new value in words ("Call back"); the toast reads `Status: Call back`. */
	show: string;
	/** Put a value on the screen (the row's patch). */
	apply: (value: V) => void;
	/** Send a value to the server. Throws `Error(sentence)` when refused. */
	write: (value: V) => Promise<void>;
	/** The old value in words, for the undo toast. */
	showBefore?: string;
}

/** A save the person called off (a question answered "no"): the cell goes back, with no error
 *  and no toast. */
export class Declined extends Error {
	readonly declined = true;
	constructor() {
		super('Not changed');
	}
}

/** Called off by the person, not refused (`Declined`, or anything marked so). */
export function isDeclined(e: unknown): boolean {
	return e instanceof Declined || (typeof e === 'object' && e !== null && (e as { declined?: unknown }).declined === true);
}

export type ToastFn = (text: string, how?: 'error' | 'ok' | ToastOptions) => void;

export class Saves {
	/** Cells being saved now (`key`s): the cell says "Saving" and ignores another edit. */
	pending = $state<Record<string, true>>({});
	/** The last refusal per cell, in the server's words, shown beside the cell until it is edited again. */
	errors = $state<Record<string, string>>({});

	private toast: ToastFn;

	constructor(toast: ToastFn = kitToast as ToastFn) {
		this.toast = toast;
	}

	isPending(key: string): boolean {
		return !!this.pending[key];
	}

	clearError(key: string): void {
		if (this.errors[key]) {
			const next = { ...this.errors };
			delete next[key];
			this.errors = next;
		}
	}

	/** A second edit of a cell that is still saving waits for the first and is then sent (never dropped). */
	private chains = new Map<string, Promise<unknown>>();

	/** Returns true when the server took it. */
	save<V>(req: SaveRequest<V>): Promise<boolean> {
		// A save of a field with another save still on its way waits its turn; with none, it starts
		// now, so the change is on screen at once (not a tick later).
		const before = this.chains.get(req.key);
		const run = before ? before.then(() => this.run(req)) : this.run(req);
		this.chains.set(req.key, run.catch(() => {}));
		return run;
	}

	private async run<V>(req: SaveRequest<V>): Promise<boolean> {
		this.clearError(req.key);
		this.pending = { ...this.pending, [req.key]: true };
		req.apply(req.after);
		try {
			await req.write(req.after);
		} catch (e) {
			req.apply(req.before);
			if (isDeclined(e)) {
				this.release(req.key);
				return false;
			}
			const sentence = e instanceof Error && e.message ? e.message : 'That could not be saved. Try again.';
			this.errors = { ...this.errors, [req.key]: sentence };
			this.toast(`${req.label} was not changed. ${sentence}`, 'error');
			this.release(req.key);
			return false;
		}
		this.release(req.key);
		this.toast(`${req.label}: ${req.show}`, { undo: () => void this.undo(req) });
		return true;
	}

	/** The opposite save: the value before goes back to the screen and to the server. */
	async undo<V>(req: SaveRequest<V>): Promise<boolean> {
		if (this.pending[req.key]) return false;
		this.pending = { ...this.pending, [req.key]: true };
		req.apply(req.before);
		try {
			await req.write(req.before);
		} catch (e) {
			req.apply(req.after);
			if (isDeclined(e)) {
				this.release(req.key);
				return false;
			}
			const sentence = e instanceof Error && e.message ? e.message : 'That could not be undone.';
			this.errors = { ...this.errors, [req.key]: sentence };
			this.toast(`${req.label} could not be put back. ${sentence}`, 'error');
			this.release(req.key);
			return false;
		}
		this.release(req.key);
		this.toast(`${req.label}: put back${req.showBefore ? ` to ${req.showBefore}` : ''}`);
		return true;
	}

	private release(key: string): void {
		const next = { ...this.pending };
		delete next[key];
		this.pending = next;
	}
}
