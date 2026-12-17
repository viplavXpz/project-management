/**
 * The helper's part of the Create screen (AI helper plan, Phase 3): a draft the helper filled in
 * from a description opens here by its id (`GET /api/projects/draft/{id}`), and the values it
 * filled in are marked until the person changes them. Pure, so the unit tests run it in Node.
 */
import type { components } from '$lib/api/schema';
import type { ProjectDraft } from './draft';

type S = components['schemas'];
export type HelperDraft = S['HelperDraft'];
export type ResolveNote = S['ResolveNote'];
export type DraftRef = S['DraftRef'];

/** What the screen keeps of a helper's draft: the parts it filled in, as it filled them. */
export interface HelperFill {
	id: string;
	fields: string[];
	/** The draft as the helper left it: a part stays marked while it still holds this value. */
	draft: ProjectDraft;
	notes: ResolveNote[];
}

export function fillOf(h: HelperDraft): HelperFill {
	return { id: h.id, fields: h.helper_fields, draft: h.draft, notes: h.notes };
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
		case 'too_many':
			return 'Some of what was described did not fit in one project and was left out.';
		default:
			return '';
	}
}
