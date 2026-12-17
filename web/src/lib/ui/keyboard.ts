/**
 * A phone's on-screen keyboard. iOS Safari and Chrome on Android shrink only the VISUAL viewport
 * for it: the layout viewport (the window, `innerHeight`, the frame of every `position: fixed`
 * piece) keeps the screen's height, so a piece fixed at the bottom sits behind the keyboard unless
 * it is lifted by what the keyboard covers. Fixed bars at the bottom (the phone's bottom bar,
 * `ActionBar`) hide while it is up, so the focused field is never under them; what stands at the
 * foot (the call strip, the Save bar) rides on the keyboard (`--keyboard-cover`).
 */
import { holdFlag } from './dialog-flag';

/** Up when the visual viewport is more than 150 px shorter than the window, and not zoomed in. */
export function keyboardUp(innerHeight: number, vv: { height: number; scale: number }): boolean {
	return vv.scale < 1.1 && innerHeight - vv.height > 150;
}

/** What the keyboard covers at the window's foot: the layout viewport below the visual one
 *  (as `ComposerSheet` reads it). Never below 0. */
export function keyboardCover(innerHeight: number, vv: { height: number; offsetTop: number }): number {
	return Math.max(0, Math.round(innerHeight - vv.height - vv.offsetTop));
}

/** The parts of `window` read here (a test passes its own). */
export type KeyboardWindow = {
	readonly innerHeight: number;
	readonly visualViewport: {
		readonly height: number;
		readonly offsetTop: number;
		readonly scale: number;
		addEventListener(type: 'resize' | 'scroll', listener: () => void): void;
		removeEventListener(type: 'resize' | 'scroll', listener: () => void): void;
	} | null;
};

const theWindow = (): KeyboardWindow | undefined => (typeof window === 'undefined' ? undefined : window);

/** Calls `onchange` with whether the keyboard is up and what it covers, once at the start (a
 *  piece mounted with the keyboard already up) and each time the visual viewport resizes or pans.
 *  Returns the way to stop. Use it in an `$effect`. */
export function watchKeyboard(onchange: (up: boolean, cover: number) => void, win: KeyboardWindow | undefined = theWindow()): () => void {
	const vv = win?.visualViewport;
	if (!win || !vv) return () => {};
	const check = () => {
		const up = keyboardUp(win.innerHeight, vv);
		onchange(up, up ? keyboardCover(win.innerHeight, vv) : 0);
	};
	check();
	vv.addEventListener('resize', check);
	vv.addEventListener('scroll', check);
	return () => {
		vv.removeEventListener('resize', check);
		vv.removeEventListener('scroll', check);
	};
}

type Root = Parameters<typeof holdFlag>[2] & { style?: Pick<CSSStyleDeclaration, 'setProperty' | 'removeProperty'> };

/**
 * `watchKeyboard`, and while the keyboard is up `html[data-keyboard]` with `--keyboard-cover` (what
 * it covers, in px) on `<html>`: the phone's bottom bar hides, and its room becomes the keyboard's
 * (tokens.css), so the call strip, an action bar, the Save bar and a toast stand right on the
 * keyboard, at the visible foot. Held by the bottom bar; returns the way to stop (which clears both).
 */
export function flagKeyboard(
	onchange: (up: boolean) => void,
	win: KeyboardWindow | undefined = theWindow(),
	root: Root | null = typeof document === 'undefined' ? null : document.documentElement
): () => void {
	let release: (() => void) | undefined;
	let shown: number | null = null;
	const cover = (px: number | null) => {
		if (px === shown) return;
		shown = px;
		if (px === null) root?.style?.removeProperty('--keyboard-cover');
		else root?.style?.setProperty('--keyboard-cover', `${px}px`);
	};
	const stop = watchKeyboard((up, px) => {
		if (up && !release) release = holdFlag('data-keyboard', '', root);
		else if (!up && release) {
			release();
			release = undefined;
		}
		cover(up ? px : null);
		onchange(up);
	}, win);
	return () => {
		stop();
		release?.();
		release = undefined;
		cover(null);
	};
}

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Tab and Shift+Tab go round inside `box` (review 13.4): a box that is not modal (the review
 * room's comment box, where the picture stays usable) still never sends the keyboard to the top
 * of the page. Use as the box's `onkeydown`.
 */
export function loopTab(event: KeyboardEvent, box: HTMLElement | null | undefined): void {
	if (event.key !== 'Tab' || !box) return;
	const all = Array.from(box.querySelectorAll<HTMLElement>(FOCUSABLE)).filter((el) => el.offsetParent !== null || el === document.activeElement);
	if (all.length === 0) return;
	const first = all[0];
	const last = all[all.length - 1];
	if (!event.shiftKey && document.activeElement === last) {
		event.preventDefault();
		first.focus();
	} else if (event.shiftKey && document.activeElement === first) {
		event.preventDefault();
		last.focus();
	}
}
