/**
 * A view: the named set of columns (their order and widths), the sort and the filters a person
 * looks at a table through. This file holds the document, its address form (`?sort=…&f=…`), the
 * merge of built-in, saved and address, and the cleaning that drops what no longer exists.
 *
 * Pure: no component, no fetch. The server checks the same document again on its side.
 */
import { type ColumnDef, byId, clampWidth, shownIds, validCondition, valuesComplete, conditionOf } from './columns';

export interface ViewColumn {
	id: string;
	/** px; left out, the column's own default. */
	width?: number;
}

export interface ViewSort {
	column: string;
	dir: 'asc' | 'desc';
}

export interface ViewFilter {
	column: string;
	/** The condition's id (`contains`, `in`, `before`, …; see `CONDITIONS`). */
	cond: string;
	values: string[];
}

export interface View {
	name: string;
	/** The columns that show, in order. */
	columns: ViewColumn[];
	sort: ViewSort | null;
	filters: ViewFilter[];
}

/** What a view is cleaned of, in words a person can read ("The column Foo is gone"). */
export type Dropped = string[];

// ---- The address ------------------------------------------------------------------------------

/** Each value travels percent-encoded (the contract, 2.2), so a comma or colon inside one never breaks the grammar. */
export const escapeValue = (v: string): string => encodeURIComponent(v);
export function unescapeValue(v: string): string {
	try {
		return decodeURIComponent(v);
	} catch {
		return v;
	}
}

/** The server's token for "no value" in a choice filter ("No country"). */
export const NONE = '_none';

/** `col:cond:v1,v2` (no values: `col:cond`). */
export function filterToken(f: ViewFilter): string {
	const head = `${f.column}:${f.cond}`;
	return f.values.length ? `${head}:${f.values.map(escapeValue).join(',')}` : head;
}

/** The reverse. A token that is not `col:cond[:values]` is not a filter (null). */
export function parseFilterToken(token: string): ViewFilter | null {
	const parts = token.split(':');
	// Values are escaped (a colon in a value is %3A), so a token has at most three parts.
	if (parts.length < 2 || parts.length > 3 || !parts[0] || !parts[1]) return null;
	// Split on the first two colons only: the rest is the values.
	const rest = token.split(':').slice(2).join(':');
	const values = rest ? rest.split(',').map(unescapeValue) : [];
	return { column: parts[0], cond: parts[1], values };
}

export const sortToken = (s: ViewSort): string => `${s.column}:${s.dir}`;

export function parseSortToken(token: string | null): ViewSort | null {
	if (!token) return null;
	const [column, dir] = token.split(':');
	if (!column || (dir !== 'asc' && dir !== 'desc')) return null;
	return { column, dir };
}

/** The sort and the filters as the address and the server's query take them. Columns and widths
 *  belong to the person, not to a link, so they are not in it. */
export function toAddress(view: Pick<View, 'sort' | 'filters'>): URLSearchParams {
	const p = new URLSearchParams();
	if (view.sort) p.set('sort', sortToken(view.sort));
	for (const f of view.filters) p.append('f', filterToken(f));
	return p;
}

/** What an address says: `undefined` where it says nothing readable (so the saved view still
 *  applies). Unreadable tokens are skipped. */
export function fromAddress(params: URLSearchParams): { sort: ViewSort | null | undefined; filters: ViewFilter[] | undefined } {
	const sortRaw = params.get('sort');
	const tokens = params.getAll('f');
	const filters = tokens.map(parseFilterToken).filter((f): f is ViewFilter => f !== null);
	return {
		// Unreadable is the same as absent: the saved sort and filters stay.
		sort: parseSortToken(sortRaw) ?? undefined,
		filters: filters.length ? filters : undefined
	};
}

/** True when the address carries a sort or a filter (a link someone sent). */
export const hasAddressView = (params: URLSearchParams): boolean => params.has('sort') || params.has('f');

// ---- Built-in, saved, address -----------------------------------------------------------------

/** The view a table starts with when nothing is saved: the columns marked `defaultShown`, in
 *  the page's order. */
