/**
 * The words and layout rules of the client home (Plan 6 D15, D16). The items and who can act on
 * them come from the server (`GET /api/me/home`); nothing here decides what waits.
 */
import { shortDay } from '$lib/project/review-summary';
import { roundsUsedLine } from '$lib/review/round-lines';
import type { ClientHome, HomeProjectView, NeedItem, ProgressStep } from './types';

/**
 * One project and nothing waiting (on any project, for anyone) is just that project's card
 * (spec §6); everything else is the full home.
 */
export function homeLayout(projects: readonly unknown[], needs: readonly unknown[]): 'single' | 'full' {
	return projects.length === 1 && needs.length === 0 ? 'single' : 'full';
}

/** "Maya Rao" gives "Maya"; the whole name when it has no space. */
export function firstName(display: string): string {
	return display.trim().split(/\s+/)[0] ?? '';
}

/** "Delivery Sat 6 Dec · Rounds used 1 of 3". */
export function cardLine(p: {
	delivery_date?: string | null;
	rounds_used: number;
	round_limit: number;
	extra_rounds: number;
}): string {
	const delivery = p.delivery_date ? `Delivery ${shortDay(p.delivery_date)}` : 'Delivery date to be agreed';
	return `${delivery} · ${roundsUsedLine(p)}`;
}

/** "Now: Lighting · 3 of 7 done"; "All 7 done" when none is current; '' with no steps. */
export function nowLine(steps: readonly ProgressStep[]): string {
	if (steps.length === 0) return '';
	const done = steps.filter((s) => s.status === 'done').length;
	const current = steps.find((s) => s.current);
	return current ? `Now: ${current.name} · ${done} of ${steps.length} done` : `All ${steps.length} done`;
}

/** Past this many steps the dots would not fit a phone: a bar and words stand in (P-3, QA-1). */
export const COMPACT_STEPS = 15;

/** The share of steps done, 0 to 100. */
export function donePercent(steps: readonly ProgressStep[]): number {
	if (steps.length === 0) return 0;
	return Math.round((steps.filter((s) => s.status === 'done').length / steps.length) * 100);
}

/** The text for one dot of the accessible list: "Lighting, in progress". */
export function stepLabel(s: ProgressStep): string {
	const status = s.status === 'done' ? 'done' : s.status === 'in_progress' ? 'in progress' : 'not started';
	return `${s.name}, ${status}`;
}

/** The items the person can act on (the orange "Needs you") and the ones a client lead handles. */
export function splitNeeds(items: readonly NeedItem[]): { act: NeedItem[]; waiting: NeedItem[] } {
	return { act: items.filter((n) => n.can_act), waiting: items.filter((n) => !n.can_act) };
}

/** What the project's card tags: "Needs you", "Waiting for your client lead", or nothing. */
export function projectTag(
	projectId: string,
	items: readonly NeedItem[]
): 'needs' | 'waiting' | 'waiting_studio' | null {
	const mine = items.filter((n) => n.project_id === projectId);
	if (mine.length === 0) return null;
	if (mine.some((n) => n.can_act)) return 'needs';
	return mine.every((n) => n.client_lead_present === false) ? 'waiting_studio' : 'waiting';
}

/** The server's per-project part for a project id (undefined for one the home did not list). */
export function viewOf(home: ClientHome, id: string): HomeProjectView | undefined {
	return home.projects.find((p) => p.project_id === id);
}

/** Truncated projects get this instead of a progress line (D19). */
export const NOT_DETAILED = 'Open the project to see what waits on you';
