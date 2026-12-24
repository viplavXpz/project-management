/**
 * How wide each column is drawn so the table fills its box. Pure.
 *
 * Narrower than the box: the spare goes to the columns that `grow` (Name and Company: what a
 * person reads first; the first counts double) whose width nobody set; with none, to the text
 * columns nobody set; with none, to the last column nobody set; if every width was set, nothing
 * moves. Wider than the box: columns nobody set shrink toward their minimum (in proportion to how
 * much they can give), the ones that `grow` last (UI audit, 23 Dec: names were cut while an empty
 * Job title kept its width); a width a person set is kept, and what still does not fit scrolls
 * sideways.
 */
export interface FitColumn {
	kind: string;
	/** The column's own width (the view's, or its default). */
	width: number;
	minWidth: number;
	/** A person set this width (saved in the view, or being dragged). */
	set: boolean;
	/** Takes the spare first and gives up width last (Name, Company). */
	grow?: boolean;
}

/** Shrink columns `who` toward their minimum by up to `need` px; returns what was taken. */
function shrink(cols: FitColumn[], widths: number[], who: (c: FitColumn) => boolean, need: number): number {
	const slack = cols.map((c, i) => (c.set || !who(c) ? 0 : Math.max(0, widths[i] - c.minWidth)));
	const total = slack.reduce((a, x) => a + x, 0);
	if (total === 0 || need <= 0) return 0;
	const take = Math.min(need, total);
	let taken = 0;
	slack.forEach((x, i) => {
		const t = Math.floor((take * x) / total);
		widths[i] -= t;
		taken += t;
	});
	return taken;
}

export function fitWidths(cols: FitColumn[], boxWidth: number, fixedWidth: number): number[] {
	const base = cols.map((c) => c.width);
	if (boxWidth <= 0 || cols.length === 0) return base;
	const spare = boxWidth - fixedWidth - base.reduce((a, w) => a + w, 0);
	if (spare > 0) {
		const growing = cols.some((c) => c.grow && !c.set);
		const weights: number[] = cols.map((c, i) => (c.set || (growing ? !c.grow : c.kind !== 'text') ? 0 : i === 0 ? 2 : 1));
		let sum = weights.reduce((a, w) => a + w, 0);
		if (sum === 0) {
			const last = cols.map((c) => !c.set).lastIndexOf(true);
			if (last < 0) return base;
			weights[last] = sum = 1;
		}
		return base.map((w, i) => w + Math.floor((spare * weights[i]) / sum));
	}
	if (spare < 0) {
		const widths = [...base];
		const first = shrink(cols, widths, (c) => !c.grow, -spare);
		shrink(cols, widths, (c) => !!c.grow, -spare - first);
		return widths;
	}
	return base;
}

/** Labels up to this many letters keep their one line whatever the width. */
export const SHORT_LABEL = 8;

/** The letters of a label's longer line when it is split in two at its best space ("Next action":
 *  6; "Their time now": 8); a label of one word is its own length. */
function twoLines(label: string): number {
	const words = label.split(/\s+/).filter(Boolean);
	if (words.length < 2) return label.length;
	let best = label.length;
	for (let i = 1; i < words.length; i++) {
		best = Math.min(best, Math.max(words.slice(0, i).join(' ').length, words.slice(i).join(' ').length));
	}
	return best;
}

/**
 * The least a heading needs so its label is never cut (UI audit, 23 Dec: "Next ac…", "Open lea…"),
 * at 7.5 px a letter, plus the heading's own padding, the small menu and the resize edge. A short
 * label (up to `SHORT_LABEL` letters) keeps its one line; a longer one may take two (the table lets
 * headings wrap), so it needs only its longer line (UI round 2, no. 11: the whole of every label
 * raised every column's minimum, and Status, Company and Rep were cut while empty columns stayed
 * wide). A column's `minWidth` is never below this.
 */
export function headerMin(label: string): number {
	const l = label.trim();
	return Math.ceil((l.length <= SHORT_LABEL ? l.length : twoLines(l)) * 7.5 + 68);
}
