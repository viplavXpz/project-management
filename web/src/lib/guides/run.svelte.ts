/**
 * The walk-through runner: which walk-through is on screen, which step, and the element that step
 * points at. Started by id (from the Help lists or the helper's chat); drawn by `Overlay.svelte`.
 *
 * No `$app/*` here, so the unit tests run it in Node (vitest compiles the runes with the Svelte
 * plugin, see `vitest.config.ts`). Page changes are the overlay's job; this only reads
 * `document` and `location`.
 */
import { GUIDES } from './catalogue';
import type { GuideDef, GuideStep } from './types';

/** How long a step looks for its target before the note says it is not on the screen. */
export const MISSING_AFTER_MS = 2000;
/** How often a step looks for its target (it may come late, move, or a page may change). */
const POLL_MS = 250;

/** The bits of a key event the runner reads. */
export type GuideKey = Pick<KeyboardEvent, 'key'>;

export class GuideRun {
	/** The id of the walk-through on screen, if any. */
	active = $state<string | null>(null);
	/** The index of the step on screen. */
	step = $state(0);
	/** The element the step points at, once found. */
	target = $state.raw<Element | null>(null);
	/** The step's target has not been found for `MISSING_AFTER_MS`. */
	missing = $state(false);

	#catalogue: GuideDef[];
	#timer: ReturnType<typeof setInterval> | null = null;
	#since = 0;
	/** The address the 2 s count started on. */
	#seen = '';
	/** The address the step's target was found on (for `waitFor: 'navigation'`). */
	#path = '';
	#clicked: Element | null = null;
	#returnFocus: HTMLElement | null = null;
	/** A page is loading (a navigation has not finished): no target is missing meanwhile. */
	#loading = false;

	constructor(catalogue: GuideDef[]) {
		this.#catalogue = catalogue;
	}

	/** The walk-through on screen. */
	get guide(): GuideDef | null {
		return this.#catalogue.find((g) => g.id === this.active) ?? null;
	}
	/** The step on screen. */
	get current(): GuideStep | null {
		return this.guide?.steps[this.step] ?? null;
	}
	/** How many steps the walk-through has. */
	get count(): number {
		return this.guide?.steps.length ?? 0;
	}
	/** The step on screen is the last one (its button says Done). */
	get last(): boolean {
		return this.count > 0 && this.step === this.count - 1;
	}

	/** Every walk-through. */
	list(): GuideDef[] {
		return this.#catalogue;
	}

	/** Start the walk-through `id`; false (and nothing starts) for an unknown id or one with no steps. */
	start(id: string): boolean {
		const guide = this.#catalogue.find((g) => g.id === id);
		if (!guide || guide.steps.length === 0) return false;
		// Starting another while one is on screen keeps the first place focus came from.
		if (!this.active) {
			const focused = typeof document === 'undefined' ? null : document.activeElement;
			this.#returnFocus = focused && 'focus' in focused ? (focused as HTMLElement) : null;
		}
		this.active = guide.id;
		this.#go(0);
		return true;
	}

	/** The next step, or the end after the last (Done). */
	next(): void {
		if (!this.active) return;
		if (this.last) this.stop();
		else this.#go(this.step + 1);
	}

	/** The step before; nothing on the first. */
	back(): void {
		if (this.active && this.step > 0) this.#go(this.step - 1);
	}

	/** End the walk-through and give focus back to where it was. */
	stop(): void {
		if (!this.active) return;
		this.#halt();
		this.active = null;
		this.step = 0;
		this.target = null;
		this.missing = false;
		const back = this.#returnFocus;
		this.#returnFocus = null;
		if (back?.isConnected) back.focus();
	}

	/** A key pressed while a walk-through is on screen. True when it was used (Escape ends it). */
	onKey(e: GuideKey): boolean {
		if (!this.active || e.key !== 'Escape') return false;
		this.stop();
		return true;
	}

