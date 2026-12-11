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
