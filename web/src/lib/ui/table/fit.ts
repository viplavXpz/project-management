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
		slack[i] -= t;
		taken += t;
	});
	// The pixels the rounding down left over, one each to the columns that can still give (round 4:
	// a 1 px sideways scroll).
	for (let i = 0; taken < take && i < slack.length; i++) {
		if (slack[i] > 0) {
			widths[i] -= 1;
			taken += 1;
		}
	}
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

/** A heading's room besides its label: its padding (12 px before, the 24 px resize edge after) and
 *  the 4 px gap. The small menu takes no room of its own at this width: it gives way while the
 *  heading is tight and comes over the label's end on hover or focus (round 4, ui no. 1: 68 px,
 *  menu included, kept empty columns wide while names were cut). */
export const HEAD_ROOM = 40;

/**
 * The least a heading needs so its label stays whole on one line (round 3, ui no. 4: "Job / title",
 * "Next / action" and "Last / note" wrapped; UI audit, 23 Dec: "Next ac…", "Open lea…"): the
 * label's width plus `HEAD_ROOM`. `measure` gives the label's width as drawn (the table measures it
 * in the heading's own font); without it, 7.5 px a letter. A column's `minWidth` is never below
 * this, and a column every row leaves empty shrinks to it before Name or Company give anything up.
 */
export function headerMin(label: string, measure?: (text: string) => number): number {
	const l = label.trim();
	const text = measure && l ? measure(l) : l.length * 7.5;
	return Math.ceil(text + HEAD_ROOM);
}
