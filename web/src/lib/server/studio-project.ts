import type { components } from '$lib/api/schema';
import type {
	ContactView,
	DateChange,
	DelayFlag,
	PeopleStudio,
	Person,
	StudioMilestone,
	StudioPlan,
	StudioProjectPerson
} from '$lib/project/types';

/** Reads one path under `/api/projects/{id}`; with `optional`, a 404 is null. */
type Get = <T>(path: string, optional?: boolean) => Promise<T | null>;
export type StudioProjectData = Awaited<ReturnType<typeof loadStudioProject>>;

/** Everything the studio's project page shows. Parts a person may not see are null or empty. */
export async function loadStudioProject(id: string, get: Get, caps: Set<string>, previewing: boolean) {
	// The overview first: a project that does not exist (or is not theirs) is the plain not-found
	// page before anything else is asked. The rest is independent: ask at once.
	const overview = (await get<components['schemas']['ProjectOverview']>('/overview'))!;
	const [milestones, plan, dateChanges, flags, people, projectPeople, studioPeople, contact, delays] = await Promise.all([
		get<StudioMilestone[]>('/milestones').then((x) => x ?? []),
		get<StudioPlan>('/plan').then((x) => x!),
		get<DateChange[]>('/date-changes').then((x) => x ?? []),
		caps.has('delay_flag.view') ? get<DelayFlag[]>('/delay-flags', true).then((x) => x ?? []) : [],
		caps.has('task.assign') ? get<Person[]>('/assignable-people', true).then((x) => x ?? []) : [],
		// A preview is read-only: the people list is read by a changing right (client.invite), so asking only fails.
		caps.has('client.invite') && !previewing ? get<PeopleStudio>('/people', true) : null,
		caps.has('task.assign') && caps.has('people.view_artist_names') ? get<StudioProjectPerson[]>('/studio-people', true) : null,
		get<ContactView>('/contact', true),
		// 0126-0128: what the portal suggests about delays, and the pause.
		get<components['schemas']['DelaysView']>('/delays', true)
	]);
	return {
		side: 'studio' as const,
		id,
		project: overview.project,
		overview,
		milestones,
		plan,
		dateChanges,
		flags,
		people,
		projectPeople,
		studioPeople,
		contact,
		delays,
		can: [...caps],
		previewing
	};
}
