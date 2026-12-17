/**
 * The project page's "Left to do" line (AI helper plan, Phase 2): what a new project still lacks
 * before it runs by itself. Nobody on a milestone, nobody at the client, the plan never sent.
 */

interface Milestone {
	name: string;
	kind: string;
	status: string;
	assignees?: { user_id: string }[] | null;
	tasks?: { assignee?: { user_id: string } | null }[] | null;
}

export interface LeftToDoInput {
	milestones: Milestone[];
	/** People at the client on the project; null when this person may not see them. */
	clientPeople: number | null;
	/** The plan has gone to the client at least once. */
	planEverSent: boolean;
}

const nobodyOn = (m: Milestone) =>
	m.kind !== 'delivery' &&
	m.status !== 'done' &&
	(m.assignees ?? []).length === 0 &&
	!(m.tasks ?? []).some((t) => !!t.assignee);

/** The things left, in a few words each; empty when there are none. */
export function leftToDo({ milestones, clientPeople, planEverSent }: LeftToDoInput): string[] {
	const out: string[] = [];
	const empty = milestones.filter(nobodyOn);
	if (empty.length === 1) out.push(`nobody on ${empty[0].name}`);
	else if (empty.length > 1) out.push(`nobody on ${empty.length} milestones`);
	if (clientPeople === 0) out.push('no client person');
	if (!planEverSent && milestones.length > 0) out.push('plan not sent');
	return out;
}

/** "Left to do: nobody on Lighting, no client person, plan not sent." or ''. */
export function leftToDoLine(input: LeftToDoInput): string {
	const items = leftToDo(input);
	return items.length === 0 ? '' : `Left to do: ${items.join(', ')}.`;
}
