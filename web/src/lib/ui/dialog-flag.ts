/**
 * `html[data-dialog-open]` (ruling R8): set while a dialog or a sheet is open (the More sheet,
 * Find, and from Task S5 every `Dialog`), so what must not be pressed behind it (the phone's
 * bottom bar) can hide. Counted, so two open at once clear it only when both have closed.
 */
type Root = Pick<Element, 'setAttribute' | 'removeAttribute'>;

const open = new Map<Root, number>();

/** Marks a dialog open; call the returned function (once or more) when it closes. */
export function markDialogOpen(root: Root | null = typeof document === 'undefined' ? null : document.documentElement): () => void {
	if (!root) return () => {};
	open.set(root, (open.get(root) ?? 0) + 1);
	root.setAttribute('data-dialog-open', '');
	let released = false;
	return () => {
		if (released) return;
		released = true;
		const left = (open.get(root) ?? 1) - 1;
		if (left > 0) open.set(root, left);
		else {
			open.delete(root);
			root.removeAttribute('data-dialog-open');
		}
	};
}
