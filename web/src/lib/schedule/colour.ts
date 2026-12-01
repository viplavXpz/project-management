/**
 * Project colours (Plan 5 D10): one of 12 entries, chosen by a stable hash of the project's id.
 * Each entry is tuned for the dark grey theme and carries a text colour that meets 4.5:1 on it.
 * Colour is never the only signal: every bar also shows the project code as text.
 */

export interface PaletteEntry {
	name: string;
	bg: string;
	text: string;
}

const DARK = '#111111';

export const PALETTE: readonly PaletteEntry[] = [
	{ name: 'orange', bg: '#e8955a', text: DARK },
	{ name: 'sky', bg: '#7fb8e8', text: DARK },
	{ name: 'green', bg: '#7fcf9a', text: DARK },
	{ name: 'violet', bg: '#b49af0', text: DARK },
	{ name: 'rose', bg: '#ef8fa8', text: DARK },
	{ name: 'sand', bg: '#d8bf7a', text: DARK },
	{ name: 'teal', bg: '#6fc9c2', text: DARK },
	{ name: 'lime', bg: '#b5d16a', text: DARK },
	{ name: 'coral', bg: '#f09a85', text: DARK },
	{ name: 'blue', bg: '#9aa9f5', text: DARK },
	{ name: 'mauve', bg: '#d49ad8', text: DARK },
	{ name: 'steel', bg: '#a8b8c8', text: DARK }
];

/** FNV-1a over the id: the same id always gets the same entry. */
export function projectColour(id: string): PaletteEntry {
	let h = 0x811c9dc5;
	for (let i = 0; i < id.length; i++) {
		h ^= id.charCodeAt(i);
		h = Math.imul(h, 0x01000193) >>> 0;
	}
	return PALETTE[h % PALETTE.length];
}

function luminance(hex: string): number {
	const v = hex.replace('#', '');
	const channel = (i: number) => {
		const c = parseInt(v.slice(i, i + 2), 16) / 255;
		return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
	};
	return 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4);
}

/** WCAG 2 contrast ratio of two `#rrggbb` colours. */
export function contrast(a: string, b: string): number {
	const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
	return (hi + 0.05) / (lo + 0.05);
}
