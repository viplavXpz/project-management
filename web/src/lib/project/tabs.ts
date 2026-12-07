/** The pages of one project, as the row of tabs under its title. */
export interface ProjectTab {
	label: string;
	href: string;
	current: boolean;
}

/**
 * The tabs of a project for the studio or the client. `current` is the path being shown
 * (a query, a hash or a trailing slash is ignored; a version's page counts as Versions).
 * The client has no Versions tab: it reaches versions from the overview. `versions: false`
 * (no right to see versions) and `people: false` (the client may not invite) drop a tab.
 */
export function projectTabs(
	id: string,
	current: string,
	side: 'studio' | 'client',
	allow: { versions?: boolean; people?: boolean } = {}
): ProjectTab[] {
	const base = `/projects/${encodeURIComponent(id)}`;
	const path = current.split(/[?#]/)[0].replace(/\/+$/, '');
	const at = (section: string) => path === `${base}/${section}` || path.startsWith(`${base}/${section}/`);
	const list: ProjectTab[] = [{ label: 'Overview', href: base, current: path === base }];
	if (side === 'studio' && allow.versions !== false) list.push({ label: 'Versions', href: `${base}/versions`, current: at('versions') });
	list.push({ label: 'Files', href: `${base}/files`, current: at('files') });
	list.push({ label: 'History', href: `${base}/history`, current: at('history') });
	if (allow.people !== false) list.push({ label: 'People', href: `${base}/people`, current: at('people') });
	return list;
}
