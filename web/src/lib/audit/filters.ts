import type { AuditFilters } from './types';

/** The action groups of the viewer, in the order the chips show (keys as the API names them). */
export const GROUPS: readonly { key: string; label: string }[] = [
	{ key: 'plans', label: 'Plans' },
	{ key: 'dates', label: 'Dates' },
	{ key: 'review', label: 'Review' },
	{ key: 'files', label: 'Files' },
	{ key: 'people', label: 'People and roles' },
	{ key: 'preview', label: 'Preview' },
	{ key: 'notifications', label: 'Notifications' },
	{ key: 'privacy', label: 'Privacy' },
	{ key: 'ops', label: 'Operations' },
	{ key: 'schedule', label: 'Schedule' },
	{ key: 'other', label: 'Other' }
];

/** Where a change came from (`data.source`). */
export const SOURCES: readonly { value: string; label: string }[] = [
	{ value: 'schedule', label: 'Schedule screen' },
	{ value: 'my_work', label: 'My work' }
];

const GROUP_KEYS = new Set(GROUPS.map((g) => g.key));
const DAY = /^\d{4}-\d{2}-\d{2}$/;
const ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const SOURCE = /^[a-z0-9_]{1,40}$/;

export const NO_FILTERS: AuditFilters = {
	from: '',
	to: '',
	actor: '',
	project: '',
	groups: [],
	recorded: false,
	source: ''
};

/** Read the filters from a page URL. Anything malformed is dropped, never passed on. */
export function filtersFromParams(params: URLSearchParams): AuditFilters {
	const day = (k: string) => {
		const v = params.get(k) ?? '';
		return DAY.test(v) ? v : '';
	};
	const id = (k: string) => {
		const v = params.get(k) ?? '';
		return ID.test(v) ? v.toLowerCase() : '';
	};
	const groups: string[] = [];
	for (const g of (params.get('group') ?? '').split(',')) {
		const k = g.trim();
		if (GROUP_KEYS.has(k) && !groups.includes(k)) groups.push(k);
	}
	const source = params.get('source') ?? '';
	return {
		from: day('from'),
		to: day('to'),
		actor: id('actor'),
		project: id('project'),
		groups,
		recorded: params.get('recorded') === '1',
		source: SOURCE.test(source) ? source : ''
	};
}

/** The filters as URL parameters (also the API's parameters): empty filters are left out. */
export function filtersToParams(f: AuditFilters): URLSearchParams {
	const p = new URLSearchParams();
	if (f.from) p.set('from', f.from);
	if (f.to) p.set('to', f.to);
	if (f.actor) p.set('actor', f.actor);
	if (f.project) p.set('project', f.project);
	if (f.groups.length) p.set('group', f.groups.join(','));
	if (f.recorded) p.set('recorded', '1');
	if (f.source) p.set('source', f.source);
	return p;
}

/** Whether any filter narrows the log. */
export function isFiltered(f: AuditFilters): boolean {
	return filtersToParams(f).size > 0;
}

/** Toggle a group chip on or off. */
export function toggleGroup(f: AuditFilters, key: string): AuditFilters {
	const groups = f.groups.includes(key) ? f.groups.filter((g) => g !== key) : [...f.groups, key];
	return { ...f, groups: GROUPS.map((g) => g.key).filter((k) => groups.includes(k)) };
}
