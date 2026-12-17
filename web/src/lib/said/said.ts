/**
 * "Client said…" as plain functions (no Svelte, no network): what can be recorded now, how a pasted
 * message becomes comments, and the words of the button. `ClientSaid.svelte` draws it.
 */
import type { components } from '$lib/api/schema';
import { rowDay } from '$lib/format';
import type { Channel } from '$lib/project/types';

type S = components['schemas'];
export type Overview = S['ProjectOverview'];
type Milestone = S['OverviewMilestone'];

/** What a row, a page or a bar is about; its answers come first in the sheet. */
export type Subject =
	| { kind: 'plan' }
	| { kind: 'date'; id: string }
	| { kind: 'version'; id: string; answer?: 'approve' | 'changes' };

interface ChoiceBase {
	/** Stable: `plan`, `date:<id>:yes`, `version:<id>:approve`, … */
	key: string;
	label: string;
	/** What the answer does, in the words the record shows: read before it is recorded. */
	effect: string[];
	/** Ticking one unticks the other (yes and no, approved and changes). */
	group: string;
	subject: string;
}
export type Choice =
	| (ChoiceBase & { kind: 'plan'; version?: number; dates: { milestone_id: string; due_date: string; name: string }[]; problem?: string })
	/** UX 10.3: they want changes to the sent plan. Nothing is recorded: the plan is changed and sent again. */
	| (ChoiceBase & { kind: 'plan_no' })
	| (ChoiceBase & { kind: 'date'; id: string; approve: boolean })
	| (ChoiceBase & { kind: 'approve'; versionId: string; notMade: number })
	| (ChoiceBase & { kind: 'changes'; versionId: string });

export const subjectKey = (s: Subject): string => (s.kind === 'plan' ? 'plan' : `${s.kind}:${s.id}`);

/** The day the client agrees for a milestone: the agreed one, else the planned end. */
export const dueOf = (m: Pick<Milestone, 'agreed_date' | 'planned_end'>): string => m.agreed_date ?? m.planned_end;

/**
 * Why the plan cannot be sent or recorded yet (the server's own first checks), or null. The
 * sentences name the milestone, so nobody has to look for it.
 */
export function planProblem(
	milestones: Pick<Milestone, 'name' | 'kind' | 'agreed_date' | 'planned_end' | 'dates_placeholder'>[],
	verb: string
): string | null {
	if (milestones.length === 0) return 'Add at least one milestone first.';
	if (milestones.filter((m) => m.kind === 'delivery').length !== 1) return 'The plan needs its final delivery milestone first.';
	const facing = milestones.filter((m) => m.kind !== 'internal');
	const unset = facing.filter((m) => m.dates_placeholder).map((m) => m.name);
	if (unset.length > 0) {
		const names = unset.length === 1 ? unset[0] : `${unset.slice(0, -1).join(', ')} and ${unset.at(-1)}`;
		return `${names} still ${unset.length === 1 ? 'has' : 'have'} the dates the template gave. Set the real dates first.`;
	}
	const broken = facing.findIndex((m, i) => i > 0 && dueOf(m) < dueOf(facing[i - 1]));
	if (broken > 0) {
		return `${facing[broken].name} is due before ${facing[broken - 1].name}, which comes earlier in the list. Move it up, or change its dates, then ${verb}.`;
	}
	return null;
}

/** What a decision about an agreed date does. */
export function decisionEffect(
	kind: S['ChangeKind'],
	name: string,
	from: string,
	to: string | null | undefined,
	approve: boolean
): string {
	if (kind === 'remove') {
		return approve
			? `${name} (agreed for ${rowDay(from)}) comes off the plan. The plan reopens: you then send it to the client again to confirm.`
			: `${name} stays in the plan on ${rowDay(from)}.`;
	}
	if (kind === 'make_internal') {
		return approve
			? `${name} becomes internal without an agreed date (it was ${rowDay(from)}). The plan reopens: you then send it to the client again to confirm.`
			: `${name} stays on ${rowDay(from)}, as agreed.`;
	}
	return approve
		? `${name} moves from ${rowDay(from)} to ${rowDay(to)}. This becomes the agreed date.`
		: `${name} stays on ${rowDay(from)}. The new date is not agreed.`;
}

