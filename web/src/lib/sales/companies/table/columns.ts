/**
 * The Companies table: its columns (contract 1.2), the words a cell shows, and the small rules
 * about what an edit sends. Pure, so it runs in the unit test; the page wires the endpoints.
 *
 * A rep has no Owner column (the server sends no owner to them). Owner is edited only by someone
 * who may move companies by hand (`sales.assign` with `sales.see_all`), and says what moves first.
 */
import type { Snippet } from 'svelte';
import type { ColumnDef, EditorContext } from '$lib/ui/table/columns';
import type { Option } from '$lib/ui/types';
import { instantDay } from '$lib/format';
import type { CompanyItem } from '$lib/sales/people/types';

/** A company row as the table holds it: the list's fields, and the table's additions (all optional, so the previous API still fills the page). */
export interface CompanyRow extends CompanyItem {
	open_leads?: number | null;
	last_activity_at?: string | null;
	added_at?: string | null;
	updated_at?: string | null;
}

/** Column ids, in the contract's order. */
export const COMPANY_COLUMN_IDS = ['name', 'people', 'open_leads', 'owner', 'country', 'segment', 'website', 'location', 'last_activity', 'added_on'] as const;

/** The words for a company with nobody owning it, in a picker and a filter. */
export const NO_OWNER = 'No owner';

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
	const d = new Date(`${day}T12:00:00Z`);
	if (!day || Number.isNaN(d.getTime())) return '';
	const parts = new Intl.DateTimeFormat('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' }).formatToParts(d);
	const get = (t: string) => parts.find((p) => p.type === t)?.value ?? '';
	return `${get('weekday')} ${get('day')} ${get('month')}`;
}

/** "1 person", "4 people". */
export const peopleText = (n: number): string => `${n} ${n === 1 ? 'person' : 'people'}`;

/**
 * What choosing this owner moves, said before saving: "Moves 4 people at Brightleaf to Rina".
 * `to` is the rep's name, or null for "nobody".
 */
export function moveSentence(company: { name: string; people_count: number }, to: string | null): string {
	const n = company.people_count;
	if (n === 0) return to ? `Moves ${company.name} to ${to}` : `Leaves ${company.name} with no owner`;
	return to ? `Moves ${peopleText(n)} at ${company.name} to ${to}` : `Leaves ${peopleText(n)} at ${company.name} with no owner`;
}

/** The body of `POST /api/sales/assign` for one company (`''` is the pool). */
export function assignOne(companyId: string, to: string): { person_ids: string[]; company_ids: string[]; to: string | null } {
	return { person_ids: [], company_ids: [companyId], to: to === '' ? null : to };
}

/** The field a text or choice column sends to `PATCH /api/sales/companies/{id}`; null for one that is not edited that way. */
export function patchField(columnId: string): 'name' | 'website' | 'location' | 'country' | 'segment' | null {
	return columnId === 'name' || columnId === 'website' || columnId === 'location' || columnId === 'country' || columnId === 'segment' ? columnId : null;
}

export interface CompanyColumnOptions {
	/** Sees every owner: has the Owner column. */
	seeAll: boolean;
	/** May move companies by hand: Owner can be edited. */
	canAssign: boolean;
	/** False in a preview: nothing is edited. */
	editable?: boolean;
	/** The previous API: nothing can be sorted or filtered by the server yet. */
	legacy?: boolean;
	/** The reps, for the Owner filter and picker. */
	reps: Option[];
	countries?: Option[];
	/** Draws the Owner editor, which says what moves and asks first. */
	ownerEditor?: Snippet<[EditorContext<CompanyRow>]>;
}

/** The columns of the table. A rep's list has no Owner; a column the person may not edit says so by `editable: false`. */
export function companyColumns(o: CompanyColumnOptions): ColumnDef<CompanyRow>[] {
	const server = !o.legacy;
	const may = o.editable !== false;
	const countries = o.countries ?? countryChoices();
	const name = (c: CompanyRow) => countries.find((x) => x.value === c.country)?.label ?? c.country ?? '';
	const cols: ColumnDef<CompanyRow>[] = [
		{ id: 'name', label: 'Name', kind: 'text', sortable: server, filterable: server, editable: may, width: 260, minWidth: 140, alwaysShown: true, defaultShown: true },
		{ id: 'people', label: 'People', kind: 'number', sortable: server, filterable: server, editable: false, width: 120, minWidth: 110, defaultShown: true, align: 'end', field: 'people_count' },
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
	if (o.seeAll) {
		cols.push({
			id: 'owner',
			label: 'Owner',
			kind: 'choice',
			sortable: server,
			filterable: server,
			editable: may && o.canAssign,
			width: 170,
			minWidth: 110,
			defaultShown: true,
			options: o.reps,
			emptyLabel: NO_OWNER,
			value: (c) => c.owner_id ?? '',
			text: (c) => c.owner_name ?? 'Unassigned',
			toPatch: (v, c) => ({ owner_id: v ? String(v) : null, owner_name: v ? (o.reps.find((r) => r.value === v)?.label ?? c.owner_name) : null }),
			describe: (v) => (v ? (o.reps.find((r) => r.value === v)?.label ?? 'the rep') : 'no owner'),
			editor: o.ownerEditor
		});
	}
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
		}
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
