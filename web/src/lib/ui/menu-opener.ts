/**
 * Where the focus goes back to after a dialog or popover that a menu item opened (sales crawl,
 * 22 Dec 2026): the item had the focus when the window opened, and is gone with its menu by the
 * time the window closes, so the focus fell to <body>. `Menu` notes its own button as an item is
 * chosen; `Dialog` and `Popover` give the focus to that button instead of the gone item.
 */

let last: { button: HTMLElement; at: number } | null = null;

/** How long after an item is chosen a window that opens counts as opened by it. */
const WITHIN_MS = 2_000;

/** `Menu`: an item of the menu whose button is `button` was chosen now. */
export function noteMenuChoice(button: HTMLElement | null, now = Date.now()): void {
	last = button ? { button, at: now } : null;
}

/**
 * The menu button to give the focus back to, for a window that opened while `focused` had the
 * focus: when that was an item of a menu chosen just now. Null otherwise.
 */
export function menuOpener(focused: Element | null | undefined, now = Date.now()): HTMLElement | null {
	if (!last || now - last.at > WITHIN_MS) return null;
	// The item itself, or nothing (the menu was already gone, and with it the focus).
	const nothing = !focused || (typeof document !== 'undefined' && focused === document.body);
	const inMenu = !!focused && typeof focused.closest === 'function' && !!focused.closest('[role="menu"], [role="menuitem"]');
	return nothing || inMenu ? last.button : null;
}
