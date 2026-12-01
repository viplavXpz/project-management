/**
 * Crossing a client date from the schedule (Plan 5 S3, D5), without the browser: which choices
 * the person sees, and the sentences of the dialog and the toasts. The server decides; these
 * only say what it said (`can_request`, `can_record`, `blocked` come with the crossing).
 */
import { formatDay, formatRange } from './dates';
import type { ChangeParts } from './drag';
import type { Consent, Crossing } from './change';

/** "Ask the client" and "They already agreed: record it": shown only to who may, never while blocked. */
export function crossingChoices(c: Crossing): { ask: boolean; record: boolean; blocked: string | null } {
	const blocked = c.blocked ?? null;
	if (blocked) return { ask: false, record: false, blocked };
	return { ask: c.can_request, record: c.can_record, blocked: null };
}

/** Why nothing can be asked or recorded now. */
export function blockedSentence(blocked: string): string {
	return blocked === 'plan_sent'
		? "The plan is waiting for the client's confirmation. Nothing can move past a client date until they confirm it, or you record their confirmation on the project page."
		: 'A change to this date is already waiting for the client. Record their answer on the project page, or wait for it.';
}

/**
 * "Lighting review's client date is 12 Dec. This would move Lighting review's end to 14 Dec."
 * Always the milestone: a task's drag past the date moves its milestone's end (P-6).
 */
export function crossingIntro(c: Crossing): string {
	return `${c.milestone_name}'s client date is ${formatDay(c.agreed)}. This would move ${c.milestone_name}'s end to ${formatDay(c.wanted)}.`;
}

/** What the record dialog says is being recorded. */
export function recordSummary(c: Crossing): string {
	return `The client agreed to move ${c.milestone_name} from ${formatDay(c.agreed)} to ${formatDay(c.wanted)}.`;
}

/** After recording: the bar and the client date moved together. */
export function recordedSentence(c: Crossing): string {
	return `Recorded for the client: ${c.milestone_name}'s client date is now ${formatDay(c.wanted)}.`;
}

/**
 * After asking: nothing moved yet. When the client agrees, the dragged item lands exactly where
 * it was dropped (gate C-1): a milestone on its new span (a shift carries its tasks), a task on
 * its new span with its milestone stretched to cover it. The sentence says exactly that.
 */
export function askedSentence(c: Crossing): string {
	const asked = `Asked the client to move ${c.milestone_name} to ${formatDay(c.wanted)}.`;
	const span = formatRange(c.wanted_span.start, c.wanted_span.end);
	return c.task_name
		? `${asked} When they agree, ${c.task_name} moves to ${span} and ${c.milestone_name} stretches to end on ${formatDay(c.wanted)}.`
		: `${asked} When they agree, ${c.milestone_name} moves to ${span}.`;
}

/** "Split it into tasks" helps only a milestone that has none yet (P-6). */
export function offersSplit(bar: { kind: string }, taskCount: number): boolean {
	return bar.kind === 'milestone' && taskCount === 0;
}

/** A task past the client date also stretches its milestone; recording says so. */
export function extendsSentence(c: Crossing, needs: Consent[]): string | null {
	return needs.includes('extends_milestone')
		? `This also stretches ${c.milestone_name} to end on ${formatDay(c.wanted)}.`
		: null;
}

/**
 * "Or keep the client date: give it to someone free": who the new person replaces. The person the bar
 * was dragged away from, else its one person; with several and no drag, the new person is added.
 */
export function reassignFrom(bar: { people: string[] }, parts: ChangeParts): string | null {
	if (parts.assignee) return parts.assignee.from;
	return bar.people.length === 1 ? bar.people[0] : null;
}
