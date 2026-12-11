/**
 * The call card's room at the foot of the page (spec "Floating and fixed pieces": the call card
 * is never over a row's button). While a card shows, `--call-space` on `<html>` is its height
 * (a phone's strip), or its height and the gaps round it (the card at the bottom right of a wider
 * window). The page keeps that much room at its end, what sticks to the foot stands above it
 * (`--page-bottom`), and a place scrolled to stops above it.
 */
export function callSpace(node: HTMLElement): { destroy(): void } {
	const root = document.documentElement;
	const wide = window.matchMedia('(min-width: 768px)');
	const write = () => {
		const height = Math.ceil(node.getBoundingClientRect().height);
		root.style.setProperty('--call-space', `${height + (wide.matches ? 32 : 0)}px`);
	};
	const sizes = new ResizeObserver(write);
	sizes.observe(node);
	wide.addEventListener('change', write);
	write();
	return {
		destroy() {
			sizes.disconnect();
			wide.removeEventListener('change', write);
			root.style.removeProperty('--call-space');
		}
	};
}
