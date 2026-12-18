/**
 * "Before the client sees it": what a plan still lacks before it goes out, each with its own
 * button, on the project page's top while the plan is not with the client. It also says what is
 * there already, so a new project reads as a short list being ticked off.
 */
import { rowDay } from '$lib/format';
import type { PeopleStudio, StudioMilestone } from '$lib/project/types';
import { nobodyOn } from './milestones';

type M = Pick<StudioMilestone, 'id' | 'name' | 'kind' | 'status' | 'planned_start' | 'planned_end' | 'agreed_date' | 'dates_placeholder' | 'assignees' | 'tasks'>;

export type BeforeAction = 'add_milestone' | 'set_dates' | 'add_person' | 'assign';

export interface BeforeItem {
	key: 'milestones' | 'delivery' | 'dates' | 'client' | 'people';
	done: boolean;
	title: string;
	fact?: string;
	action?: { kind: BeforeAction; label: string; milestoneId?: string };
}

export interface BeforeInput {
	milestones: M[];
	client: string;
	/** null when this person may not see the client's people. */
	clientPeople: Pick<PeopleStudio, 'people' | 'has_confirmer'> | null;
	today: string;
	can: { edit: boolean; assign: boolean; invite: boolean; record: boolean };
}

/** Open work with nobody on it. The final delivery is the studio's own press, not someone's work. */
export const unassigned = <T extends Pick<M, 'kind' | 'status' | 'assignees' | 'tasks'>>(milestones: T[]): T[] =>
	milestones.filter((m) => m.kind !== 'delivery' && m.status !== 'done' && nobodyOn(m));

const named = (list: string[]): string => (list.length === 1 ? list[0] : list.length <= 3 ? `${list.slice(0, -1).join(', ')} and ${list.at(-1)}` : `${list.slice(0, 3).join(', ')} and ${list.length - 3} more`);

export function beforeSent({ milestones, client, clientPeople, today, can }: BeforeInput): BeforeItem[] {
	const out: BeforeItem[] = [];
	const add = (label: string) => (can.edit ? { kind: 'add_milestone' as const, label } : undefined);
	const delivery = milestones.find((m) => m.kind === 'delivery');
	if (milestones.length === 0) out.push({ key: 'milestones', done: false, title: 'No milestones yet', fact: 'The last one is the final delivery', action: add('Add the first one') });
	else if (!delivery) out.push({ key: 'delivery', done: false, title: 'The plan has no final delivery', fact: 'It needs one before it can be sent', action: add('Add it') });
	else
		out.push({
			key: 'milestones',
			done: true,
			title: `${milestones.length} ${milestones.length === 1 ? 'milestone' : 'milestones'}, delivery ${rowDay(delivery.agreed_date ?? delivery.planned_end, today)}`
		});

	const template = milestones.filter((m) => m.dates_placeholder && m.kind !== 'internal');
	if (template.length > 0)
		out.push({
			key: 'dates',
			done: false,
			title: template.length === 1 ? `${template[0].name} still has template dates` : `${template.length} milestones still have template dates`,
			fact: 'Set them, or keep them as they are, before sending',
			action: can.edit ? { kind: 'set_dates', label: 'Set the dates', milestoneId: template[0].id } : undefined
		});

	if (clientPeople) {
		const there = clientPeople.people.filter((p) => p.status !== 'withdrawn');
		if (clientPeople.has_confirmer)
			out.push({ key: 'client', done: true, title: there.length === 1 ? `${there[0].name} is added` : `${there.length} people at ${client} are added` });
		else
			out.push({
				key: 'client',
				done: false,
				title: `Nobody at ${client} can sign in to confirm`,
				fact: can.record ? 'Add someone, or record their answer here when they agree' : 'Add someone who can',
				action: can.invite ? { kind: 'add_person', label: 'Add a person' } : undefined
			});
	}

	const empty = unassigned(milestones);
	if (empty.length > 0)
		out.push({
			key: 'people',
			done: false,
			title: empty.length === 1 ? `Nobody is on ${empty[0].name}` : `Nobody is on ${empty.length} milestones`,
			fact: `${empty.length === 1 ? `Starts ${rowDay(empty[0].planned_start, today)}` : named(empty.map((m) => m.name))}. You can send the plan without it`,
			action: can.assign ? { kind: 'assign', label: 'Assign', milestoneId: empty[0].id } : undefined
		});
	return out;
}
