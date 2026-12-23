/**
 * The Companies table: its columns (contract 1.2), the words a cell shows, and the small rules
 * about what an edit sends. Pure, so it runs in the unit test; the page wires the endpoints.
 *
 * A company has no owner (15 Dec): the table shows its stage (Prospect or Client) and how many
 * reps have people there (read-only). People are handed out from the People table, not here.
 */
import type { ColumnDef } from '$lib/ui/table/columns';
import type { Option } from '$lib/ui/types';
import { instantDay, rowDay } from '$lib/format';
import type { CompanyItem } from '$lib/sales/people/types';
import { marketOptions } from '$lib/sales/market';

/** A company row as the table holds it: the list's fields, and the table's additions (all optional, so the previous API still fills the page). */
export interface CompanyRow extends CompanyItem {
	open_leads?: number | null;
	last_activity_at?: string | null;
	added_at?: string | null;
	updated_at?: string | null;
}

/** Column ids, in the contract's order. */
export const COMPANY_COLUMN_IDS = ['name', 'stage', 'people', 'reps', 'open_leads', 'country', 'segment', 'website', 'location', 'last_activity', 'added_on'] as const;

/** The two stages a company is in, as the filter and the cell say them. */
export const STAGE_OPTIONS: Option[] = [
	{ value: 'prospect', label: 'Prospect' },
	{ value: 'client', label: 'Client' }
];

/** `client` once it has a first project, else `prospect`. */
export const stageOf = (c: { client_since?: string | null }): 'prospect' | 'client' => (c.client_since ? 'client' : 'prospect');

export type StageChoice = 'all' | 'prospect' | 'client';

/** Which stage the filters ask for: `stage is any of prospect` (or client) alone; anything else reads as "all". */
export function stageChoice(filters: { column: string; cond: string; values: string[] }[]): StageChoice {
	const f = filters.find((x) => x.column === 'stage');
	if (!f || f.cond !== 'any_of' || f.values.length !== 1) return 'all';
	return f.values[0] === 'client' ? 'client' : f.values[0] === 'prospect' ? 'prospect' : 'all';
}

/** The filters with the stage one set to this choice ("all" takes it off); the others stay as they were. */
export function withStage<F extends { column: string; cond: string; values: string[] }>(filters: F[], to: StageChoice): F[] {
	const rest = filters.filter((f) => f.column !== 'stage');
	return to === 'all' ? rest : [...rest, { column: 'stage', cond: 'any_of', values: [to] } as F];
}

/** Every country the browser can name, as choices ("India", code IN), by name. A code with no name is not a country. */
export function countryChoices(): Option[] {
	const names = new Intl.DisplayNames(['en'], { type: 'region', fallback: 'code' });
	const out: Option[] = [];
	for (let a = 65; a <= 90; a++) {
		for (let b = 65; b <= 90; b++) {
			const code = String.fromCharCode(a, b);
			let name = '';
			try {
				name = names.of(code) ?? '';
			} catch {
				name = '';
			}
			if (name && name !== code && !/^unknown/i.test(name)) out.push({ value: code, label: name });
		}
	}
	return out.sort((x, y) => x.label.localeCompare(y.label));
}

/** "Mon 14 Dec" for a day or a moment (a moment in the studio's IST day, as People shows it); '' for nothing. */
export function dayText(value: string | null | undefined): string {
	if (!value) return '';
	const day = value.length === 10 ? value : (() => { try { return instantDay(value); } catch { return ''; } })();
	if (!day || !/^\d{4}-\d{2}-\d{2}$/.test(day)) return '';
	return rowDay(day);
}

/** "1 person", "4 people". */
/** A company's leads in words, the same noun as its column "Leads" (UI audit, 23 Dec). */
export const peopleText = (n: number): string => `${n} ${n === 1 ? 'lead' : 'leads'}`;

/** The field a text or choice column sends to `PATCH /api/sales/companies/{id}`; null for one that is not edited that way. */
export function patchField(columnId: string): 'name' | 'website' | 'location' | 'country' | 'segment' | null {
	return columnId === 'name' || columnId === 'website' || columnId === 'location' || columnId === 'country' || columnId === 'segment' ? columnId : null;
}

export interface CompanyColumnOptions {
	/** False in a preview: nothing is edited. */
	editable?: boolean;
	/** The previous API: nothing can be sorted or filtered by the server yet. */
	legacy?: boolean;
	countries?: Option[];
}

