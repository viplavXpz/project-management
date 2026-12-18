/**
 * One way to save anything. Every screen that writes goes through `mutator.run(...)`:
 *
 * - **Busy guard.** While one change runs, another returns `{ status: 'skipped' }`. Callers treat
 *   a skip as "not done" (never as success): nothing is cleared, nothing is closed.
 *   Buttons stay focusable while busy: use `aria-disabled={m.busy}` rather than `disabled`, so
 *   the focused button keeps focus (a disabled button drops it to the top of the page).
 * - **Network errors** become a plain sentence instead of a stuck button.
 * - **Error codes** become sentences through the shared error map (`errorText`).
 * - **Success** shows a toast and reloads the page's data (`invalidateAll`).
 * - **Stale-state refusals** (a 409, or a 422 that means "the page is out of date", such as
 *   `bad_order`) also reload the data, so the page shows what is true now.
 * - **Focus** goes back to the control that started the change, or, when that control is gone
 *   or disabled, to the title of its card or the heading of its section, instead of the top of
 *   the page. Focus is placed after the caller's own changes have rendered: put state changes
 *   that remove the trigger (closing a form, clearing a draft) in `onSettled`, which runs
 *   before focus is restored; changes made right after `await run(...)` are also waited for.
 *
 * One mutator per page (`provideMutator()` in the page, `useMutator()` in its parts), so two
 * parts of the page never save over each other.
 */
import { getContext, setContext, tick, untrack } from 'svelte';
import { invalidateAll } from '$app/navigation';
import { errorText } from '$lib/admin/errors';
import { newIdempotencyKey, withIdempotencyKey } from '$lib/api/idempotency';
import { reloadsSettled } from '$lib/live/reloads';
import { dismissDone, toast } from './toast.svelte';

export const NETWORK_ERROR = 'We could not reach the server. Check your connection and try again.';
/** A change the person confirmed in a dialog, then skipped because another save was still running. */
export const SKIPPED_AFTER_CONFIRM = 'Another change was still being saved, so this was not done. Try again.';

/** 422 codes that mean "what you saw is out of date": reload the page's data after showing them. */
const STALE_422 = new Set([
	'bad_order',
	'request_stale',
	'planned_end_after_new_date',
	'plan_sent',
	'date_locked',
	'not_agreed',
	'has_tasks',
	'milestone_done',
	'delivery_exists',
	'plan_not_confirmed',
	'plan_changed',
	// 0125-0128: a delay was decided, the project paused or resumed, or a round sent meanwhile.
	'not_suggested',
	'date_change_pending',
	'needs_client',
	'paused',
	'already_paused',
	'not_paused',
	'round_mode_locked',
	// Plan 4 review: the state moved under the page (a colleague sent, approved or shared).
	'batch_changed',
	'not_current_review',
	'review_approved',
	'client_reviewing',
	'extra_round_pending'
]);

export type MutateResult<T = unknown> =
	| { status: 'ok'; data: T | null; res: Response }
	| { status: 'error'; message: string; code: string | null; res: Response | null }
	| { status: 'skipped' };

export interface MutateOptions<T> {
	/** Toast on success (a function gets the parsed response body, or null). */
	done?: string | ((data: T | null) => string);
	/** Puts an Undo in the toast: the call that makes the opposite change. Only for changes that
	 *  nobody at the client is told about and that can be reversed (docs/ui-components.md). */
	undo?: () => Promise<Response>;
	/** How long the toast stays, in ms (default 8 s with Undo, 4 s without). */
	toastMs?: number;
	/** Per-screen wording for error codes. */
	messages?: Record<string, string>;
	/** Reload the page's data after success (default true). */
	invalidate?: boolean;
	/** Runs after success, before the reload (for example clearing an input). A failure in it
	 *  never turns the saved change into an error. */
	onOk?: (data: T | null) => void | Promise<void>;
	/** Runs once the change is settled (saved, refused or failed, never for a skip), before focus
	 *  is restored: the place for state changes that remove the trigger. */
	onSettled?: (result: MutateResult<T>) => void;
	/** The control that started the change (default: whatever has focus when `run` starts). */
	trigger?: HTMLElement | null;
	/** Where focus goes when the trigger is gone (default: the heading of its card or section). */
	fallback?: () => HTMLElement | null | undefined;
}

export interface Mutator {
	readonly busy: boolean;
	run<T = unknown>(call: () => Promise<Response>, options?: MutateOptions<T>): Promise<MutateResult<T>>;
}

/** Whether a refusal says the page is out of date. */
export function isStale(status: number, code: string | null): boolean {
	if (status === 409 || status === 404) return true;
	return status === 422 && !!code && STALE_422.has(code);
}

const HOMES = 'li, article, form, section, [role="dialog"], main';

