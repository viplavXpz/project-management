/**
 * A phone's on-screen keyboard (it shrinks the visual viewport, not the layout one). Fixed bars
 * at the bottom (the phone's bottom bar, `ActionBar`) hide while it is up, so the focused field
 * is never under them.
 */
import { holdFlag } from './dialog-flag';

/** Up when the visual viewport is more than 150 px shorter than the window, and not zoomed in. */
export function keyboardUp(innerHeight: number, vv: { height: number; scale: number }): boolean {
	return vv.scale < 1.1 && innerHeight - vv.height > 150;
}

/** The parts of `window` read here (a test passes its own). */
export type KeyboardWindow = {
	readonly innerHeight: number;
	readonly visualViewport: {
		readonly height: number;
		readonly scale: number;
		addEventListener(type: 'resize', listener: () => void): void;
		removeEventListener(type: 'resize', listener: () => void): void;
	} | null;
};

const theWindow = (): KeyboardWindow | undefined => (typeof window === 'undefined' ? undefined : window);

/** Calls `onchange` with whether the keyboard is up, each time the visual viewport resizes.
 *  Returns the way to stop. Use it in an `$effect`. */
export function watchKeyboard(onchange: (up: boolean) => void, win: KeyboardWindow | undefined = theWindow()): () => void {
	const vv = win?.visualViewport;
	if (!win || !vv) return () => {};
	const check = () => onchange(keyboardUp(win.innerHeight, vv));
	vv.addEventListener('resize', check);
	return () => vv.removeEventListener('resize', check);
}

/**
 * `watchKeyboard`, and `html[data-keyboard]` while the keyboard is up: the phone's bottom bar
 * hides then, so its room goes too (`--bottom-bar-space` is 0, tokens.css), and what stands on it
 * (the call strip, an action bar, the Save bar, a toast) comes down to the visible foot. Held by
 * the bottom bar; returns the way to stop (which clears the flag).
 */
export function flagKeyboard(
	onchange: (up: boolean) => void,
	win: KeyboardWindow | undefined = theWindow(),
	root: Parameters<typeof holdFlag>[2] = typeof document === 'undefined' ? null : document.documentElement
): () => void {
	let release: (() => void) | undefined;
	const stop = watchKeyboard((up) => {
		if (up && !release) release = holdFlag('data-keyboard', '', root);
		else if (!up && release) {
			release();
			release = undefined;
		}
		onchange(up);
	}, win);
	return () => {
		stop();
		release?.();
		release = undefined;
	};
}