	/**
	 * Whether a page is loading (the overlay tells it from SvelteKit's `navigating`). On a slow
	 * server the address and the page change only when the load ends, so while one is loading the
	 * step's target is never "not on your screen", and once it has loaded the target gets its full
	 * 2 s from then.
	 */
	pageLoading(on: boolean): void {
		if (this.#loading === on) return;
		this.#loading = on;
		this.#since = Date.now();
		this.#seen = here();
		if (on) this.missing = false;
	}

	/**
	 * Listen for Escape on `target` (the window) in the capture phase, before anything on the page.
	 * While a walk-through is on screen Escape ends only the walk-through: an open dialog, menu or
	 * combobox never sees it. Returns the function that stops listening.
	 */
	listen(target: EventTarget): () => void {
		const onkeydown = (e: Event) => {
			if (!this.onKey(e as KeyboardEvent)) return;
			e.preventDefault();
			e.stopImmediatePropagation();
		};
		target.addEventListener('keydown', onkeydown, { capture: true });
		return () => target.removeEventListener('keydown', onkeydown, { capture: true });
	}

	#go(index: number): void {
		this.#halt();
		this.step = index;
		this.target = null;
		this.missing = false;
		this.#since = Date.now();
		this.#seen = here();
		this.#path = '';
		this.#look();
		this.#timer = setInterval(() => this.#look(), POLL_MS);
		if (this.current?.waitFor === 'click') this.#watchPress(this.current.target);
	}

	#halt(): void {
		if (this.#timer) clearInterval(this.#timer);
		this.#timer = null;
		this.#unwatchClick();
		this.#unwatchPress?.();
		this.#unwatchPress = null;
	}

	#unwatchPress: (() => void) | null = null;

	/**
	 * A press of the step's target anywhere in it, seen on the document before the page handles
	 * it, so a press that comes before the runner has looked again (the target only just drawn)
	 * still moves the walk-through on.
	 */
	#watchPress(target: string): void {
		if (typeof document === 'undefined' || typeof document.addEventListener !== 'function') return;
		const onpress = (e: Event) => {
			const at = e.target as Element | null;
			if (typeof at?.closest === 'function' && at.closest(`[data-guide="${target}"]`)) this.next();
		};
		document.addEventListener('click', onpress, { capture: true });
		this.#unwatchPress = () => document.removeEventListener('click', onpress, { capture: true });
	}

	/** Find the target; move on by itself when the step waits for a page change that happened. */
	#look(): void {
		const step = this.current;
		if (!step) return;
		// The page change counts only from the step's own page (the one its target was found on),
		// so the overlay taking the person to that page does not skip the step.
		if (step.waitFor === 'navigation' && this.#path && here() !== this.#path) {
			this.next();
			return;
		}
		// A page still loading, or a new address, gives the target its full 2 s again.
		if (this.#loading) this.#since = Date.now();
		if (here() !== this.#seen) {
			this.#seen = here();
			this.#since = Date.now();
		}
		const el = typeof document === 'undefined' ? null : document.querySelector(`[data-guide="${step.target}"]`);
		// In the page but not drawn (display: none, hidden for this role or on a phone) is not found.
		const found = el && shown(el) ? el : null;
		if (found && !this.#path) this.#path = here();
		if (found !== this.target) {
			this.target = found;
			if (step.waitFor === 'click') this.#watchClick(found);
		}
		this.missing = !found && Date.now() - this.#since >= MISSING_AFTER_MS;
	}

	#onClick = () => this.next();

	#watchClick(el: Element | null): void {
		this.#unwatchClick();
		if (!el) return;
		el.addEventListener('click', this.#onClick);
		this.#clicked = el;
	}

	#unwatchClick(): void {
		this.#clicked?.removeEventListener('click', this.#onClick);
		this.#clicked = null;
	}
}

/** The element is drawn: it has boxes (not `display: none` itself or inside), and is not `visibility: hidden`. */
function shown(el: Element): boolean {
	if (el.getClientRects().length === 0) return false;
	return typeof el.checkVisibility === 'function' ? el.checkVisibility({ visibilityProperty: true }) : true;
}

function here(): string {
	return typeof location === 'undefined' ? '' : location.pathname;
}

/** A runner over `catalogue` (the tests pass their own walk-throughs). */
export function createGuides(catalogue: GuideDef[] = GUIDES): GuideRun {
	return new GuideRun(catalogue);
}

/** The app's one runner. */
export const guides = createGuides();

/** A step's page pattern ('/projects/[id]') against a SvelteKit route id ('/(app)/projects/[id]'). */
export function routeMatches(pattern: string, routeId: string | null): boolean {
	if (!routeId) return false;
	const bare = routeId.replace(/\/\([^/)]+\)/g, '') || '/';
	return bare === pattern;
}

/** The address of a step's page, its `[param]`s filled from the current page; null if one is unknown. */
export function pathFor(pattern: string, params: Record<string, string | undefined>): string | null {
	let unknown = false;
	const path = pattern.replace(/\[([^\]]+)\]/g, (_, name: string) => {
		const v = params[name];
		if (!v) unknown = true;
		return encodeURIComponent(v ?? '');
	});
	return unknown ? null : path;
}
