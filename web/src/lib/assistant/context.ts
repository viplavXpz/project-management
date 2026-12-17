/**
 * What the helper is told about the page: its route, project, a title the person would
 * recognise, and the walk-throughs their rights allow (AI helper design 5.1). Pure, so the unit
 * tests run it in Node; the panel feeds it the page's route, params and data.
 */
import { GUIDES } from '$lib/guides/catalogue';
import { guideAllowed, type GuideWho } from '$lib/guides/visible';
import type { GuideDef } from '$lib/guides/types';
import type { PageContext } from './types';

/** The names of a project's tabs, by the last part of the route. */
const TABS: Record<string, string> = {
	versions: 'Versions',
	files: 'Files',
	history: 'History',
	people: 'Team',
	brief: 'Brief',
	delivery: 'Delivery',
	feedback: 'Feedback'
};

/** Pages that are not a project's, by route pattern. */
const PAGES: [string, string][] = [
	['/settings/notifications', 'Settings · Notifications'],
	['/settings/email', 'Settings · Email and calendar'],
	['/settings/people', 'Settings · Staff'],
	['/settings/roles', 'Settings · Roles'],
	['/settings/clients', 'Settings · Client companies'],
	['/settings/calendar', 'Settings · Calendar'],
	['/settings/sales', 'Settings · Sales'],
	['/settings/health', 'Settings · Health'],
	['/settings/ai-helper', 'Settings · AI helper'],
	['/settings/audit', 'Settings · Audit'],
	['/settings/setup', 'Settings · Setup'],
	['/my-work', 'My work'],
	['/schedule', 'Schedule'],
	['/notifications', 'Notifications'],
	['/settings', 'Settings'],
	['/help', 'Help'],
	['/projects', 'Projects']
];

export interface ContextInput {
	/** The route pattern, e.g. '/projects/[id]/versions' (null before the first page). */
	route: string | null;
	params: Record<string, string | undefined>;
	/** The page's own data: a project page has `project.name`. */
	data: Record<string, unknown>;
	who: GuideWho | null | undefined;
	/** The walk-throughs on offer (the catalogue). */
	catalogue?: GuideDef[];
}

/** "Alpha · Versions" on a project's page, "My work" elsewhere. */
export function pageTitle(route: string | null, data: ContextInput['data']): string {
	const r = route ?? '/';
	if (r.startsWith('/projects/[id]')) {
		// Each tab's load names the project its own way: `project.name`, or `name`.
		const d = data as { project?: { name?: string } | null; name?: unknown };
		const name = (d.project?.name ?? (typeof d.name === 'string' ? d.name : '')).trim() || 'this project';
		const rest = r.slice('/projects/[id]'.length).split('/').filter(Boolean)[0];
		return `${name} · ${rest ? (TABS[rest] ?? 'Overview') : 'Overview'}`;
	}
	if (r === '/' || r === '') return 'Home';
	return PAGES.find(([prefix]) => r === prefix || r.startsWith(`${prefix}/`))?.[1] ?? 'the portal';
}

/** The helper's view of the page, with the walk-throughs this person's rights allow. */
export function pageContext(input: ContextInput): PageContext {
	const route = input.route ?? '/';
	const projectId = route.startsWith('/projects/[id]') ? input.params.id : undefined;
	return {
		route,
		...(projectId ? { projectId } : {}),
		title: pageTitle(input.route, input.data),
		guides: (input.catalogue ?? GUIDES)
			.filter((g) => guideAllowed(g, input.who))
			.map((g) => ({ id: g.id, title: g.title, when: g.when }))
	};
}
