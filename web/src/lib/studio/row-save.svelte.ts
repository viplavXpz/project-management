/**
 * Saving one field of a plan's row: the new value shows at once, goes out in turn with the plan's
 * other changes, and gets a toast with Undo. A refused one shows the old value again with the
 * server's reason in `message`, which stays until the next change of this row.
 */
import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
import type { createQueue } from '$lib/ui/queue';
import { toast } from '$lib/ui/toast.svelte';

export interface FieldSave<T> {
	/** The call. `null`: the person went back (a question they said no to), so nothing happened. */
	send: (value: T) => Promise<Response | null>;
	done: string | ((value: T) => string);
	/** Offer Undo; not when the change took the plan back from the client (it would not give it back). */
	undo: boolean;
	/** The sentence of a refusal, when the reason alone does not say what was refused. */
	refused?: (reason: string, value: T) => string;
}

export type Outcome = 'ok' | 'refused' | 'given_up';

export function createRowSave(queue: ReturnType<typeof createQueue>) {
	const mutator = createMutator();
	const shown = $state<Record<string, unknown>>({});
	const turns: Record<string, number> = {};
	let message = $state('');

	async function save<T>(field: string, next: T, before: T, o: FieldSave<T>, undoing = false): Promise<Outcome> {
		message = '';
		const turn = (turns[field] = (turns[field] ?? 0) + 1);
		shown[field] = next;
		let givenUp = false;
		const result = await queue(() =>
			mutator.run(async () => {
				const res = await o.send(next);
				givenUp = res === null;
				return res ?? new Response('{}', { status: 422 });
			})
		);
		// A newer change of the same field is already the one on screen.
		if (turns[field] === turn) delete shown[field];
		if (givenUp) return 'given_up';
		if (result.status === 'ok') {
			const words = undoing ? 'Undone' : typeof o.done === 'function' ? o.done(next) : o.done;
			toast(words, { undo: undoing || !o.undo ? undefined : () => void save(field, before, next, o, true) });
			return 'ok';
		}
		const reason = messageOf(result);
		message = o.refused ? o.refused(reason, next) : reason;
		return 'refused';
	}

	return {
		save,
		/** The value on its way, else the page's. */
		now<T>(field: string, page: T): T {
			return field in shown ? (shown[field] as T) : page;
		},
		get message() {
			return message;
		},
		say(text: string) {
			message = text;
		}
	};
}