export function builtIn<Row>(name: string, columns: ColumnDef<Row>[], sort: ViewSort | null = null): View {
	return {
		name,
		columns: columns.filter((c) => !c.filterOnly && (c.alwaysShown || c.defaultShown)).map((c) => ({ id: c.id })),
		sort,
		filters: []
	};
}

/** The view to open: the saved one (else the built-in), and a link's sort and filters over it
 *  for this visit. `fromLink` says the link won, so the page does not save it until the person
 *  changes something. */
export function merge(
	base: View,
	saved: View | null | undefined,
	address: { sort: ViewSort | null | undefined; filters: ViewFilter[] | undefined } | null
): { view: View; fromLink: boolean } {
	const start = saved ?? base;
	let view: View = { ...start, columns: start.columns.map((c) => ({ ...c })), filters: start.filters.map((f) => ({ ...f, values: [...f.values] })) };
	let fromLink = false;
	if (address) {
		if (address.sort !== undefined) (view = { ...view, sort: address.sort }), (fromLink = true);
		if (address.filters !== undefined) (view = { ...view, filters: address.filters }), (fromLink = true);
	}
	return { view, fromLink };
}

// ---- Cleaning ---------------------------------------------------------------------------------

/**
 * Drop what the table no longer has: a column that is gone, a sort on one, a filter on one, a
 * condition that does not suit the column's kind, a ticked choice that is no longer offered (a
 * deleted status, a rep who left). A filter left with no value is dropped with them. The view
 * still opens; `dropped` says, in words, what was left out. The "always shown" columns come
 * back if a saved view lacks them, and widths are kept inside their limits.
 */
export function clean<Row>(
	view: View,
	columns: ColumnDef<Row>[],
	/** A filter whose unknown choices stay (a link's: it matches nobody and its chip reads the code). */
	keepUnknown: (filter: ViewFilter) => boolean = () => false
): { view: View; dropped: Dropped } {
	const dropped: Dropped = [];
	const seen = new Set<string>();
	const cols: ViewColumn[] = [];
	for (const vc of view.columns) {
		const def = byId(columns, vc.id);
		if (!def || def.filterOnly) {
			dropped.push(`The column "${vc.id}" no longer exists.`);
			continue;
		}
		if (seen.has(vc.id)) continue;
		seen.add(vc.id);
		cols.push(vc.width === undefined ? { id: vc.id } : { id: vc.id, width: clampWidth(vc.width, def.minWidth) });
	}
	const order = shownIds(columns, cols.map((c) => c.id));
	const ordered = order.map((id) => cols.find((c) => c.id === id) ?? { id });

	let sort = view.sort;
	if (sort) {
		const def = byId(columns, sort.column);
		if (!def || !def.sortable) {
			dropped.push(def ? `${def.label} cannot be sorted any more, so the sort was dropped.` : `The sort on "${sort.column}" was dropped: the column no longer exists.`);
			sort = null;
		}
	}

	const filters: ViewFilter[] = [];
	for (const f of view.filters) {
		const def = byId(columns, f.column);
		if (!def || !def.filterable) {
			dropped.push(def ? `${def.label} cannot be filtered any more, so that filter was dropped.` : `A filter on "${f.column}" was dropped: the column no longer exists.`);
			continue;
		}
		if (!validCondition(def.kind, f.cond)) {
			dropped.push(`The filter on ${def.label} was dropped: "${f.cond}" does not apply to it.`);
			continue;
		}
		let values = f.values;
		// A text value is one value: a hand-written link may carry a raw comma.
		if (def.kind === 'text' && values.length > 1) values = [values.join(',')];
		if (def.kind === 'choice' && def.options && def.options.length > 0 && values.length && !keepUnknown(f)) {
			const offered = new Set(def.options.map((o) => o.value));
			if (def.emptyLabel) offered.add(NONE);
			const kept = values.filter((v) => offered.has(v));
			const gone = values.filter((v) => !offered.has(v));
			if (gone.length) {
				dropped.push(`${def.label}: ${gone.length === 1 ? 'one choice is' : `${gone.length} choices are`} no longer offered and ${gone.length === 1 ? 'was' : 'were'} left out.`);
				values = kept;
			}
		}
		if (!valuesComplete(def.kind, f.cond, values)) {
			dropped.push(
				values.length === f.values.length
					? `The filter on ${def.label} was dropped: it had no value.`
					: `The filter on ${def.label} was dropped: nothing it named is left.`
			);
			continue;
		}
		filters.push({ column: f.column, cond: f.cond, values });
	}
	return { view: { name: view.name, columns: ordered, sort, filters }, dropped };
}

