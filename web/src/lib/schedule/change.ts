/**
 * Making a change from the schedule, without the browser (Plan 5 S2): the request body, and
 * the meaning of each answer of `POST /api/projects/{id}/schedule/change`. `change.svelte.ts`
 * sends it and drives the dialogs.
 */
import { errorText } from '$lib/admin/errors';
import type { AgreementBody } from '$lib/project/types';
import { formatDay, formatRange } from './dates';
import type { ChangeParts } from './drag';

/**
 * What the person agrees to before a change is written (D4): the sent plan goes back to draft,
 * a task stretches its milestone, or someone's last work here goes and their access with it
 * (gate QA-2).
 */
export type Consent = 'withdraws_sent_plan' | 'extends_milestone' | 'removes_access';

export interface ChangeBar {
	kind: 'milestone' | 'task' | 'band';
	id: string;
	start: string;
	end: string;
	people: string[];
}

export interface ChangeBody {
	item: { kind: 'milestone' | 'task'; id: string };
	dates?: { start: string; end: string };
	assignee?: { from: string | null; to: string | null };
	expected: { start: string; end: string; assignees: string[] };
	accept: Consent[];
	crossing?: CrossingChoice;
}

/** What to do when a client date is in the way (S3): ask the client, or record their agreement. */
export type CrossingChoice =
	| { mode: 'ask'; reason: string }
	| { mode: 'record'; agreed: AgreementBody; reason?: string };

/** The request for `parts` on `bar`, carrying what the person saw so a stale change is a 409. */
export function buildBody(
	bar: ChangeBar,
	parts: ChangeParts,
	accept: Consent[],
	crossing?: CrossingChoice
): ChangeBody {
	const body: ChangeBody = {
		item: { kind: bar.kind === 'task' ? 'task' : 'milestone', id: bar.id },
		expected: { start: bar.start, end: bar.end, assignees: [...bar.people] },
		accept
	};
	if (parts.dates) body.dates = parts.dates;
	if (parts.assignee) body.assignee = parts.assignee;
	if (crossing) body.crossing = crossing;
	return body;
}

export type Warning =
	| { type: 'double_booked'; person: string; start: string; end: string; with: { kind: string; id: string }[] }
	| { type: 'non_working_day'; date: string; holiday?: string | null }
	| { type: 'past_access_end'; person: string; ends_on: string };

export interface Crossing {
	milestone: string;
	milestone_name: string;
	agreed: string;
	wanted: string;
	blocked?: string | null;
	/** The dragged task's name, when a task was dragged (it lives in the milestone). */
	task_name?: string | null;
	/** Where the dragged item lands if the client agrees to "Ask the client". */
	wanted_span: { start: string; end: string };
	can_request: boolean;
	can_record: boolean;
}

/** Whose access to the project a change would end (their last work there). */
export interface RemovesAccess {
	id: string;
	name: string | null;
}

export type Answer =
	| {
			kind: 'applied';
			warnings: Warning[];
			released: { id: string; name: string | null }[];
			planStatus: string;
			/** "Ask the client": the request raised (the dates did not move). */
			requested: string | null;
			/** "They already agreed": the request recorded for the client. */
			recorded: string | null;
	  }
	| { kind: 'consent'; needs: Consent[]; warnings: Warning[]; removesAccess: RemovesAccess | null }
	/** `needs`: the consents recording the client's agreement would also need. */
	| { kind: 'crossing'; crossing: Crossing; needs: Consent[]; warnings: Warning[] }
	/** Out of date (409 or 404): refresh, and say so. */
	| { kind: 'stale'; message: string }
	/** A rule refused it (422): snap back, with the sentence. */
	| { kind: 'refused'; message: string; code: string | null };