/** The columns of the table. A column the person may not edit says so by `editable: false`. */
export function companyColumns(o: CompanyColumnOptions): ColumnDef<CompanyRow>[] {
	const server = !o.legacy;
	const may = o.editable !== false;
	const countries = o.countries ?? countryChoices();
	const name = (c: CompanyRow) => countries.find((x) => x.value === c.country)?.label ?? c.country ?? '';
	const cols: ColumnDef<CompanyRow>[] = [
		{ id: 'name', label: 'Name', kind: 'text', sortable: server, filterable: server, editable: may, width: 260, minWidth: 140, alwaysShown: true, defaultShown: true, grow: true },
		{
			id: 'stage',
			label: 'Stage',
			kind: 'choice',
			sortable: server,
			filterable: server,
			editable: false,
			width: 120,
			minWidth: 100,
			defaultShown: true,
			options: STAGE_OPTIONS,
			value: (c) => stageOf(c),
			text: (c) => (c.client_since ? 'Client' : 'Prospect'),
			describe: (v) => (v === 'client' ? 'Client' : 'Prospect')
		},
		{ id: 'people', label: 'Leads', kind: 'number', sortable: server, filterable: server, editable: false, width: 120, minWidth: 110, defaultShown: true, align: 'end', field: 'people_count' },
		{ id: 'reps', label: 'Reps', kind: 'number', sortable: server, filterable: server, editable: false, width: 100, minWidth: 90, defaultShown: true, align: 'end', field: 'rep_count', text: (c) => (c.rep_count === undefined || c.rep_count === null ? '' : String(c.rep_count)) },
		{
			id: 'open_leads',
			label: 'Open leads',
			kind: 'number',
			sortable: server,
			filterable: server,
			editable: false,
			width: 140,
			minWidth: 110,
			defaultShown: true,
			align: 'end',
			text: (c) => (c.open_leads === undefined || c.open_leads === null ? '' : String(c.open_leads))
		}
	];
	cols.push(
		{
			id: 'country',
			label: 'Country',
			kind: 'choice',
			sortable: server,
			filterable: server,
			editable: may,
			width: 150,
			minWidth: 100,
			defaultShown: true,
			options: countries,
			emptyLabel: 'No country',
			value: (c) => c.country ?? '',
			text: name,
			describe: (v) => (v ? (countries.find((x) => x.value === v)?.label ?? String(v)) : 'empty')
		},
		{ id: 'segment', label: 'Segment', kind: 'text', sortable: server, filterable: server, editable: may, width: 160, minWidth: 100 },
		{ id: 'website', label: 'Website', kind: 'text', sortable: server, filterable: server, editable: may, width: 200, minWidth: 110 },
		{ id: 'location', label: 'Location', kind: 'text', sortable: server, filterable: server, editable: may, width: 170, minWidth: 100 },
		{
			id: 'last_activity',
			label: 'Last activity',
			kind: 'date',
			sortable: server,
			filterable: server,
			editable: false,
			width: 150,
			minWidth: 110,
			field: 'last_activity_at',
			text: (c) => dayText(c.last_activity_at)
		},
		{
			id: 'added_on',
			label: 'Added on',
			kind: 'date',
			sortable: server,
			filterable: server,
			editable: false,
			width: 140,
			minWidth: 110,
			field: 'added_at',
			text: (c) => dayText(c.added_at)
		},
		// Filter-only: the companies with at least one lead in that market (a company has none).
		{ id: 'market', label: 'Market', kind: 'choice', sortable: false, filterable: server, editable: false, filterOnly: true, width: 130, minWidth: 100, options: marketOptions() }
	);
	return cols;
}

/** The sentence for a refused request, by the server's code (contract 9) or its own message. */
export function refusalText(code: string | null | undefined, message?: string | null): string {
	switch (code) {
		case 'stale':
			return 'This changed while you were looking. It has been reloaded; try again.';
		case 'forbidden':
			return 'You do not have the right to do that.';
		case 'not_found':
			return 'That is not there any more.';
		case 'not_a_rep':
			return 'That person does not take leads.';
		case 'invalid_country':
			return 'That is not a valid country.';
		case 'invalid_filter':
			return message || 'That filter is not valid, so it was left off. Remove it or change it and try again.';
		case 'invalid_sort':
			return 'That column cannot be sorted.';
		case 'too_many':
			return 'That is more than 50,000 rows. Narrow the filter first, then try again.';
		case 'too_many_views':
			return 'You already have 30 views here. Delete one first.';
		case 'invalid_name':
		case 'invalid_company_name':
			return message || 'Enter a company name of up to 200 characters.';
		case 'name_taken':
			return 'You already have a view with that name.';
		default:
			return message || 'That could not be done. Try again.';
	}
}
