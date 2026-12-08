/**
 * Live hints → what to refetch (Plan 7 D26). A hint says only what changed (topic, project,
 * subject); the page refetches through its own audience-exact load, so the mapping here never
 * decides what anyone may see.
 *
 * Keys are SvelteKit `depends()` keys. Cross-plan ruling 3: Plan 6's keys win, so the client
 * home and progress pages are refreshed by the names Plan 6 declares (`app:client-home`,
 * `app:client-progress`); the history page declares `app:history:{id}` and the project page
 * `app:project:{id}` (both sides). `topics.test.ts` reads the route sources and checks that every
 * declared key is refreshed by some hint.
 */
export type Topic =
	| 'project'
	| 'planning'
	| 'schedule'
	| 'versions'
	| 'comments'
	| 'review'
	| 'history'
	| 'work'
	| 'notices'
	| 'access'
	// Sales CRM: never about a project; each page declares `app:<topic>` (and the person page
	// `app:sales_person:<id>`).
	| 'sales_today'
	| 'sales_inbox'
	| 'sales_person'
	| 'sales_calls'
	| 'sales_board';

export const TOPICS: readonly Topic[] = [
	'project',
	'planning',
	'schedule',
	'versions',
	'comments',
	'review',
	'history',
	'work',
	'notices',
	'access',
	'sales_today',
	'sales_inbox',
	'sales_person',
	'sales_calls',
	'sales_board'
];

export interface LiveChange {
	t: Topic;
	p: string | null;
	s: string | null;
}

/** Plan 6's page keys (ruling 3). */
export const PLAN6_KEYS = ['app:client-home', 'app:client-progress'] as const;

/** The `depends()` keys a hint refreshes. `access` refreshes everything (handled apart). */
export function keysFor(c: LiveChange): string[] {
	const keys: string[] = [];
	switch (c.t) {
		case 'comments':
			keys.push('app:comments', 'app:feedback');
			break;
		case 'versions':
		case 'review':
			keys.push('app:versions', 'app:feedback', ...PLAN6_KEYS);
			break;
		case 'notices':
			keys.push('app:notices');
			break;
		case 'access':
			break;
		case 'sales_today':
		case 'sales_inbox':
		case 'sales_calls':
		case 'sales_board':
			keys.push(`app:${c.t}`);
			break;
		case 'sales_person':
			keys.push('app:sales_person');
			if (c.s) keys.push(`app:sales_person:${c.s}`);
			break;
	}
	if (c.t === 'project' || c.t === 'planning' || c.t === 'history') {
		if (c.p) keys.push(`app:project:${c.p}`, `app:history:${c.p}`);
		keys.push('app:home', ...PLAN6_KEYS);
	}
	if (c.t === 'schedule' || c.t === 'planning' || c.t === 'work') {
		keys.push('app:schedule', 'app:work');
	}
	return [...new Set(keys)];
}

/**
 * API paths whose page loads a hint makes stale: today's project pages declare no `depends()`
 * key, so the invalidator also matches the URLs their loads fetched (`invalidate(url => …)`).
 * A path matches itself and everything below it.
 */
export function pathsFor(c: LiveChange): string[] {
	const paths: string[] = [];
	if (c.p && c.t !== 'comments' && c.t !== 'notices' && c.t !== 'access' && !c.t.startsWith('sales_')) {
		paths.push(`/api/projects/${c.p}`);
	}
	// The schedule window and My work refresh themselves (`onLive`), without rerunning their
	// page loads.
	return paths;
}

/** Whether `path` (an API pathname) is `prefix` or below it. */
export function underPath(path: string, prefix: string): boolean {
	return path === prefix || path.startsWith(prefix + '/');
}

/** Parse a `change` event's data; anything malformed is `null`. */
export function parseChange(data: string): LiveChange | null {
	try {
		const v = JSON.parse(data) as Record<string, unknown>;
		if (!TOPICS.includes(v.t as Topic)) return null;
		const id = (x: unknown) => (typeof x === 'string' ? x : null);
		return { t: v.t as Topic, p: id(v.p), s: id(v.s) };
	} catch {
		return null;
	}
}