/** What an answer means. */
export async function interpret(res: Response): Promise<Answer> {
	if (res.ok) {
		const body = (await res.json()) as {
			status: 'applied' | 'needs_consent';
			plan_status?: string;
			released?: { id: string; name: string | null }[];
			needs?: Consent[];
			crossing?: Crossing | null;
			removes_access?: RemovesAccess | null;
			requested?: string | null;
			recorded?: string | null;
			warnings?: Warning[];
		};
		const warnings = body.warnings ?? [];
		if (body.status === 'applied') {
			return {
				kind: 'applied',
				warnings,
				released: body.released ?? [],
				planStatus: body.plan_status ?? 'draft',
				requested: body.requested ?? null,
				recorded: body.recorded ?? null
			};
		}
		if (body.crossing) return { kind: 'crossing', crossing: body.crossing, needs: body.needs ?? [], warnings };
		return { kind: 'consent', needs: body.needs ?? [], warnings, removesAccess: body.removes_access ?? null };
	}
	let code: string | null = null;
	try {
		code = ((await res.clone().json()) as { error?: string })?.error ?? null;
	} catch {
		code = null;
	}
	const message = await errorText(res);
	if (res.status === 409 || res.status === 404) {
		return {
			kind: 'stale',
			message: res.status === 409 ? 'Someone else just changed this; the schedule is refreshed.' : message
		};
	}
	return { kind: 'refused', message, code };
}

export interface ConsentContext {
	milestoneName: string;
	barName: string;
	/** The milestone's span now, and the span the change would give it (a task stretching it). */
	was?: { start: string; end: string };
	grows?: { start: string; end: string };
	/** The name of the person whose access would end. */
	person?: string | null;
}

/** The sentence asking for a consent (D4), naming what happens (gates P-5, QA-2). */
export function consentSentence(need: Consent, ctx: ConsentContext): string {
	switch (need) {
		case 'withdraws_sent_plan':
			return `This project's plan is waiting for the client's confirmation. Changing ${ctx.milestoneName} takes the plan back to draft: you will send it to them again.`;
		case 'extends_milestone': {
			const { was, grows } = ctx;
			if (was && grows && grows.end !== was.end) {
				return `This also stretches ${ctx.milestoneName} to end on ${formatDay(grows.end)}, to cover ${ctx.barName}.`;
			}
			if (was && grows && grows.start !== was.start) {
				return `This also stretches ${ctx.milestoneName} to start on ${formatDay(grows.start)}, to cover ${ctx.barName}.`;
			}
			return `This also stretches ${ctx.milestoneName} to cover ${ctx.barName}.`;
		}
		case 'removes_access':
			return `${ctx.person ?? 'This person'} has no other work on this project, so this ends their access to it. They get it back when they are given work here again.`;
	}
}

/** The span a milestone `was` grows to when a task moves to `task` (the two joined). */
export function grownSpan(
	was: { start: string; end: string },
	task: { start: string; end: string }
): { start: string; end: string } {
	return { start: task.start < was.start ? task.start : was.start, end: task.end > was.end ? task.end : was.end };
}

function who(id: string, names: ReadonlyMap<string, string>): string {
	return names.get(id) ?? 'This person';
}

/**
 * The warnings after a change, one sentence each. `free(span)` lists who has nothing booked
 * on those days (the page computes it from the loaded window).
 */
export function warningSentences(
	warnings: Warning[],
	names: ReadonlyMap<string, string>,
	itemNames: ReadonlyMap<string, string>,
	free: (span: { start: string; end: string }) => string[]
): string[] {
	return warnings.map((w) => {
		switch (w.type) {
			case 'double_booked': {
				const others = w.with.map((i) => itemNames.get(i.id)).filter((n): n is string => !!n);
				let text = `${who(w.person, names)} is now double-booked ${formatRange(w.start, w.end)}`;
				if (others.length) text += ` with ${others.join(', ')}`;
				const free_ = free({ start: w.start, end: w.end }).filter((n) => n !== names.get(w.person));
				if (free_.length) text += ` · ${free_.length} ${free_.length === 1 ? 'other' : 'others'} free then: ${free_.join(', ')}`;
				return text;
			}
			case 'non_working_day':
				return w.holiday
					? `${formatDay(w.date)} is a holiday (${w.holiday}).`
					: `${formatDay(w.date)} is not a working day.`;
			case 'past_access_end':
				return `${who(w.person, names)}'s access to the studio ends on ${formatDay(w.ends_on)}.`;
		}
	});
}
