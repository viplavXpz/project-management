/**
 * How wide each column is drawn so the table fills its box. Pure.
 *
 * Narrower than the box: the spare goes to the text columns whose width nobody set (the first
 * counts double); with none, to the last column nobody set; if every width was set, nothing moves.
 * Wider than the box: columns nobody set shrink toward their minimum (in proportion to how much
 * they can give); a width a person set is kept, and what still does not fit scrolls sideways.
 */
export interface FitColumn {
	kind: string;
	/** The column's own width (the view's, or its default). */
	width: number;
	minWidth: number;
	/** A person set this width (saved in the view, or being dragged). */
	set: boolean;
}

export function fitWidths(cols: FitColumn[], boxWidth: number, fixedWidth: number): number[] {
	const base = cols.map((c) => c.width);
	if (boxWidth <= 0 || cols.length === 0) return base;
	const spare = boxWidth - fixedWidth - base.reduce((a, w) => a + w, 0);
	if (spare > 0) {
		const weights: number[] = cols.map((c, i) => (c.set || c.kind !== 'text' ? 0 : i === 0 ? 2 : 1));
		let sum = weights.reduce((a, w) => a + w, 0);
		if (sum === 0) {
			const last = cols.map((c) => !c.set).lastIndexOf(true);
			if (last < 0) return base;
			weights[last] = sum = 1;
		}
		return base.map((w, i) => w + Math.floor((spare * weights[i]) / sum));
	}
	if (spare < 0) {
		const slack = cols.map((c) => (c.set ? 0 : Math.max(0, c.width - c.minWidth)));
		const total = slack.reduce((a, x) => a + x, 0);
		if (total === 0) return base;
		const take = Math.min(-spare, total);
		return base.map((w, i) => w - Math.floor((take * slack[i]) / total));
	}
	return base;
}

/**
 * The least a heading needs so no word of its label is cut: the longest word (a heading wraps to
 * a second line between words) plus the heading's own padding, the small menu and the resize edge.
 * A column's `minWidth` is never below this, so "Follow-up" and "Open leads" always read in full.
 */
export function headerMin(label: string): number {
	const longest = label.split(/\s+/).reduce((m, w) => Math.max(m, w.length), 0);
	return Math.ceil(longest * 8 + 68);
}