/** Everything the client can have said now: what waits on them first. */
export function choicesOf(o: Overview, can: { record: boolean; sendPlan: boolean }, planVersion?: number): Choice[] {
	if (!can.record || o.project.archived) return [];
	const out: Choice[] = [];
	const status = o.project.plan_status;
	if (status === 'sent' || (status === 'draft' && can.sendPlan && o.milestones.length > 0)) {
		const facing = o.milestones.filter((m) => m.kind !== 'internal');
		out.push({
			kind: 'plan',
			key: 'plan',
			group: 'plan',
			subject: 'plan',
			label: status === 'sent' ? 'Yes to the plan' : 'Yes to the plan (it was not sent)',
			version: status === 'sent' ? planVersion : undefined,
			dates: facing.map((m) => ({ milestone_id: m.id, due_date: dueOf(m), name: m.name })),
			effect: ['These dates become agreed:', ...facing.map((m) => `${m.name}: ${rowDay(dueOf(m))}`)],
			problem: planProblem(o.milestones, 'record') ?? undefined
		});
		// UX 10.3: a client who says no to the dates can be answered too.
		if (status === 'sent' && can.sendPlan) {
			out.push({
				kind: 'plan_no',
				key: 'plan:no',
				group: 'plan',
				subject: 'plan',
				label: 'No, they want changes to the plan',
				effect: [
					'Change the plan, then send it again. Changing a client milestone takes the sent plan back, so they confirm the new one. Until then they keep the plan they have.'
				]
			});
		}
	}
	for (const m of o.milestones) {
		const c = m.pending_change;
		if (!c) continue;
		const [yes, no] =
			c.kind === 'move'
				? [`Yes to ${rowDay(c.to)} for ${m.name}`, `No to ${rowDay(c.to)} for ${m.name}`]
				: c.kind === 'remove'
					? [`Yes, take ${m.name} off the plan`, `No, keep ${m.name} in the plan`]
					: [`Yes, ${m.name} becomes internal`, `No, ${m.name} stays as agreed`];
		for (const approve of [true, false]) {
			out.push({
				kind: 'date',
				key: `date:${c.request_id}:${approve ? 'yes' : 'no'}`,
				group: `date:${c.request_id}`,
				subject: `date:${c.request_id}`,
				id: c.request_id,
				approve,
				label: approve ? yes : no,
				effect: [decisionEffect(c.kind, m.name, c.from, c.to, approve)]
			});
		}
	}
	const open = o.milestones.filter((m) => m.review && ['with_client', 'with_studio', 'extra_pending'].includes(m.review.state));
	const waits = (m: Milestone) => (m.review!.state === 'with_client' ? 0 : 1);
	for (const m of [...open].sort((a, b) => waits(a) - waits(b))) {
		const r = m.review!;
		const what = `${m.name}${r.client_number ? `, Version ${r.client_number}` : ''}`;
		const base = { group: `version:${r.version_id}`, subject: `version:${r.version_id}`, versionId: r.version_id };
		out.push({
			...base,
			kind: 'approve',
			key: `version:${r.version_id}:approve`,
			label: `Approved ${what}`,
			notMade: (m.comments?.open ?? 0) + (m.comments?.done ?? 0),
			effect: ['This completes the review.']
		});
		out.push({ ...base, kind: 'changes', key: `version:${r.version_id}:changes`, label: `Changes to ${what}`, effect: [] });
	}
	return out;
}

/**
 * The ticked set after pressing one answer. Opposites exclude each other, and one recording takes
 * one approval and one version's comments.
 */
export function toggleChoice(ticked: string[], choice: Choice, all: Choice[]): string[] {
	if (ticked.includes(choice.key)) return ticked.filter((k) => k !== choice.key);
	const clash = (other: Choice) =>
		other.group === choice.group ||
		(other.kind === choice.kind && (choice.kind === 'approve' || choice.kind === 'changes'));
	return [...ticked.filter((k) => !all.some((c) => c.key === k && clash(c))), choice.key];
}

// ---- a pasted message ----

export interface Line {
	id: number;
	text: string;
	/** Off: "Not a comment". */
	on: boolean;
	/** The item it is about; '' is the whole version. */
	item: string;
}

/** WhatsApp's own prefix when several messages are copied: "[10:21, 02/12/2026] Riya: ". */
const STAMP = /^\[[^\]]*\d[^\]]*\]\s*[^:]{1,60}:\s*/;
const BULLET = /^(?:[-*•–·]+|\(?\d{1,2}[.)])\s+/;

