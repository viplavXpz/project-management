/** "Give all to…": one person on every open milestone, in one save (`PUT …/plan/table`). */
import type { components } from '$lib/api/schema';
import type { StudioMilestone } from '$lib/project/types';

type Body = Pick<components['schemas']['PlanTableBody'], 'rows' | 'remove'>;
type M = Pick<StudioMilestone, 'id' | 'status' | 'tasks' | 'assignees'>;

/** A milestone split into tasks takes its people from them; a finished one keeps who made it. */
export const givable = <T extends M>(milestones: T[]): T[] => milestones.filter((m) => m.status !== 'done' && (m.tasks ?? []).length === 0);

const body = (milestones: M[], people: (m: M) => string[] | null): Body => ({
	rows: milestones.map((m) => {
		const user_ids = people(m);
		return user_ids ? { id: m.id, user_ids } : { id: m.id };
	}),
	remove: []
});

const has = (m: M, id: string) => (m.assignees ?? []).length === 1 && m.assignees![0].user_id === id;

export function giveAllBody(milestones: M[], userId: string): Body {
	const open = givable(milestones).filter((m) => !has(m, userId));
	return body(milestones, (m) => (open.includes(m) ? [userId] : null));
}
/** The opposite: each milestone that changed has its own people again. */
export function undoBody(milestones: M[], userId: string): Body {
	const open = givable(milestones).filter((m) => !has(m, userId));
	return body(milestones, (m) => (open.includes(m) ? (m.assignees ?? []).map((a) => a.user_id) : null));
}