// ---- Comparing and describing -----------------------------------------------------------------

/** Did anything the person can change differ (the view's name does not count)? Order of filters counts. */
export function sameView(a: View, b: View): boolean {
	return JSON.stringify(trim(a)) === JSON.stringify(trim(b));
}
const trim = (v: View) => ({
	c: v.columns.map((c) => [c.id, c.width ?? null]),
	s: v.sort,
	f: v.filters.map((f) => [f.column, f.cond, f.values])
});

/** Same filters and sort only (a link's "same rows"). */
export const sameRows = (a: View, b: View): boolean => JSON.stringify([a.sort, a.filters]) === JSON.stringify([b.sort, b.filters]);

export const filterCount = (view: Pick<View, 'filters'>): number => view.filters.length;

/** "2 filters on" / "1 filter on" / "No filters on". */
export function filtersOn(n: number): string {
	return n === 0 ? 'No filters on' : n === 1 ? '1 filter on' : `${n} filters on`;
}

/** A filter as a chip's words: "Country: India, UAE", "Follow-up: late", "Tries: at least 3". */
export function describeFilter<Row>(f: ViewFilter, columns: ColumnDef<Row>[]): string {
	const def = byId(columns, f.column);
	const name = def?.label ?? f.column;
	const cond = def ? conditionOf(def.kind, f.cond)?.label ?? f.cond : f.cond;
	const label = (v: string) => (v === NONE ? def?.emptyLabel ?? 'None' : def?.options?.find((o) => o.value === v)?.label ?? v);
	if (def?.kind === 'choice') {
		const list = f.values.map(label).join(', ');
		return f.cond === 'any_of' ? `${name}: ${list}` : f.cond === 'none_of' ? `${name}: not ${list}` : `${name}: ${cond}`;
	}
	if (def?.kind === 'yes_no') return `${name}: ${cond}`;
	if (def?.kind === 'text' && (f.cond === 'contains' || f.cond === 'not_contains')) return `${name} ${cond} "${f.values[0] ?? ''}"`;
	if (f.values.length === 2 && f.cond === 'between') return `${name} ${cond} ${f.values[0]} and ${f.values[1]}`;
	if (f.values.length) return `${name} ${cond} ${f.values.join(', ')}`;
	return `${name}: ${cond}`;
}

/** The sort as a chip's words: "Sorted by Follow-up, earliest first", "Sorted by Name, A to Z". */
export function describeSort<Row>(sort: ViewSort, columns: ColumnDef<Row>[]): string {
	const def = byId(columns, sort.column);
	const name = def?.label ?? sort.column;
	const up = sort.dir === 'asc';
	const how = def?.kind === 'date' ? (up ? 'earliest first' : 'latest first') : def?.kind === 'number' ? (up ? 'lowest first' : 'highest first') : up ? 'A to Z' : 'Z to A';
	return `Sorted by ${name}, ${how}`;
}

// ---- Editing a view ---------------------------------------------------------------------------

/** One column hidden. The always-shown ones stay. */
export function hideColumn<Row>(view: View, id: string, columns: ColumnDef<Row>[]): View {
	if (byId(columns, id)?.alwaysShown) return view;
	return { ...view, columns: view.columns.filter((c) => c.id !== id) };
}

/** One column shown (at the end, with the column's own width). */
export function showColumn(view: View, id: string): View {
	return view.columns.some((c) => c.id === id) ? view : { ...view, columns: [...view.columns, { id }] };
}

