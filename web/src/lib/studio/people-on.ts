/** Who works on a milestone: the choices, the names, and saving them (a row and the side panel). */
import { sendJson } from '$lib/api/client';
import { askAccessEnds } from '$lib/project/access-ends';
import { personHint } from '$lib/project/person-hint';
import type { Person, StudioMilestone } from '$lib/project/types';
import type { Option } from '$lib/ui/types';

type M = Pick<StudioMilestone, 'assignees' | 'tasks'>;

/** Someone whose access ended stays in the list, so they can be taken off; nobody new is offered them. */
export function peopleOptions(m: M, people: Person[]): Option[] {
	return [
		...people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined })),
		...(m.assignees ?? [])
			.filter((a) => !people.some((p) => p.user_id === a.user_id))
			.map((a) => ({ value: a.user_id, label: a.name.endsWith('(deactivated)') ? a.name : `${a.name} (access ended)` }))
	];
}

/** The people of a milestone's tasks, each once. */
export const namesFromTasks = (m: M): string[] => [...new Set((m.tasks ?? []).map((t) => t.assignee?.name).filter((n): n is string => !!n))];

/** Nobody works on it yet. */
export const nobodyOn = (m: M): boolean => (m.assignees ?? []).length === 0 && !(m.tasks ?? []).some((t) => !!t.assignee);

/** Someone losing the project with their last work here is named and asked about first; null: they said no. */
export async function savePeople(projectId: string, milestoneId: string, user_ids: string[]): Promise<Response | null> {
	const url = `/api/projects/${projectId}/milestones/${milestoneId}/assignees`;
	const put = (accept: boolean) => sendJson(fetch, 'PUT', url, accept ? { user_ids, accept_access_ends: true } : { user_ids });
	const res = await put(false);
	if (res.status !== 409) return res;
	const code = ((await res.clone().json().catch(() => null)) as { error?: string } | null)?.error ?? null;
	const agreed = await askAccessEnds({ status: 'error', message: '', code, res: res.clone() });
	return agreed === null ? res : agreed ? put(true) : null;
}
