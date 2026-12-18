/** What a milestone's row says (studio): its state in a word, when it is open, its version's line. */
import type { components } from '$lib/api/schema';
import { instantDay, rowDay } from '$lib/format';
import type { StudioMilestone } from '$lib/project/types';
import type { StatusKind } from '$lib/ui/icons';
import { ago, dueText } from './things';

type S = components['schemas'];
export type Row = S['OverviewMilestone'];

const days = (n: number) => `${n} ${n === 1 ? 'day' : 'days'}`;

/** The state in a shape and a word. A review milestone's follows its review. On hold, nothing is late. */
export function stateOf(m: Row, held = false): { kind: StatusKind; text?: string } {
	if (m.status === 'done') return { kind: 'done' };
	const r = m.review;
	if (r?.state === 'with_client') {
		return r.client_overdue_days && !held ? { kind: 'late', text: `Client ${days(r.client_overdue_days)} late` } : { kind: 'with_client' };
	}
	if (r?.state === 'extra_pending') return { kind: 'at_risk', text: 'Extra round to answer' };
	if (m.overdue_days && !held) return { kind: 'late', text: `${days(m.overdue_days)} late` };
	if (r?.state === 'with_studio') return { kind: 'in_progress', text: 'Feedback is in' };
	return { kind: m.status as StatusKind };
}

/** Nobody works on it yet: neither on the whole of it nor on a task. */
export const nobodyOn = (m: Pick<StudioMilestone, 'assignees' | 'tasks'>): boolean =>
	(m.assignees ?? []).length === 0 && !(m.tasks ?? []).some((t) => !!t.assignee);

/** Under way, or with something to look at. */
export function isOpen(m: Row): boolean {
	if (m.status === 'done') return false;
	return m.status === 'in_progress' || !!m.latest_version || (m.comments?.open ?? 0) > 0;
}

/**
 * The line under a milestone's fields: its newest version, or (under way, for someone who may add
 * files) that there is none yet. A milestone that has not started has no line: "Add a version" is in
 * its "…" (owner, 18 Dec 2026). The final delivery's files are under Files.
 */
export function workLine(m: Row, mayAdd: boolean): 'version' | 'none_yet' | 'finals' | null {
	if (m.status === 'done') return null;
	if (m.kind === 'delivery') return isOpen(m) ? 'finals' : null;
	if (m.latest_version) return 'version';
	return mayAdd && m.status === 'in_progress' ? 'none_yet' : null;
}

/** The small line of a finished row: "Approved Tue 8 Dec" or "Done Wed 2 Dec". */
export function finishedLine(m: Row, today: string): string {
	if (m.status !== 'done') return '';
	if (m.latest_version?.is_final && m.latest_version.given_on) return `Delivered ${rowDay(m.latest_version.given_on, today)}`;
	if (m.review?.approved_on) return `Approved ${rowDay(m.review.approved_on, today)}`;
	return m.completed_at ? `Done ${rowDay(instantDay(m.completed_at), today)}` : '';
}

/** "Version 1, shared yesterday" or "Draft 2, not shared". */
export function versionTitle(m: Row, today: string): string {
	const v = m.latest_version;
	if (!v) return '';
	if (v.is_final) return v.with_client ? `Final files, delivered ${ago(v.given_on, today)}` : 'Final files, not delivered';
	if (v.with_client) return `Version ${v.client_number ?? v.number}, shared ${ago(v.given_on, today)}`;
	// UX 6.1: shared and in its hold: not "not shared" (the countdown and Undo stand beside it).
	if (v.share_due_at) return `Draft ${v.number}, shared`;
	return `Draft ${v.number}, not shared${v.files_ready < v.files ? `, ${v.files_ready} of ${v.files} files ready` : ''}`;
}

/** What the comments and the client's turn add to it. */
export function reviewFacts(m: Row, today: string, held = false): string[] {
	const out: string[] = [];
	const r = m.review;
	const c = m.comments;
	if (r && m.latest_version && m.latest_version.id !== r.version_id) out.push(`the client has Version ${r.client_number ?? ''}`.trim());
	if (r?.state === 'with_client' && held) out.push('no due day while on hold');
	else if (r?.state === 'with_client') out.push(dueText(r.feedback_due_on, today) ? `feedback ${dueText(r.feedback_due_on, today)}` : r.feedback_due_on ? `feedback was due ${rowDay(r.feedback_due_on, today)}` : 'no feedback yet');
	if (r?.state === 'approved') out.push(r.approved_on ? `approved ${rowDay(r.approved_on, today)}` : 'approved');
	if (c?.open) out.push(`${c.open} open ${c.open === 1 ? 'comment' : 'comments'}`);
	if (c?.unassigned) out.push(`${c.unassigned} not assigned`);
	if (c?.done) out.push(`${c.done} done, waiting for the next version`);
	return out;
}

/** The one or two letters of a person's circle. */
export const initials = (name: string): string =>
	name
		.trim()
		.split(/\s+/)
		.filter((w, i, all) => i === 0 || i === all.length - 1)
		.map((w) => [...w][0]?.toUpperCase() ?? '')
		.join('');

/**
 * One line under "Kind" for every kind, so choosing another kind never adds or removes a line
 * (and moves the fields under it).
 */
export const KIND_HINT: Record<string, string> = {
	review: 'Versions are shared with the client for review',
	internal: 'Clients see this name and its status',
	delivery: 'The final files are delivered to the client'
};