/** The columns in a new order (ids that are not in the view are ignored, the others keep their widths). */
export function reorder(view: View, ids: string[]): View {
	const by = new Map(view.columns.map((c) => [c.id, c]));
	const out = ids.map((id) => by.get(id)).filter((c): c is ViewColumn => !!c);
	for (const c of view.columns) if (!ids.includes(c.id)) out.push(c);
	return { ...view, columns: out };
}

export function resize<Row>(view: View, id: string, width: number, columns: ColumnDef<Row>[]): View {
	const def = byId(columns, id);
	if (!def) return view;
	const w = clampWidth(width, def.minWidth);
	return { ...view, columns: view.columns.map((c) => (c.id === id ? { ...c, width: w } : c)) };
}

/** Click on a heading: up, then down, then off. Clicking another column starts at up. */
export function nextSort(current: ViewSort | null, column: string): ViewSort | null {
	if (!current || current.column !== column) return { column, dir: 'asc' };
	return current.dir === 'asc' ? { column, dir: 'desc' } : null;
}

export function setSort(view: View, sort: ViewSort | null): View {
	return { ...view, sort };
}

/** Add a filter, or replace the one at `index`. */
export function putFilter(view: View, filter: ViewFilter, index?: number): View {
	const filters = view.filters.slice();
	if (index !== undefined && index >= 0 && index < filters.length) filters[index] = filter;
	else filters.push(filter);
	return { ...view, filters };
}

export const removeFilter = (view: View, index: number): View => ({ ...view, filters: view.filters.filter((_, i) => i !== index) });
export const clearFilters = (view: View): View => ({ ...view, filters: [] });

/** The widths in a view as a map, falling back to each column's own. */
export function widthsOf<Row>(view: View, columns: ColumnDef<Row>[]): Record<string, number> {
	const out: Record<string, number> = {};
	for (const vc of view.columns) {
		const def = byId(columns, vc.id);
		if (def) out[vc.id] = vc.width === undefined ? def.width : clampWidth(vc.width, def.minWidth);
	}
	return out;
}

// ---- The stored document (contract section 6) -------------------------------------------------

/** What the server stores and answers for a view: sort as `col:dir`, each filter as its `f` string. */
export interface ViewDocument {
	columns: ViewColumn[];
	sort: string | null;
	filters: string[];
}

/** One view as the server answers it. */
export interface ViewRow {
	id: string;
	table: string;
	name: string;
	team: boolean;
	mine: boolean;
	can_edit: boolean;
	starts_here: boolean;
	position: number;
	view: ViewDocument;
	dropped?: { kind: 'column' | 'filter' | 'sort'; what: string; reason: string }[];
	updated_at?: string;
}

export function toDocument(view: View): ViewDocument {
	return {
		columns: view.columns.map((c) => (c.width === undefined ? { id: c.id } : { id: c.id, width: Math.round(c.width) })),
		sort: view.sort ? sortToken(view.sort) : null,
		filters: view.filters.map(filterToken)
	};
}

export function fromDocument(name: string, doc: Partial<ViewDocument> | null | undefined): View {
	return {
		name,
		columns: (doc?.columns ?? []).filter((c) => c && typeof c.id === 'string').map((c) => (c.width === undefined ? { id: c.id } : { id: c.id, width: c.width })),
		sort: parseSortToken(doc?.sort ?? null),
		filters: (doc?.filters ?? []).map(parseFilterToken).filter((f): f is ViewFilter => f !== null)
	};
}

/** "2 things in this view no longer exist and were left out." (the server's `dropped` plus our own). */
export function droppedSentence(n: number): string {
	return n === 1 ? '1 thing in this view no longer exists and was left out.' : `${n} things in this view no longer exist and were left out.`;
}

/** What the switcher needs of a stored view (a `ViewRow` is one). */
export interface ViewItem {
	id: string;
	name: string;
	team: boolean;
	mine: boolean;
	can_edit: boolean;
	starts_here: boolean;
}
