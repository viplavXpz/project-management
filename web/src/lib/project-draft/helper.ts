/**
 * The helper's part of the Create screen (AI helper plan, Phase 3): a draft the helper filled in
 * from a description opens here by its id (`GET /api/projects/draft/{id}`), and the values it
 * filled in are marked until the person changes them. Pure, so the unit tests run it in Node.
 */
import type { components } from '$lib/api/schema';
import type { PlanEdit, ProjectDraft } from './draft';

type S = components['schemas'];
export type HelperDraft = S['HelperDraft'];
export type ResolveNote = S['ResolveNote'];
export type DraftRef = S['DraftRef'];

/** The Create screen, as the helper's boxes (Describe, and the Ask panel) reach it. */
export interface DraftScreen {
	/** Before a message goes: what is on the screen is saved; its stored draft's id, if there is one. */
	ready(): Promise<string | null>;
	/** The helper made or changed a draft: true when it is the one on the screen, which now shows it. */
	drafted(draft: DraftRef): Promise<boolean>;
}

/** What the screen keeps of a helper's draft: the parts it filled in, as it filled them. */
export interface HelperFill {
	id: string;
	/** The stored draft's version as it was read. */
	version: number;
	fields: string[];
	/** The draft as the helper left it: a part stays marked while it still holds this value. */
	draft: ProjectDraft;
	notes: ResolveNote[];
}

export function fillOf(h: HelperDraft): HelperFill {
	return { id: h.id, version: h.version, fields: h.helper_fields, draft: h.draft, notes: h.notes };
}

/** The people on one row of the plan: its own, and those put on it by its place. */
function peopleAt(d: ProjectDraft, row: number): string[] {
	const own = d.milestones?.[row]?.people ?? [];
	const placed = (d.assignments ?? []).filter((a) => a.row === row).flatMap((a) => a.people);
	return [...new Set([...own, ...placed])].sort();
}

/** The value of one part of a draft, as `helper_fields` names it. */
export function valueAt(d: ProjectDraft, field: string): unknown {
	const people = /^milestones\[(\d+)\]\.people$/.exec(field);
	if (people) return peopleAt(d, Number(people[1]));
	const row = /^milestones\[(\d+)\]$/.exec(field);
	if (row) {
		const m = d.milestones?.[Number(row[1])];
		return m ? { name: m.name.trim(), kind: m.kind, start: m.start ?? null, end: m.end ?? null } : undefined;
	}
	const client = /^client_people\[(\d+)\]$/.exec(field);
	if (client) {
		const p = d.client_people?.[Number(client[1])];
		return p ? { name: p.name.trim(), contact: p.contact.trim() } : undefined;
	}
	const v = (d as Record<string, unknown>)[field];
	return field === 'name' || field === 'brief_note' || field === 'job_type' ? (typeof v === 'string' ? v.trim() : v) : v;
}

/** The helper filled `field` in and the draft still holds what it filled. */
export function filledByHelper(fill: HelperFill | null, current: ProjectDraft, field: string): boolean {
	if (!fill || !fill.fields.includes(field)) return false;
	return JSON.stringify(valueAt(current, field)) === JSON.stringify(valueAt(fill.draft, field));
}

/** The marks after the plan's rows changed places: each goes with its row, a removed row's go. */
export function moveFill(fill: HelperFill | null, order: PlanEdit['order']): HelperFill | null {
	if (!fill) return null;
	const was = fill.draft;
	const people = order.flatMap((from, row) => (from === null || peopleAt(was, from).length === 0 ? [] : [{ row, people: peopleAt(was, from) }]));
	const fields = fill.fields.flatMap((f) => {
		const m = /^milestones\[(\d+)\](.*)$/.exec(f);
		if (!m) return [f];
		const row = order.indexOf(Number(m[1]));
		return row < 0 ? [] : [`milestones[${row}]${m[2]}`];
	});
	const draft: ProjectDraft = { ...was, assignments: people };
	if (was.milestones) {
		draft.milestones = order.map((from) => {
			const { people: _, ...rest } = (from === null ? undefined : was.milestones?.[from]) ?? { name: '', kind: 'internal' as const };
			return rest;
		});
	}
	return { ...fill, fields, draft };
}

const PARTS: Record<string, string> = {
	company: 'the company',
	name: 'the project name',
	delivery_date: 'the delivery date',
	template_id: 'the plan',
	milestones: 'the plan',
	brief_note: 'the brief note',
	client_people: 'the people at the client',
	job_type: 'the kind of project',
	round_limit: 'the review rounds',
	round_mode: 'how review rounds are counted',
	feedback_send_mode: 'who sends feedback',
	share_by: 'who shares with the client',
	qc_required: 'QC'
};
/** A part of the draft in words ("the delivery date"). */
export const partName = (field: string): string => PARTS[field] ?? (/^[a-z_]+$/.test(field) ? 'a setting' : field);

/** What the helper was given and could not use, in words. */
export function noteText(n: ResolveNote): string {
	const who = n.given;
	switch (n.code) {
		case 'ambiguous_person':
			return `${who} could be ${n.candidates?.join(' or ') ?? 'more than one person'}: choose on the plan.`;
		case 'unknown_person':
			return `${who} is not someone you can put on this project.`;
		case 'ambiguous_template':
			return `The template "${who}" could be ${n.candidates?.join(' or ') ?? 'more than one'}.`;
		case 'unknown_template':
			return `There is no plan template called "${who}".`;
		case 'ambiguous_milestone':
			return `The plan has more than one milestone called "${who}": choose the people on the plan.`;
		case 'unknown_milestone':
			return `The plan has no milestone called "${who}".`;
		case 'contact_missing':
			return `${who} was left out: there was no email or number for them.`;
		case 'contact_not_typed':
			return `${who} was left out: the helper may only use an email or number you typed.`;
		case 'unknown_role':
			return `There is no client role called "${who}".`;
		case 'invalid_date':
			return `"${who}" is not a date.`;
		case 'unknown_client_person':
			return `There is nobody called "${who}" at the client in this draft.`;
		case 'final_delivery_stays':
			return 'The final delivery stays the last milestone. Change the delivery date to move it.';
		case 'people_left_out':
			return `${n.candidates?.join(', ') || 'Someone'} was on ${who}, which is not in the plan any more.`;
		case 'changed_meanwhile':
			return `You changed ${partName(who)} while the helper was working: yours was kept.`;
		case 'too_many':
			return 'Some of what was described did not fit in one project and was left out.';
		default:
			return '';
	}
}