/** The places focus can go back to, nearest first: the trigger, then its card, section and main. */
function focusChain(trigger: HTMLElement | null): HTMLElement[] {
	const chain: HTMLElement[] = [];
	let el: HTMLElement | null = trigger;
	if (el) chain.push(el);
	while (el) {
		el = el.parentElement?.closest<HTMLElement>(HOMES) ?? null;
		if (el) chain.push(el);
	}
	return chain;
}

function usable(el: HTMLElement): boolean {
	return el.isConnected && !(el as HTMLButtonElement).disabled && el.getClientRects().length > 0;
}

/** Focus a card or section by its title (`data-focus-title`) or heading (made focusable for the
 *  purpose), or itself. */
function focusHome(home: HTMLElement) {
	const heading = home.tagName === 'MAIN'
		? home.querySelector<HTMLElement>('h1')
		: (home.querySelector<HTMLElement>(':scope [data-focus-title]') ??
			home.querySelector<HTMLElement>('h1, h2, h3, h4, legend'));
	const target = heading ?? home;
	if (!target.hasAttribute('tabindex') && target.tabIndex < 0) target.setAttribute('tabindex', '-1');
	target.focus({ preventScroll: false });
}

/** Put focus back where the person was, unless they have already moved on. */
async function restoreFocus(chain: HTMLElement[], fallback?: () => HTMLElement | null | undefined) {
	await tick();
	// The caller may still change the page right after `await run(...)` (closing a form, say):
	// let that render too before deciding where focus goes.
	await new Promise((resolve) => setTimeout(resolve, 0));
	await tick();
	const active = document.activeElement as HTMLElement | null;
	const trigger = chain[0];
	if (trigger && active === trigger && usable(trigger)) return;
	// Focus is somewhere else on purpose (the person clicked or tabbed on): leave it there.
	if (active && active !== document.body && active.isConnected && !chain.includes(active)) return;
	if (trigger && usable(trigger)) {
		trigger.focus({ preventScroll: true });
		return;
	}
	const preferred = fallback?.();
	if (preferred?.isConnected) return focusHome(preferred);
	const home = chain.slice(1).find((el) => el.isConnected);
	if (home) focusHome(home);
}

let stopKeeping = () => {};

/**
 * A live hint can overtake the save's own reload: `invalidateAll` then settles before the new data
 * is on the page, and the control that just got the focus goes away a moment later. For a few
 * seconds a focus that falls to the body that way goes to the card or section it was in.
 */
function keepFocus(fallback?: () => HTMLElement | null | undefined) {
	stopKeeping();
	let last = focusChain(document.activeElement as HTMLElement | null);
	const into = (e: FocusEvent) => {
		last = focusChain(e.target as HTMLElement);
	};
	const out = () => {
		setTimeout(() => {
			// A click on an empty place leaves the control as it was: that is the person's choice.
			if (document.activeElement !== document.body || !last[0] || usable(last[0])) return;
			const preferred = fallback?.();
			const home = preferred?.isConnected ? preferred : last.slice(1).find((el) => el.isConnected);
			if (home) focusHome(home);
		}, 0);
	};
	document.addEventListener('focusin', into);
	document.addEventListener('focusout', out);
	const timer = setTimeout(() => stopKeeping(), 5000);
	stopKeeping = () => {
		clearTimeout(timer);
		document.removeEventListener('focusin', into);
		document.removeEventListener('focusout', out);
		stopKeeping = () => {};
	};
}

export function createMutator(): Mutator {
	let busy = $state(false);

	async function run<T>(
		call: () => Promise<Response>,
		options: MutateOptions<T> = {}
	): Promise<MutateResult<T>> {
		if (untrack(() => busy)) return { status: 'skipped' };
		busy = true;
		const trigger =
			options.trigger ?? (typeof document !== 'undefined' ? (document.activeElement as HTMLElement | null) : null);
		const chain = focusChain(trigger && trigger !== document.body ? trigger : null);
		let result: MutateResult<T> = { status: 'error', message: NETWORK_ERROR, code: null, res: null };
		try {
			result = await attempt(call, options);
			return result;
		} finally {
			busy = false;
			try {
				options.onSettled?.(result);
			} catch {
				// A failure in the caller's bookkeeping never hides the result.
			}
			void restoreFocus(chain, options.fallback).then(() => keepFocus(options.fallback));
		}
	}

	async function attempt<T>(call: () => Promise<Response>, options: MutateOptions<T>): Promise<MutateResult<T>> {
		let res: Response;
		try {
			// One key per click: the API answers a repeat of it with the first answer (RACE-6).
			res = await withIdempotencyKey(newIdempotencyKey(), call);
		} catch {
			return { status: 'error', message: NETWORK_ERROR, code: null, res: null };
		}
		if (res.ok) {
			let data: T | null = null;
			if (res.status !== 204) {
				try {
					data = (await res.json()) as T;
				} catch {
					data = null;
				}
			}
			try {
				await options.onOk?.(data);
			} catch {
				// The change is saved: a failure in the follow-up (a navigation, say) is not an error.
			}
			const done = typeof options.done === 'function' ? options.done(data) : options.done;
			const undo = options.undo;
			if (done) toast(done, { ...(undo ? { undo: () => void runUndo(undo, options.messages) } : {}), ...(options.toastMs ? { ms: options.toastMs } : {}) });
			if (options.invalidate !== false) await reload();
			return { status: 'ok', data, res };
		}
		let code: string | null = null;
		try {
			code = ((await res.clone().json()) as { error?: string })?.error ?? null;
		} catch {
			code = null;
		}
		const message = await errorText(res.clone(), options.messages);
		dismissDone();
		if (isStale(res.status, code)) await reload();
		return { status: 'error', message, code, res };
	}

	return {
		get busy() {
			return busy;
		},
		run
	};
}

