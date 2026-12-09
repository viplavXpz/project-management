/**
 * A row that scrolls sideways (the tab rows on a phone) says so: the edge with more to see fades
 * out, and the current item is scrolled into view, so a tab past the edge is never taken for
 * missing.
 *
 *   <nav class="ui-tabs__list" use:scrollHint> … </nav>
 *
 * Sets `data-more-left` / `data-more-right` on the element; `ui-kit.css` draws the fade.
 */
export function edges(el: { scrollLeft: number; scrollWidth: number; clientWidth: number }): { left: boolean; right: boolean } {
	const rest = el.scrollWidth - el.clientWidth - el.scrollLeft;
	return { left: el.scrollLeft > 1, right: rest > 1 };
}

/** How far to scroll a row so the item at `left` (from the row's start) sits in its middle; never before the start. */
export function centred(left: number, width: number, rowWidth: number): number {
	return Math.max(0, left - (rowWidth - width) / 2);
}

export function scrollHint(node: HTMLElement) {
	const mark = () => {
		const e = edges(node);
		node.toggleAttribute('data-more-left', e.left);
		node.toggleAttribute('data-more-right', e.right);
	};
	const current = node.querySelector<HTMLElement>('[aria-current="page"], [data-state="active"]');
	if (current && node.scrollWidth > node.clientWidth) {
		// Both lefts are measured from the same ancestor: their difference is the place in the row.
		// (Without the row's own left, the first item of a row that starts after a logo was pushed
		// half out of sight.)
		node.scrollLeft = centred(current.offsetLeft - node.offsetLeft, current.offsetWidth, node.clientWidth);
	}
	mark();
	node.addEventListener('scroll', mark, { passive: true });
	const sizes = new ResizeObserver(mark);
	sizes.observe(node);
	return {
		destroy() {
			node.removeEventListener('scroll', mark);
			sizes.disconnect();
		}
	};
}
