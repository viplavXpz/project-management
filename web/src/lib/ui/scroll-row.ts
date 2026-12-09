/**
 * A row that scrolls sideways on a phone (a tab row): it says when more is hidden at either edge,
 * and keeps the current item in view. The row draws the hint (`.ui-tabs__list` fades the edge
 * that hides something, from `data-more`).
 *
 * ```svelte
 * <nav class="ui-tabs__list" use:scrollRow={page.url.pathname}>…</nav>
 * ```
 *
 * The parameter is anything that changes when the current item does (the path), so the row
 * scrolls the new one into view.
 */

/** Room left beside an item brought into view, so the edge's fade (`--space-6`) never covers it. */
export const EDGE = 32;

/** Which edges hide part of the row: "start", "end", "both" or "" (all of it shows). */
export function hiddenEdges(scrollLeft: number, clientWidth: number, scrollWidth: number): '' | 'start' | 'end' | 'both' {
	// Browsers round the scroll position: a pixel either way is still the edge.
	const start = scrollLeft > 1;
	const end = scrollLeft + clientWidth < scrollWidth - 1;
	return start && end ? 'both' : start ? 'start' : end ? 'end' : '';
}

/** The scroll position that shows an item (its left and width inside the row) with `EDGE` beside
 *  it, moving as little as it can; the same position when the item already shows. */
export function scrollToShow(itemLeft: number, itemWidth: number, scrollLeft: number, clientWidth: number, scrollWidth: number): number {
	const max = Math.max(0, scrollWidth - clientWidth);
	let next = scrollLeft;
	if (itemLeft - EDGE < scrollLeft) next = itemLeft - EDGE;
	else if (itemLeft + itemWidth + EDGE > scrollLeft + clientWidth) next = itemLeft + itemWidth + EDGE - clientWidth;
	return Math.min(max, Math.max(0, next));
}

/** The action: marks the hidden edges in `data-more` and brings `[aria-current]` into view. */
export function scrollRow(node: HTMLElement, _current?: unknown) {
	const mark = () => {
		const more = hiddenEdges(node.scrollLeft, node.clientWidth, node.scrollWidth);
		if (more) node.dataset.more = more;
		else delete node.dataset.more;
	};
	const showCurrent = () => {
		const item = node.querySelector<HTMLElement>('[aria-current]');
		if (item) {
			const left = item.getBoundingClientRect().left - node.getBoundingClientRect().left + node.scrollLeft;
			node.scrollLeft = scrollToShow(left, item.offsetWidth, node.scrollLeft, node.clientWidth, node.scrollWidth);
		}
		mark();
	};
	// The row, and each item: a count that appears on a tab (Inbox) makes the row wider.
	const resized = new ResizeObserver(showCurrent);
	const watch = () => {
		resized.disconnect();
		resized.observe(node);
		for (const item of node.children) resized.observe(item);
	};
	node.addEventListener('scroll', mark, { passive: true });
	watch();
	showCurrent();
	return {
		update() {
			// After the new page's markup is in: the current item has moved.
			queueMicrotask(() => {
				watch();
				showCurrent();
			});
		},
		destroy() {
			resized.disconnect();
			node.removeEventListener('scroll', mark);
		}
	};
}