/** Undo has its own mutator: it is never skipped because another save runs. */
async function runUndo(call: () => Promise<Response>, messages?: Record<string, string>) {
	const result = await createMutator().run(call, { done: 'Undone', messages });
	if (result.status === 'error') toast(result.message, 'error');
}

/** Reload the page's data; a failed reload never turns a saved change into an error. */
async function reload() {
	try {
		await invalidateAll();
	} catch {
		// The data stays as it was; the next navigation loads it again.
	}
	// A live hint's reload that started meanwhile overtakes this one, and SvelteKit drops the result
	// of the one overtaken: wait for the live one, so the caller goes on with the new data on the page.
	await reloadsSettled();
}

const KEY = Symbol('mutator');

/** Make one mutator for this page and its parts. */
export function provideMutator(): Mutator {
	return setContext(KEY, createMutator());
}

/** The page's mutator (or a new one when the component is used on its own). */
export function useMutator(): Mutator {
	return getContext<Mutator | undefined>(KEY) ?? createMutator();
}

/**
 * The message to show for a result ('' for success). A skip is '' too, except for a change the
 * person confirmed in a dialog (`confirmed`): then it says the change was not done, instead of
 * the dialog closing with nothing happening.
 */
export function messageOf(result: MutateResult, { confirmed = false }: { confirmed?: boolean } = {}): string {
	if (result.status === 'skipped') return confirmed ? SKIPPED_AFTER_CONFIRM : '';
	return result.status === 'error' ? result.message : '';
}

function same(a: unknown, b: unknown): boolean {
	if (Array.isArray(a) && Array.isArray(b)) {
		return a.length === b.length && [...a].sort().every((x, i) => Object.is(x, [...b].sort()[i]));
	}
	return Object.is(a, b);
}

/**
 * A local, editable copy of some server fields. When new server data arrives, each field the
 * person has not touched (still equal to the value it was copied from) follows the server; a
 * field they changed keeps their edit. `changed()` lists only the fields that differ from the
 * server now, so a PATCH sends nothing it did not mean to change.
 */
export function fieldCopy<T extends Record<string, unknown>>(server: () => T) {
	let base: T = untrack(() => ({ ...server() }));
	const draft = $state<T>({ ...base });

	$effect.pre(() => {
		const next = { ...server() };
		untrack(() => {
			for (const key of Object.keys(next) as (keyof T)[]) {
				if (same(draft[key], base[key])) draft[key] = next[key];
			}
			base = next;
		});
	});

	return {
		/** The editable values (bind to these). */
		draft,
		/** The fields whose value differs from the server's now. */
		changed(): Partial<T> {
			const now = server();
			const out: Partial<T> = {};
			for (const key of Object.keys(now) as (keyof T)[]) {
				if (!same(draft[key], now[key])) out[key] = draft[key];
			}
			return out;
		},
		/** Whether any field differs from the server. */
		get dirty(): boolean {
			const now = server();
			return (Object.keys(now) as (keyof T)[]).some((key) => !same(draft[key], now[key]));
		},
		/**
		 * The server took `sent`: call it from `onOk`, before the page reloads. The reload then
		 * gives these fields the server's value (a trimmed name shows trimmed), except one edited
		 * again meanwhile, even back to what it was before the save.
		 */
		saved(sent: Partial<T>) {
			base = { ...base, ...sent };
		},
		/** Put fields back to the server's values (all of them when no keys are given). */
		reset(keys?: (keyof T)[]) {
			const now = untrack(server);
			for (const key of keys ?? (Object.keys(now) as (keyof T)[])) draft[key] = now[key];
		}
	};
}
