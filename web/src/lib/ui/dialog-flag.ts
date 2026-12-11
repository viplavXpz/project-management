/**
 * Page flags on `<html>` that several pieces may hold at once, counted so the flag is cleared only
 * when the last holder lets go:
 * - `html[data-dialog-open]` (ruling R8): a dialog or a sheet is open (the More sheet, Find, every
 *   `Dialog`, a side panel's phone sheet), so what must not be pressed behind it (the phone's
 *   bottom bar) hides;
 * - `html[data-panel]`: a panel beside the page (a side panel, the Ask panel), so the page narrows;
 * - `html[data-keyboard]` (`flagKeyboard`, keyboard.ts): a phone's keyboard is up, so the bottom
 *   bar hides and its room goes.
 */
type Root = Pick<Element, 'setAttribute' | 'removeAttribute'>;

const held = new Map<Root, Map<string, number>>();

const docRoot = (): Root | null => (typeof document === 'undefined' ? null : document.documentElement);

/** Sets `name` on `root` while held; call the returned function (once or more) to let go. */
export function holdFlag(name: string, value = '', root: Root | null = docRoot()): () => void {
	if (!root) return () => {};
	const counts = held.get(root) ?? new Map<string, number>();
	held.set(root, counts);
	counts.set(name, (counts.get(name) ?? 0) + 1);
	root.setAttribute(name, value);
	let released = false;
	return () => {
		if (released) return;
		released = true;
		const left = (counts.get(name) ?? 1) - 1;
		if (left > 0) counts.set(name, left);
		else {
			counts.delete(name);
			root.removeAttribute(name);
		}
	};
}

/** Marks a dialog open; call the returned function (once or more) when it closes. */
export function markDialogOpen(root: Root | null = docRoot()): () => void {
	return holdFlag('data-dialog-open', '', root);
}

/** Marks a panel open beside the page (`html[data-panel="open"]`); call the returned function to close. */
export function markPanelOpen(root: Root | null = docRoot()): () => void {
	return holdFlag('data-panel', 'open', root);
}
