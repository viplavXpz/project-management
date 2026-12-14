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
/** The height of each card that can stand in the lead page's header (the call card). */
const heads = new Map<HTMLElement, number>();
const HEAD_ATTR = 'data-call-head';
const headOn = () => document.documentElement.hasAttribute(HEAD_ATTR);

function write() {
	const root = document.documentElement;
	if (cards.size === 0) root.style.removeProperty('--call-space');
	else root.style.setProperty('--call-space', `${Math.max(...cards.values())}px`);
	if (heads.size === 0) {
		root.removeAttribute('data-call-card');
		root.style.removeProperty('--call-card-h');
	} else {
		root.setAttribute('data-call-card', '');
		root.style.setProperty('--call-card-h', `${Math.max(...heads.values())}px`);
	}
}

/**
 * `head`: the card can stand in the lead page's header (`callHead`, wide screens), where it takes
 * no room at the page's foot; its own height is written as `--call-card-h` so the header's slot
 * keeps that room.
 */
export function callSpace(node: HTMLElement, opts: { head?: boolean } = {}): { destroy(): void } {
	const wide = window.matchMedia('(min-width: 768px)');
	const head = !!opts.head;
	const measure = () => {
		const h = Math.ceil(node.getBoundingClientRect().height);
		if (head) heads.set(node, h);
		cards.set(node, head && wide.matches && headOn() ? 0 : h + (wide.matches ? 32 : 0));
		write();
	};
	const sizes = new ResizeObserver(measure);
	sizes.observe(node);
	wide.addEventListener('change', measure);
	addEventListener(HEAD_EVENT, measure);
	measure();
	return {
		destroy() {
			sizes.disconnect();
			wide.removeEventListener('change', measure);
			removeEventListener(HEAD_EVENT, measure);
			cards.delete(node);
			heads.delete(node);
			write();
		}
	};
}

/** Said on `window` when the header's slot appears or goes, so a card measures again. */
const HEAD_EVENT = 'xp:call-head';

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

/**
 * The lead page's header holds the call controls (screen review 07, ruling 2): a slot beside Call
 * where the call card stands while a call is in hand, with Mute, Keypad and Hang up, so the mouse
 * stays in one place. The card stays where it is in the page (so the call survives moving from
 * lead to lead); this writes the slot's place on `<html>` (`data-call-head`, `--call-head-left`,
 * `-top`, `-width`) and the card follows it. Scrolled out of view, the card holds at the top of the
 * page area, so Hang up is never lost; the outcome panel keeps below it (`--call-card-h`).
 * Wide screens only: a phone keeps the strip at its foot.
 */
export function callHead(node: HTMLElement): { destroy(): void } {
	const root = document.documentElement;
	const wide = window.matchMedia('(min-width: 768px)');
	const names = ['left', 'top', 'width'].map((k) => `--call-head-${k}`);
	const clear = () => {
		root.removeAttribute(HEAD_ATTR);
		for (const n of names) root.style.removeProperty(n);
	};
	const place = () => {
		if (!wide.matches) {
			if (headOn()) {
				clear();
				dispatchEvent(new Event(HEAD_EVENT));
			}
			return;
		}
		const r = node.getBoundingClientRect();
		// The top of the visible page area: under the top bar when there is one (never `#main`'s own
		// top, which scrolls away with the page and took the card with it).
		const bar = document.querySelector('[data-testid="top-bar"]')?.getBoundingClientRect();
		const top = Math.max(0, bar?.bottom ?? 0) + 8;
		const was = headOn();
		root.setAttribute(HEAD_ATTR, '');
		root.style.setProperty('--call-head-left', `${Math.round(r.left)}px`);
		root.style.setProperty('--call-head-top', `${Math.round(Math.max(r.top, top))}px`);
		root.style.setProperty('--call-head-width', `${Math.round(r.width)}px`);
		if (!was) dispatchEvent(new Event(HEAD_EVENT));
	};
	const soon = framed(place);
	place();
	const sizes = new ResizeObserver(soon);
	sizes.observe(node);
	const main = document.getElementById('main');
	if (main) sizes.observe(main);
	wide.addEventListener('change', soon);
	addEventListener('resize', soon);
	addEventListener('scroll', soon, { passive: true, capture: true });
	return {
		destroy() {
			sizes.disconnect();
			wide.removeEventListener('change', soon);
			removeEventListener('resize', soon);
			removeEventListener('scroll', soon, { capture: true } as EventListenerOptions);
			clear();
			dispatchEvent(new Event(HEAD_EVENT));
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
