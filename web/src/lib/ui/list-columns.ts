/**
 * The columns of a `List`: one grid template shared by `ListRow` (its cells) and `List`'s
 * heading row (its labels), so a label sits over the cells it names.
 */

/** The heading row's labels: a column exists when its label is given ('' keeps an empty one). */
export interface ListColumns {
	/** A cell before the name (a thumbnail, initials): `ListRow`'s `lead`. */
	lead?: boolean;
	name: string;
	detail?: string;
	/** A second text column between the detail and the date ("Next" on Projects): `ListRow`'s `next`. */
	next?: string;
	date?: string;
	status?: string;
	action?: string;
	/** The "..." column: `ListRow`'s `menu`. */
	menu?: boolean;
	/** As `ListRow`'s `statusWidth`; give the same value to both. */
	statusWidth?: string;
	/** As `ListRow`'s `dateWidth` (default 7.5rem); give the same value to both. */
	dateWidth?: string;
}

/** Which columns a row has. */
export interface ColumnPresence {
	lead?: boolean;
	detail?: boolean;
	next?: boolean;
	date?: boolean;
	status?: boolean;
	action?: boolean;
	menu?: boolean;
}

export function columnTemplate(has: ColumnPresence, statusWidth = '9rem', dateWidth = '7.5rem'): string {
	return [
		has.lead && 'var(--hit)',
		'minmax(0, 1.3fr)',
		has.detail && 'minmax(0, 1.6fr)',
		has.next && 'minmax(0, 1.3fr)',
		has.date && `minmax(0, ${dateWidth})`,
		has.status && `minmax(0, ${statusWidth})`,
		has.action && 'minmax(0, 11rem)',
		has.menu && 'var(--hit)'
	]
		.filter(Boolean)
		.join(' ');
}

export type HeadingCell = { key: 'lead' | 'name' | 'detail' | 'next' | 'date' | 'status' | 'action' | 'menu'; label: string };

/** One cell per track of the template, in the row's order. */
export function headingCells(c: ListColumns): HeadingCell[] {
	const cells: HeadingCell[] = [];
	if (c.lead) cells.push({ key: 'lead', label: '' });
	cells.push({ key: 'name', label: c.name });
	if (c.detail !== undefined) cells.push({ key: 'detail', label: c.detail });
	if (c.next !== undefined) cells.push({ key: 'next', label: c.next });
	if (c.date !== undefined) cells.push({ key: 'date', label: c.date });
	if (c.status !== undefined) cells.push({ key: 'status', label: c.status });
	if (c.action !== undefined) cells.push({ key: 'action', label: c.action });
	if (c.menu) cells.push({ key: 'menu', label: '' });
	return cells;
}

export function headingTemplate(c: ListColumns): string {
	return columnTemplate(
		{ lead: c.lead, detail: c.detail !== undefined, next: c.next !== undefined, date: c.date !== undefined, status: c.status !== undefined, action: c.action !== undefined, menu: c.menu },
		c.statusWidth,
		c.dateWidth
	);
}
