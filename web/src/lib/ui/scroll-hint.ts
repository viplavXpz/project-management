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

/** Which ends of a list that scrolls up and down have more to see. */
export function edgesY(el: { scrollTop: number; scrollHeight: number; clientHeight: number }): { top: boolean; bottom: boolean } {
	const rest = el.scrollHeight - el.clientHeight - el.scrollTop;
	return { top: el.scrollTop > 1, bottom: rest > 1 };
}

type Span = { top: number; bottom: number };

/** Where a box is against the visible part of its list: inside it, or cut off above or below. */
export function place(box: Span, view: Span): 'in' | 'above' | 'below' {
	if (box.top < view.top - 1) return 'above';
	if (box.bottom > view.bottom + 1) return 'below';
	return 'in';
}

/** Whether a box is drawn at all: an item in a folded group (`hidden`, `display: none`) has an
 *  empty box at the window's corner, which is neither above nor below anything (UI audit 23 Dec,
 *  no. 50: a folded Settings group's count put the "more above" pill over "Back to app"). */
export function drawn(box: { width: number; height: number }): boolean {
	return box.width > 0 || box.height > 0;
}

/** A group's heading at the cut edge with its first item cut off below it: shown alone, it would
 *  name nothing, so it is hidden until its first item is in view. */
export function orphaned(heading: Span, first: Span | null, view: Span): boolean {
	if (!first) return false;
	const headingShows = heading.bottom > view.top && heading.top < view.bottom;
	return headingShows && first.bottom > view.bottom + 1;
}

/**
 * A list that scrolls up and down (the sidebar's menu) says so, and never hides silently what
 * matters in it:
 * - `data-more-top` / `data-more-bottom` on the list while there is more to see that way (the
 *   owner draws a fade);
 * - `data-marked-above` / `data-marked-below` while an item with a count or mark (`[data-marked]`)
 *   is out of view that way (the owner draws a dot);
 * - the open item (`[aria-current="page"]`) is scrolled into view when it first shows, each
 *   time it changes, and when the list's height changes if it was in view before, `FADE` px clear
 *   of an edge, so the fade never covers it (the owner gives the
 *   list `scroll-padding-block` of the same, for a row reached by Tab);
 * - a heading marked `[data-keep-with-next]` (its group's first item is the first `li` after it)
 *   gets `data-orphan` while its first item is cut off below it.
 */
/** The fade's depth at a cut edge: the open row stops this far from it. */
export const FADE = 44;

export function scrollHintY(node: HTMLElement) {
	let current: Element | null = null;
	// Whether the open item was in view when last looked at: a change of height puts it back only
	// then (a menu the person scrolled away from it stays where they left it).
	let openWasIn = false;
	const mark = () => {
		const e = edgesY(node);
		node.toggleAttribute('data-more-top', e.top);
		node.toggleAttribute('data-more-bottom', e.bottom);
		const r = node.getBoundingClientRect();
		const view = { top: r.top, bottom: r.top + node.clientHeight };
		const open = node.querySelector('[aria-current="page"]');
		openWasIn = !!open && place(open.getBoundingClientRect(), view) === 'in';
		let above = false;
		let below = false;
		for (const el of node.querySelectorAll('[data-marked]')) {
			const b = el.getBoundingClientRect();
			if (!drawn(b)) continue;
			const p = place(b, view);
			above ||= p === 'above';
			below ||= p === 'below';
		}
		node.toggleAttribute('data-marked-above', above);
		node.toggleAttribute('data-marked-below', below);
		for (const h of node.querySelectorAll<HTMLElement>('[data-keep-with-next]')) {
			const first = h.nextElementSibling?.querySelector('li') ?? null;
			h.toggleAttribute('data-orphan', orphaned(h.getBoundingClientRect(), first?.getBoundingClientRect() ?? null, view));
		}
	};
	// `resized`: the list got shorter or longer (the window, or the foot under it: the setup block
	// drawn once its answer comes) and the open item, in view before, is put back the same way.
	const follow = (resized = false) => {
		const open = node.querySelector('[aria-current="page"]');
		if (open && (open !== current || (resized && openWasIn)) && node.scrollHeight > node.clientHeight) {
			const r = node.getBoundingClientRect();
			const b = open.getBoundingClientRect();
			// Only when it is out of view or under a fade (nothing moves under the person's pointer
			// otherwise), and only the list itself: the page behind stays where it is.
			const clear = { top: r.top + FADE, bottom: r.top + node.clientHeight - FADE };
			const p = place(b, clear);
			if (p === 'below') node.scrollTop += b.bottom - clear.bottom;
			else if (p === 'above' && node.scrollTop > 0) node.scrollTop -= clear.top - b.top;
		}
		current = open;
		mark();
	};
	follow();
	node.addEventListener('scroll', mark, { passive: true });
	const sizes = new ResizeObserver(() => follow(true));
	sizes.observe(node);
	const changes = new MutationObserver(() => follow());
	changes.observe(node, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-current', 'data-marked'] });
	return {
		destroy() {
			node.removeEventListener('scroll', mark);
			sizes.disconnect();
			changes.disconnect();
		}
	};
}
