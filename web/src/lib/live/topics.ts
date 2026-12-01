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
	| 'access';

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
	'access'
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
	if (c.p && c.t !== 'comments' && c.t !== 'notices' && c.t !== 'access') {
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
