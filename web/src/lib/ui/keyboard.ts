/**
 * A phone's on-screen keyboard (it shrinks the visual viewport, not the layout one). Fixed bars
 * at the bottom (the phone's bottom bar, `ActionBar`) hide while it is up, so the focused field
 * is never under them.
 */

/** Up when the visual viewport is more than 150 px shorter than the window, and not zoomed in. */
export function keyboardUp(innerHeight: number, vv: { height: number; scale: number }): boolean {
	return vv.scale < 1.1 && innerHeight - vv.height > 150;
}

/** Calls `onchange` with whether the keyboard is up, each time the visual viewport resizes.
 *  Returns the way to stop. Use it in an `$effect`. */
export function watchKeyboard(onchange: (up: boolean) => void): () => void {
	const vv = typeof window === 'undefined' ? null : window.visualViewport;
	if (!vv) return () => {};
	const check = () => onchange(keyboardUp(window.innerHeight, vv));
	vv.addEventListener('resize', check);
	return () => vv.removeEventListener('resize', check);
}
