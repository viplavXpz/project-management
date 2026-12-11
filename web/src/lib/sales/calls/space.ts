/**
 * The call card's room at the foot of the page (spec "Floating and fixed pieces": the call card
 * is never over a row's button). While a card shows, `--call-space` on `<html>` is its height
 * (a phone's strip), or its height and the gaps round it (the card at the bottom right of a wider
 * window). The page keeps that much room at its end, what sticks to the foot stands above it
 * (`--page-bottom`), and a place scrolled to stops above it.
 *
 * Kept per card, so the incoming card taking the call card's place (or the other way round)
 * never leaves the room unset, whichever of the two goes first.
 */
const cards = new Map<HTMLElement, number>();

function write() {
	const root = document.documentElement;
	if (cards.size === 0) root.style.removeProperty('--call-space');
	else root.style.setProperty('--call-space', `${Math.max(...cards.values())}px`);
}

export function callSpace(node: HTMLElement): { destroy(): void } {
	const wide = window.matchMedia('(min-width: 768px)');
	const measure = () => {
		cards.set(node, Math.ceil(node.getBoundingClientRect().height) + (wide.matches ? 32 : 0));
		write();
	};
	const sizes = new ResizeObserver(measure);
	sizes.observe(node);
	wide.addEventListener('change', measure);
	measure();
	return {
		destroy() {
			sizes.disconnect();
			wide.removeEventListener('change', measure);
			cards.delete(node);
			write();
		}
	};
}

/** Run `fn` on the next frame, once however often it is asked for meanwhile. */
function framed(fn: () => void): () => void {
	let asked = 0;
	return () => {
		if (asked) return;
		asked = requestAnimationFrame(() => {
			asked = 0;
			fn();
		});
	};
}

/**
 * The calling layout's dock (R44): while the queue column is open, the call card and the
 * incoming card (`call`), and the phone-offline choice (`offline`), are drawn at its foot, its
 * width, instead of where they float. `node` is a slot in the column's foot that keeps their room;
 * its place is written on `<html>` (`data-{name}-dock`, `--{name}-dock-left`, `-width`,
 * `-bottom`) and the piece follows it (wide screens only). The pieces stay where they are in the
 * page, so the keyboard order is unchanged; only where they are drawn moves.
 */
export function dockSlot(node: HTMLElement, name: 'call' | 'offline' = 'call'): { destroy(): void } {
	const root = document.documentElement;
	const vars = ['left', 'width', 'bottom'].map((k) => `--${name}-dock-${k}`);
	const write = () => {
		const r = node.getBoundingClientRect();
		root.style.setProperty(vars[0], `${r.left}px`);
		root.style.setProperty(vars[1], `${r.width}px`);
		root.style.setProperty(vars[2], `${Math.max(0, window.innerHeight - r.bottom)}px`);
	};
	const soon = framed(write);
	root.setAttribute(`data-${name}-dock`, '');
	write();
	// The column moves when the sidebar folds or opens: the page area changes size then.
	const sizes = new ResizeObserver(soon);
	sizes.observe(node);
	const main = document.getElementById('main');
	if (main) sizes.observe(main);
	addEventListener('resize', soon);
	addEventListener('scroll', soon, { passive: true });
	return {
		destroy() {
			sizes.disconnect();
			removeEventListener('resize', soon);
			removeEventListener('scroll', soon);
			root.removeAttribute(`data-${name}-dock`);
			for (const p of vars) root.style.removeProperty(p);
		}
	};
}

/** The call cards' slot (`dockSlot(node, 'call')`). */
export function callDock(node: HTMLElement): { destroy(): void } {
	return dockSlot(node, 'call');
}

/** A docked piece's height on `<html>` as `variable`, so its slot keeps that much room. */
export function roomOf(node: HTMLElement, variable: string): { destroy(): void } {
	const root = document.documentElement;
	const write = () => root.style.setProperty(variable, `${Math.ceil(node.getBoundingClientRect().height)}px`);
	const sizes = new ResizeObserver(write);
	sizes.observe(node);
	write();
	return {
		destroy() {
			sizes.disconnect();
			root.style.removeProperty(variable);
		}
	};
}

/** The floating card's width and its gaps (CallCard, IncomingCard). */
const CARD_ROOM = 300 + 2 * 16;

/**
 * The wide outcome form beside the history (R44): a floating call card stands left of the form's
 * edge (`--call-right` on `<html>`), so no outcome choice or Save is under it. Where the history
 * column has no room for the card, the card stays at the bottom right and the form keeps the
 * card's room at its foot instead (the page's CSS).
 */
export function callBeside(node: HTMLElement, on = true): { update(on: boolean): void; destroy(): void } {
	const root = document.documentElement;
	let active = on;
	const write = () => {
		const left = node.getBoundingClientRect().left;
		const start = document.getElementById('main')?.getBoundingClientRect().left ?? 0;
		if (active && left - start >= CARD_ROOM) root.style.setProperty('--call-right', `${Math.round(root.clientWidth - left + 16)}px`);
		else root.style.removeProperty('--call-right');
	};
	const soon = framed(write);
	write();
	const sizes = new ResizeObserver(soon);
	sizes.observe(node);
	const main = document.getElementById('main');
	if (main) sizes.observe(main);
	addEventListener('resize', soon);
	return {
		update(next: boolean) {
			active = next;
			write();
		},
		destroy() {
			sizes.disconnect();
			removeEventListener('resize', soon);
			root.style.removeProperty('--call-right');
		}
	};
}
