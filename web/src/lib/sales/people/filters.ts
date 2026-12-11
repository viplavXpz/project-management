/** The People list's filters, kept in the address so a list can be shared and the back button
 *  works. Pure: no `$app` imports, so it runs in the unit tests. */

export type FollowUp = 'late' | 'today' | 'future' | 'none';

export interface PeopleFilters {
	q: string;
	status: string;
	lane: string;
	list_id: string;
	country: string;
	owner_id: string;
	follow_up: '' | FollowUp;
	unassigned: boolean;
	parked: boolean;
}

export const EMPTY_FILTERS: PeopleFilters = {
	q: '',
	status: '',
	lane: '',
	list_id: '',
	country: '',
	owner_id: '',
	follow_up: '',
	unassigned: false,
	parked: false
};

const FOLLOW_UPS: readonly string[] = ['late', 'today', 'future', 'none'];

/** The filters in an address (`?q=anita&status=CB`), reading anything unknown as "no filter". */
export function fromQuery(params: URLSearchParams): PeopleFilters {
	const fu = params.get('follow_up') ?? '';
	return {
		q: (params.get('q') ?? '').slice(0, 100),
		status: params.get('status') ?? '',
		lane: params.get('lane') ?? '',
		list_id: params.get('list_id') ?? '',
		country: params.get('country') ?? '',
		owner_id: params.get('owner_id') ?? '',
		follow_up: FOLLOW_UPS.includes(fu) ? (fu as FollowUp) : '',
		unassigned: params.get('unassigned') === 'true',
		parked: params.get('parked') === 'true'
	};
}

/** The filters as an address query string without the leading `?`; only what is set. */
export function toQuery(f: PeopleFilters): string {
	const p = new URLSearchParams();
	for (const key of ['q', 'status', 'lane', 'list_id', 'country', 'owner_id', 'follow_up'] as const) {
		const v = f[key].trim();
		if (v) p.set(key, v);
	}
	if (f.unassigned) p.set('unassigned', 'true');
	if (f.parked) p.set('parked', 'true');
	return p.toString();
}

/** The query for the API: the same keys, plus the paging. */
export function toApiQuery(f: PeopleFilters, cursor?: string | null, limit = 50): string {
	const p = new URLSearchParams(toQuery(f));
	if (cursor) p.set('cursor', cursor);
	p.set('limit', String(limit));
	return p.toString();
}

/** How many filters are on (the search box counts too). */
export function activeCount(f: PeopleFilters): number {
	return toQuery(f) === '' ? 0 : new URLSearchParams(toQuery(f)).size;
}

/** The Country filter's choices: "Any country", then the countries in use by name (codes as sent). */
export function countryOptions(codes: string[], current: string): { value: string; label: string }[] {
	const names = new Intl.DisplayNames(['en'], { type: 'region', fallback: 'code' });
	const all = new Set([...codes, current].map((c) => c.trim().toUpperCase()).filter(Boolean));
	const label = (code: string) => {
		try {
			const name = names.of(code);
			return !name || /^unknown/i.test(name) ? code : name;
		} catch {
			return code;
		}
	};
	const options = [...all].map((value) => ({ value, label: label(value) })).sort((a, b) => a.label.localeCompare(b.label));
	return [{ value: '', label: 'Any country' }, ...options];
}

/** The Stage filter's choices (the server's `lane`): "Any stage" and the three stages. */
export const STAGES = [
	{ value: '', label: 'Any stage' },
	{ value: 'working', label: 'Working' },
	{ value: 'meeting', label: 'Meeting' },
	{ value: 'closed', label: 'Closed' }
];

/** The note of a filtered list: "1 filter on", "3 filters on"; empty when nothing is on. */
export function filteredNote(f: PeopleFilters): string {
	const n = activeCount(f);
	return n === 0 ? '' : `${n} ${n === 1 ? 'filter' : 'filters'} on`;
}
