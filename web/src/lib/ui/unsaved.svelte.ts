/**
 * The one "unsaved changes" guard of the app (review 15 Dec, items 1.1 and 5.4). Modelled on the
 * plan editor's "Close without saving?": typed work is never thrown away without a question.
 *
 * - A box, form or settings page that holds unsaved work says so with `useUnsaved(() => dirty)`
 *   (during component set-up; it lets go when the component goes). While any of them is dirty:
 *   an in-app link, Find, Back or Forward asks "Leave without saving?"; a reload, closing the tab
 *   or a link out of the app gets the browser's own "Leave site?" question.
 * - `SaveBar` does this for every settings page with a Save bar; `Dialog` for a dialog given
 *   `dirty` (Escape asks "Close without saving?" first).
 * - Back (the browser's button, Alt+Left, a phone's back gesture) with a dialog or sheet open
 *   closes that dialog, the way Escape does, instead of leaving the page (5.4).
 *
 * The root layout installs the one listener (`installUnsavedGuard`). Other lanes: do not build
 * your own `beforeNavigate` question; call `useUnsaved`.
 *
 * ```svelte
 * <script>
 *   let note = $state('');
 *   useUnsaved(() => note.trim() !== '', 'Your note is not saved yet.');
 * </script>
 * ```
 */
import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
import { confirmAction } from './confirm.svelte';

interface Source {
	dirty: () => boolean;
	/** The question's sentence: what is not saved ("Your note is not saved yet."). */
	body?: string;
}

const sources = new Set<Source>();

/** Hold `dirty` as unsaved work until the returned function is called. For code outside a component. */
export function holdUnsaved(dirty: () => boolean, body?: string): () => void {
	const s: Source = { dirty, body };
	sources.add(s);
	return () => void sources.delete(s);
}

/** This component holds unsaved work while `dirty()` is true. Call it during component set-up. */
export function useUnsaved(dirty: () => boolean, body?: string): void {
	$effect(() => holdUnsaved(dirty, body));
}

/** The first holder with unsaved work now, if any. */
function unsaved(): Source | undefined {
	for (const s of sources) {
		try {
			if (s.dirty()) return s;
		} catch {
			// A holder that cannot answer holds nothing.
		}
	}
	return undefined;
}

/** True while anything on the page holds unsaved work. */
export function hasUnsaved(): boolean {
	return unsaved() !== undefined;
}

/** "Close without saving?": the question before a dialog with typed text closes. */
export function askToClose(body = 'What you typed here is not saved yet.'): Promise<boolean> {
	return confirmAction({
		title: 'Close without saving?',
		body,
		confirmLabel: 'Close without saving',
		cancelLabel: 'Keep editing',
		danger: true
	});
}

/** "Leave without saving?": the question before the page is left with unsaved work. */
export function askToLeave(body = 'What you typed here is not saved yet.'): Promise<boolean> {
	return confirmAction({
		title: 'Leave without saving?',
		body,
		confirmLabel: 'Leave without saving',
		cancelLabel: 'Keep editing',
		danger: true
	});
}

/** A dialog or sheet is open (`html[data-dialog-open]`, held by Dialog, More, Find, a phone sheet). */
function dialogOpen(): boolean {
	return typeof document !== 'undefined' && document.documentElement.hasAttribute('data-dialog-open');
}

/** Close the open dialog the way Escape does (so a dialog that asks first still asks). */
function closeOpenDialog() {
	const at = (document.activeElement as HTMLElement | null) ?? document.body;
	at.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true }));
}

let leaving = false;
let asking = false;

/** The one listener; the root layout calls it once, during its set-up. */
export function installUnsavedGuard(): void {
	afterNavigate(() => {
		leaving = false;
	});

	beforeNavigate((nav) => {
		if (leaving) return;
		// 5.4: Back with a dialog open closes the dialog; the page stays.
		if (nav.type === 'popstate' && !nav.shallow && dialogOpen()) {
			nav.cancel();
			closeOpenDialog();
			return;
		}
		if (nav.shallow) return;
		const held = unsaved();
		if (!held) return;
		// Reload or closing the tab: the browser asks its own question.
		if (nav.type === 'leave') return nav.cancel();
		const to = nav.to?.url;
		nav.cancel();
		if (!to || asking) return;
		const delta = nav.type === 'popstate' ? nav.delta : 0;
		const external = nav.willUnload;
		asking = true;
		void askToLeave(held.body)
			.then((ok) => {
				if (!ok) return;
				leaving = true;
				if (external) return void window.location.assign(to);
				if (delta) return void history.go(delta);
				void goto(to).catch(() => window.location.assign(to));
			})
			.finally(() => (asking = false));
	});
}
