/** What a milestone's row says (studio): its state in a word, when it is open, its version's line. */
import type { components } from '$lib/api/schema';
import { rowDay } from '$lib/format';
import type { StatusKind } from '$lib/ui/icons';
import { ago, dueText } from './things';

type S = components['schemas'];
export type Row = S['OverviewMilestone'];

const days = (n: number) => `${n} ${n === 1 ? 'day' : 'days'}`;

/** The state in a shape and a word. A review milestone's follows its review. */
export function stateOf(m: Row): { kind: StatusKind; text?: string } {
	if (m.status === 'done') return { kind: 'done' };
	const r = m.review;
	if (r?.state === 'with_client') {
		return r.client_overdue_days ? { kind: 'late', text: `Client ${days(r.client_overdue_days)} late` } : { kind: 'with_client' };
	}
	if (r?.state === 'extra_pending') return { kind: 'at_risk', text: 'Extra round to answer' };
	if (m.overdue_days) return { kind: 'late', text: `${days(m.overdue_days)} late` };
	if (r?.state === 'with_studio') return { kind: 'in_progress', text: 'Feedback is in' };
	return { kind: m.status as StatusKind };
}

/** Open rows show their version and comments; the others are one line. */
export function isOpen(m: Row): boolean {
	if (m.status === 'done') return false;
	return m.status === 'in_progress' || !!m.latest_version || (m.comments?.open ?? 0) > 0;
}

/**
 * Whether a milestone row has its second line (its files, and Add files). Someone who may add files
 * gets it on every milestone that is not done, started or not, so Add files is always where they
 * look; the final delivery has its own place (Files). Otherwise only open rows have it.
 */
export function showsWork(m: Row, kind: string, canAdd: boolean): boolean {
	return isOpen(m) || (canAdd && kind !== 'delivery' && m.status !== 'done');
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
export function reviewFacts(m: Row, today: string): string[] {
	const out: string[] = [];
	const r = m.review;
	const c = m.comments;
	if (r && m.latest_version && m.latest_version.id !== r.version_id) out.push(`the client has Version ${r.client_number ?? ''}`.trim());
	if (r?.state === 'with_client') out.push(dueText(r.feedback_due_on, today) ? `feedback ${dueText(r.feedback_due_on, today)}` : r.feedback_due_on ? `feedback was due ${rowDay(r.feedback_due_on, today)}` : 'no feedback yet');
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
