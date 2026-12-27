/**
 * The words of the studio's lists (home and project page): one sentence per thing, one quiet line
 * of facts, and the button that does it. The rows come from the server as data (`GET
 * /api/home/studio`, `…/overview`); nothing here decides what is listed.
 */
import type { components } from '$lib/api/schema';
import { rowDay } from '$lib/format';
import type { Subject } from '$lib/said/said';

type S = components['schemas'];
/** `set_date` is the project page's own: the dates of the milestone's row. */
export type HomeAction = S['HomeAction'] | 'set_date';
/** A row of the server, or one the project page makes from its milestones (`own`, see now.ts). */
export type Thing = Omit<S['StudioItem'], 'actions'> & {
	actions: HomeAction[];
	own?: {
		/** Late work: who is on it. */
		who?: string[];
		/** Nobody on several milestones: their names, on one line. */
		names?: string[];
	};
};
export type Running = S['RunningProject'];

const DAY = 86_400_000;
const at = (day: string) => Date.UTC(Number(day.slice(0, 4)), Number(day.slice(5, 7)) - 1, Number(day.slice(8, 10)));
export const daysBetween = (from: string, to: string): number => Math.round((at(to) - at(from)) / DAY);
const n = (count: number, one: string, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/** "yesterday", "3 days ago": how long something has been waiting. */
export function ago(day: string | null | undefined, today: string): string {
	if (!day) return '';
	const d = daysBetween(day, today);
	if (d <= 0) return 'today';
	return d === 1 ? 'yesterday' : `${d} days ago`;
}

/** "due today", "due tomorrow", "due Fri 4 Dec". Late is its own word, see `lateText`. */
export function dueText(day: string | null | undefined, today: string): string {
	if (!day || day < today) return '';
	const d = daysBetween(today, day);
	return d === 0 ? 'due today' : d === 1 ? 'due tomorrow' : `due ${rowDay(day, today)}`;
}

/** "Version 2" as the client reads it, else the studio's "Draft 3". */
export const versionName = (t: Pick<Thing, 'client_number' | 'version_number'>): string =>
	t.client_number ? `Version ${t.client_number}` : t.version_number ? `Draft ${t.version_number}` : 'the version';

/** "Mon 7 Dec" or "Mon 7 Dec to Wed 9 Dec". */
export function rangeText(from: string | null | undefined, to: string | null | undefined, today: string): string {
	if (!from) return '';
	return !to || from === to ? rowDay(from, today) : `${rowDay(from, today)} to ${rowDay(to, today)}`;
}

const names = (list: string[]) => (list.length <= 1 ? (list[0] ?? '') : `${list.slice(0, -1).join(', ')} and ${list.at(-1)}`);

/** What it is, in one sentence. */
export function thingSentence(t: Thing, today: string): string {
	const client = t.client_company_name ?? 'The client';
	const what = t.milestone_name ?? 'the project';
	switch (t.kind) {
		case 'late_work':
			return `${what} is ${n(t.overdue_days ?? 0, 'day')} late`;
		case 'plan_question':
			return `${t.asked_by_name ?? client} has a question about the plan`;
		case 'extra_round':
			return `${client} asks for an extra round`;
		case 'unassigned_feedback':
			return `${n(t.comment_ids?.length ?? 0, 'comment')} on ${what}, ${versionName(t)}`;
		case 'version_ready_to_share':
			if (t.actions.includes('release_final')) return 'The final files are ready to deliver';
			return t.taken_back ? `${versionName(t)} of ${what} was taken back` : `Draft ${t.version_number ?? ''} of ${what} is ready`;
		case 'client_late':
			return `Feedback on ${what} came ${n(t.overdue_days ?? 0, 'day')} late`;
		case 'nobody_on_it':
			return t.own?.names ? `${t.own.names.length} milestones have nobody on them` : `${what} has nobody on it`;
		case 'plan_not_sent':
			return t.plan_update ? 'The plan changed and was not sent' : 'The plan was not sent yet';
		case 'client_not_signed_in': {
			const people = t.invited ?? [];
			const who = names(people.map((p) => p.name));
			if (people.length > 0 && people.every((p) => p.expired)) return `The invitation to ${who} ran out`;
			return `${who} ${people.length === 1 ? 'has' : 'have'} not signed in yet`;
		}
		case 'double_booking':
			// The days are in the title: two rows for one person read apart at once.
			return `${t.person_name ?? 'Someone'} is double-booked, ${rangeText(t.from, t.to, today)}`;
		case 'delivered_archive':
			return t.since_on ? `Delivered ${ago(t.since_on, today)}` : 'Delivered';
		case 'confirm_plan':
			return `${client}: confirm the ${t.plan_update ? 'new plan' : 'plan'}`;
		case 'decide_date_change':
			if (t.change_kind === 'remove') return `${client}: answer about taking ${what} off the plan`;
			if (t.change_kind === 'make_internal') return `${client}: answer about ${what} becoming internal`;
			return `${client}: answer the new date for ${what}`;
		case 'review':
			return `${client}: review ${what}, ${versionName(t)}`;
	}
}

/** The quiet line under it, without the project (the row draws that as a link). */
export function thingFacts(t: Thing, today: string): string[] {
	const out: string[] = [];
	// The bar (`DayBar`) says when a waiting row is due; it replaces the day here and the late word.
	const due = t.urgency ? '' : dueText(t.due_on, today);
	switch (t.kind) {
		case 'late_work':
			if (t.own) {
				out.push(`due ${rowDay(t.due_on, today)}`, t.own.who?.length ? `${names(t.own.who)} ${t.own.who.length === 1 ? 'is' : 'are'} on it` : 'nobody is on it');
				break;
			}
			out.push(`agreed for ${rowDay(t.due_on, today)}`, t.client_reason ? `the client reads: “${t.client_reason}”` : t.client_told ? 'the client was told why' : 'the client was not told why');
			break;
		case 'plan_question':
			out.push(`“${t.question ?? ''}”`);
			break;
		case 'extra_round':
			out.push(`round ${t.round_number ?? ''} on ${t.milestone_name ?? ''}`, n(t.comment_count ?? 0, 'comment'), ago(t.since_on, today));
			break;
		case 'client_late':
			out.push(`due ${rowDay(t.due_on, today)}`, `came ${rowDay(t.arrived_on, today)}`);
			break;
		case 'plan_not_sent':
			if (t.dates_to_set) out.push(`${n(t.dates_to_set, 'milestone')} still ${t.dates_to_set === 1 ? 'has' : 'have'} template dates`);
			else out.push(ago(t.since_on, today));
			break;
		case 'client_not_signed_in':
			out.push(`invited ${ago(t.since_on, today)}`, due);
			break;
		case 'double_booking': {
			// Two names and "and 2 more": the whole list is on the Schedule.
			const total = t.booked_count ?? t.booked?.length ?? 0;
			const booked = (t.booked ?? []).slice(0, 2).map((b) => `${b.name} (${b.project_name})`);
			const more = total - booked.length;
			out.push(more > 0 ? `${booked.join(', ')} and ${more} more overlap` : total > 1 ? `${names(booked)} overlap` : names(booked));
			break;
		}
		case 'delivered_archive':
			break;
		case 'nobody_on_it':
			if (t.own?.names) out.push(t.own.names.length <= 3 ? names(t.own.names) : `${t.own.names.slice(0, 3).join(', ')} and ${t.own.names.length - 3} more`);
			if (t.due_on) out.push(t.due_on > today ? `starts ${rowDay(t.due_on, today)}` : t.due_on === today ? 'starts today' : `started ${rowDay(t.due_on, today)}`);
			break;
		case 'decide_date_change':
			if (t.change_kind === 'move') out.push(`${rowDay(t.from, today)} to ${rowDay(t.to, today)}`);
			if (t.blocked_by_plan) out.push('after the plan');
			out.push(due);
			break;
		case 'version_ready_to_share':
			// Where QC stands, for a review version the Lead Artist may share.
			if (t.qc) out.push(t.qc.passed ? (t.qc.by ? `QC passed by ${t.qc.by.trim().split(/\s+/)[0]}` : 'QC passed') : 'Not checked');
			out.push(due || (t.overdue_days || t.urgency ? '' : ago(t.since_on, today)));
			break;
		default:
			out.push(due || (t.overdue_days || t.urgency ? '' : ago(t.since_on, today)));
	}
	if (t.client_can_answer === false) {
		const invited = t.waiting_for ?? [];
		out.push(invited.length > 0 ? `waiting for ${names(invited)} to sign in` : 'nobody there can answer in the portal');
	}
	return out.filter(Boolean);
}

/** "2 days late", for the things that were due; its own word so it can carry a shape and colour. */
export function lateText(t: Thing): string {
	if (t.urgency || !t.overdue_days || t.kind === 'late_work' || t.kind === 'client_late') return '';
	// Beside a comment count "7 days late" read as the comments being late: it is the review.
	if (t.kind === 'unassigned_feedback' || t.kind === 'extra_round') return `review ${n(t.overdue_days, 'day')} late`;
	return `${n(t.overdue_days, 'day')} late`;
}

/** What waits on a client: the title is the client's step alone ("Kestrel Films: answer the new
 *  date for Final delivery"), and the project goes to `thingWhere`'s line, not in front of it
 *  ("Alpha (started Tue 24 Nov): Kestrel Films: answer the new date for Final delivery": two
 *  colons over four lines, round 3, ui 12). */
const CLIENT_STEP = new Set<Thing['kind']>(['confirm_plan', 'decide_date_change', 'review']);

/** The project of a client's step in a list of many projects (the title then says only the
 *  step); empty for every other row, whose title starts with its project. */
export function thingWhere(t: Pick<Thing, 'kind' | 'project_name'>, withProject: boolean): string {
	return withProject && t.project_name && CLIENT_STEP.has(t.kind) ? t.project_name : '';
}

/** A row's sentence with its project in front ("Alpha: the plan was not sent yet") for lists of many projects. */
export function thingTitle(t: Thing, today: string, withProject: boolean): string {
	const sentence = thingSentence(t, today);
	if (!withProject || !t.project_name || t.kind === 'double_booking') return sentence;
	if (CLIENT_STEP.has(t.kind)) return sentence;
	// Only the app's own opening words lose their capital; a client's, person's or milestone's name keeps it.
	const rest = /^(The|Feedback|Draft|Delivered|Version) /.test(sentence) ? sentence.charAt(0).toLowerCase() + sentence.slice(1) : sentence;
	return `${t.project_name}: ${rest}`;
}

/** The name of the kind of thing, for the heading over a run of rows ("Plans to send"). */
export function kindHeading(t: Pick<Thing, 'kind'>): string {
	switch (t.kind) {
		case 'late_work':
			return 'Late work';
		case 'client_late':
			return 'Feedback that came late';
		case 'plan_question':
			return 'Questions about the plan';
		case 'extra_round':
			return 'Extra rounds to answer';
		case 'unassigned_feedback':
			return 'Comments to assign';
		case 'version_ready_to_share':
			return 'Ready to share';
		case 'nobody_on_it':
			return 'Nobody on it';
		case 'plan_not_sent':
			return 'Plans to send';
		case 'client_not_signed_in':
			return 'Clients who have not signed in';
		case 'double_booking':
			return 'Double-booked';
		case 'delivered_archive':
			return 'Delivered, to archive';
		case 'confirm_plan':
			return 'Plans to confirm';
		case 'decide_date_change':
			return 'New dates to answer';
		case 'review':
			return 'Versions to review';
	}
}

/**
 * UX 10.2: rows of one kind together, so a heading never shows twice. A kind's group stands where
 * its first (most pressing) row stood in the server's order; inside it the server's order stays.
 */
export function groupByKind<T extends Pick<Thing, 'kind'>>(rows: T[]): T[] {
	const groups = new Map<string, T[]>();
	for (const r of rows) {
		const h = kindHeading(r);
		const g = groups.get(h);
		if (g) g.push(r);
		else groups.set(h, [r]);
	}
	return [...groups.values()].flat();
}

/** The rows in the server's order with a heading wherever the kind changes; none when the list is short or all one kind. */
export function withHeadings<T extends Pick<Thing, 'kind'>>(rows: T[], minRows = 4): ({ heading: string; count: number } | { row: T })[] {
	const kinds = new Set(rows.map((r) => kindHeading(r)));
	if (rows.length < minRows || kinds.size < 2) return rows.map((row) => ({ row }));
	const out: ({ heading: string; count: number } | { row: T })[] = [];
	for (let i = 0; i < rows.length; i++) {
		const h = kindHeading(rows[i]);
		if (i === 0 || kindHeading(rows[i - 1]) !== h) {
			let count = 0;
			while (i + count < rows.length && kindHeading(rows[i + count]) === h) count++;
			out.push({ heading: h, count });
		}
		out.push({ row: rows[i] });
	}
	return out;
}

/** The button of each action, named by what it does. */
export function actionLabel(a: HomeAction, t: Thing): string {
	const count = t.comment_ids?.length ?? 0;
	switch (a) {
		case 'write_reason':
			return 'Write the reason';
		case 'answer_plan_question':
			return 'Mark as answered';
		case 'assign_comments':
			return `Assign ${n(count, 'comment')}`;
		case 'share_version':
			return 'Check and share';
		case 'release_final':
			return 'Deliver files';
		case 'decide_extra_round':
			return 'Answer';
		case 'send_plan':
			return t.dates_to_set ? 'Set the dates' : t.plan_update ? 'Send the new plan' : 'Send the plan';
		case 'ask_new_date':
			return 'Ask for a new date';
		case 'move_dates':
			return 'Move dates?';
		case 'settle_delay':
			return 'Keep the dates';
		case 'copy_message':
			return 'Copy message';
		case 'resend_invitation':
			return 'Invite again';
		case 'fix_double_booking':
			// The Schedule opens on this clash: its dialog gives one of the jobs to someone who is free.
			return 'Reassign';
		case 'archive_project':
			return 'Archive';
		case 'record_answer':
			return "Record the client's answer";
		case 'assign_people':
			return 'Assign';
		case 'set_date':
			return 'Set a new date';
	}
}

/** What "Record the client's answer" is about when it is pressed on this row. */
export function subjectOf(t: Thing): Subject | null {
	if (t.kind === 'confirm_plan') return { kind: 'plan' };
	if (t.kind === 'decide_date_change' && t.request_id) return { kind: 'date', id: t.request_id };
	if (t.kind === 'review' && t.version_id) return { kind: 'version', id: t.version_id };
	return null;
}

/** Why a project is late or at risk (studio only: a client never gets a reason code). */
export function healthText(health: S['Health'], r: S['HealthReasonView'] | null | undefined, today?: string): string {
	if (health === 'on_track') return 'On track';
	const word = health === 'late' ? 'Late' : 'At risk';
	const m = r?.milestone_name ?? 'a milestone';
	switch (r?.code) {
		case 'milestone_late':
			return `${word}: ${m} was due ${rowDay(r.due_on, today)}`;
		case 'date_change_waiting':
			return r.asked_date
				? `${word}: the move of ${m} to ${rowDay(r.asked_date, today)} is not answered yet`
				: `${word}: the change to ${m} is not answered yet`;
		case 'version_after_agreed':
			return `${word}: the next version of ${m} is planned for ${rowDay(r.expected_on, today)}, agreed ${rowDay(r.due_on, today)}`;
		case 'milestone_overrun':
			return `${word}: ${m} is ${n(r.overdue_days ?? 0, 'day')} late`;
		default:
			return word;
	}
}

/** The Find box: every typed word must be in the project's name or its client's. */
export function matches(query: string, ...text: (string | null | undefined)[]): boolean {
	const hay = text.filter(Boolean).join(' ').toLowerCase();
	return query.toLowerCase().split(/\s+/).filter(Boolean).every((w) => hay.includes(w));
}

/** One visible action per row: the first is shown, the rest wait in the row's "⋯" menu. */
export function splitActions<T>(actions: T[]): { shown: T | null; more: T[] } {
	return { shown: actions[0] ?? null, more: actions.slice(1) };
}

/** The order a row shows its actions in: the server's, but "Copy message" goes last (it is a helper, never the row's main action). */
export function orderActions(actions: HomeAction[]): HomeAction[] {
	return [...actions.filter((a) => a !== 'copy_message'), ...actions.filter((a) => a === 'copy_message')];
}

/** The dot of a row: red when something is wrong or late, blue when a client holds it, else orange (the person's move). */
export function thingTone(t: Pick<Thing, 'kind' | 'key'>, waitingKeys: ReadonlySet<string>): 'red' | 'orange' | 'blue' {
	if (t.kind === 'late_work' || t.kind === 'client_late' || t.kind === 'double_booking') return 'red';
	return waitingKeys.has(t.key) ? 'blue' : 'orange';
}

/** The dot's word, for hover and screen readers (the colour alone says nothing). */
export function thingToneWord(t: Pick<Thing, 'kind' | 'key'>, waitingKeys: ReadonlySet<string>): string {
	if (t.kind === 'double_booking') return 'Double-booked';
	const tone = thingTone(t, waitingKeys);
	return tone === 'red' ? 'Late' : tone === 'blue' ? 'Waiting on the client' : 'Your move';
}

/**
 * A row's button and its "…": the button is the row's own work; recording the client's answer and
 * copying the message are always in "…" (a row may have no button at all).
 */
export function rowActions(actions: HomeAction[]): { shown: HomeAction | null; more: HomeAction[] } {
	const ordered = orderActions(actions);
	const shown = ordered.find((a) => a !== 'record_answer' && a !== 'copy_message') ?? null;
	return { shown, more: ordered.filter((a) => a !== shown) };
}