/** Words that only greet or thank, whatever follows them in a short line. */
const GREETING = /^(?:hi|hey|hello|dear|good (?:morning|afternoon|evening)|namaste)\b[^,.?!]{0,30}[.,!]*$/i;
const THANKS = /^(?:(?:many )?thanks|thank you|thx|cheers|(?:best |kind )?regards|best)\b(?:[\s,]+\w+){0,3}[.!]*$|^(?:ok|okay|sure|great|perfect)(?:[\s,]+\w+)?[.!]*$/i;
const PRAISE = /^(?:(?:hi|hey|hello)\b[^,]{0,30},\s*)?(?:i |we )?(?:really )?(?:love|loved|like|liked|looks? (?:great|good|amazing|lovely))\b[^.?]{0,40}!*$/i;

/** A greeting, thanks, plain praise or a pure question is offered, but not ticked. */
export function isSmallTalk(text: string): boolean {
	const t = text.trim();
	// "Can you make it darker?" asks for work; "When do we see it?" only asks.
	const only = /^[^.!?]+\?+$/.test(t);
	const work = /\b(?:can|could|would|will) (?:you|we|it|this|the)\b|\bplease\b/i.test(t);
	const asks = only && (/^(?:when|who|what|how|why|where|which)\b/i.test(t) || !work);
	return GREETING.test(t) || THANKS.test(t) || PRAISE.test(t) || asks;
}

/** Each line of a message is a comment; greetings and the like start unticked. */
export function splitPaste(message: string): { text: string; on: boolean }[] {
	return message
		.split(/\r?\n/)
		.map((l) => l.trim().replace(STAMP, '').replace(BULLET, '').trim())
		.filter((l) => l !== '')
		.map((text) => ({ text, on: !isSmallTalk(text) }));
}

// ---- how they told you ----

/** The note for the record, written for the person: they may change it. "Other" is theirs to say. */
export const NOTE_FOR: Record<Channel, string> = {
	call: 'Told me on a call',
	meeting: 'Told me in a meeting',
	email: 'Told me by email',
	whatsapp: 'Told me on WhatsApp',
	other: ''
};

/** The note after choosing a channel: only a note nobody changed is replaced. */
export function noteAfter(note: string, via: Channel): string {
	return note.trim() === '' || Object.values(NOTE_FOR).includes(note) ? NOTE_FOR[via] : note;
}

/** The button names its result: "Record 2 comments", "Record approval", "Record 2 answers". */
export function recordLabel(chosen: Choice[], comments: number, others = 0): string {
	const plural = (n: number, one: string) => `${n} ${n === 1 ? one : `${one}s`}`;
	if (chosen.length === 0) return 'Record';
	// "No" to the plan records nothing: it opens the plan once the rest is recorded.
	const recorded = chosen.filter((c) => c.kind !== 'plan_no');
	if (chosen.length > 1 && recorded.length === 1) return recordLabel(recorded, comments, others);
	if (chosen.length > 1) return `Record ${recorded.length} answers`;
	const c = chosen[0];
	if (c.kind === 'plan') return 'Record confirmation';
	if (c.kind === 'plan_no') return 'Change the plan';
	if (c.kind === 'approve') return 'Record approval';
	if (c.kind === 'date') return c.approve ? 'Record yes' : 'Record no';
	if (comments > 0) return `Record ${plural(comments, 'comment')}`;
	return others > 0 ? `Record ${plural(others, 'answer')}` : 'Record comments';
}

/** The toast after it. */
export function recordedText(a: S['RecordedAnswer']): string {
	const parts: string[] = [];
	if (a.plan) parts.push('The plan is confirmed and its dates are agreed.');
	for (const d of a.date_changes) parts.push(d.approved ? 'The new date is agreed.' : 'The old date stays.');
	if (a.feedback) {
		parts.push(
			a.feedback.extra
				? 'Recorded as an extra round: a Lead Artist accepts it before work starts.'
				: a.feedback.number
					? `Recorded as round ${a.feedback.number}.`
					: 'Their answer is recorded.'
		);
	}
	if (a.approval) parts.push('The approval is recorded.');
	return parts.join(' ');
}
