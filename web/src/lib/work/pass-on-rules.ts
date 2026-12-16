/**
 * Pass on, the plain rules: who is listed how (the same list serves "pass on" and, later, the
 * choice of a second pair of eyes), the words under each name, and the line a new holder reads.
 * Nothing here knows which project or which work someone is busy with: the server never says.
 */
import type { components } from '$lib/api/schema';
import { addDays, formatDayWithWeekday } from '$lib/schedule/dates';

export type Colleague = components['schemas']['Colleague'];

/** One line of the picker: a person, the group they stand in and the words under their name. */
export interface PickPerson {
	id: string;
	name: string;
	/** In the first group ("Suggested"). */
	first: boolean;
	/** "free this week", "busy 3 of 5 days". */
	detail: string;
}

/** The search box appears from this many people up. */
export const SEARCH_FROM = 9;
export const showSearch = (n: number) => n >= SEARCH_FROM;

/** Today in India, from the clock, for a dialog that has no day from the server. */
export function todayIst(now: Date = new Date()): string {
	return new Date(now.getTime() + 330 * 60_000).toISOString().slice(0, 10);
}

/**
 * "free this week", "free from tomorrow", "busy 3 of 5 days"; with "freelancer" and "on this
 * project" in front when they are true ("freelancer, on this project, busy 2 of 5 days").
 */
export function detailOf(c: Colleague, today: string): string {
	const parts: string[] = [];
	// UX 10.1: the role on every row, and a freelancer's last day.
	if (c.role_name && !(c.freelancer && /freelancer/i.test(c.role_name))) parts.push(c.role_name);
	const until = c.freelancer && c.access_ends_on ? ` until ${formatDayWithWeekday(c.access_ends_on)}` : '';
	if (c.freelancer && c.on_project) parts.push(`freelancer${until}, on this project`);
	else if (c.freelancer) parts.push(`freelancer${until}`);
	else if (c.on_project && !c.checked_last) parts.push('on this project');
	if (c.busy_days === 0) parts.push('free this week');
	else if (c.suggested && c.free_from) {
		parts.push(
			c.free_from <= today
				? 'free today'
				: c.free_from === addDays(today, 1)
					? 'free from tomorrow'
					: `free from ${formatDayWithWeekday(c.free_from)}`
		);
	} else parts.push(`busy ${c.busy_days} of 5 days`);
	if (c.checked_last) parts.push('checked the last one');
	return parts.join(', ');
}

export function toPickPeople(colleagues: readonly Colleague[], today: string): PickPerson[] {
	return colleagues.map((c) => ({
		id: c.user_id,
		name: c.name,
		first: c.suggested,
		detail: detailOf(c, today)
	}));
}

/** The two groups, in the server's order, after a search (names only). Empty groups are left out. */
export function groupPeople(
	people: readonly PickPerson[],
	query: string
): { first: PickPerson[]; rest: PickPerson[] } {
	const q = query.trim().toLowerCase();
	const hit = (p: PickPerson) => q === '' || p.name.toLowerCase().includes(q);
	return {
		first: people.filter((p) => p.first && hit(p)),
		rest: people.filter((p) => !p.first && hit(p))
	};
}

/** Under an empty picker: nobody to choose at all (in the dialog's words), or the search found nobody. */
export function emptyWords(all: number, nobody: string): string {
	return all > 0 ? 'No one matches.' : nobody || 'There is nobody to choose right now.';
}

export function firstWord(name: string): string {
	return name.trim().split(/\s+/)[0] ?? name;
}

/** Who gave the work over and why, as it reads under a fix or a card. Never on a client screen. */
export interface HandedOver {
	from_name: string;
	reason?: string | null;
}
export function handedOverLine(h: HandedOver): string {
	const from = firstWord(h.from_name);
	const reason = h.reason?.trim();
	return reason ? `From ${from}: \u201C${reason}\u201D` : `From ${from}`;
}

/** What the toast says after a hand-over. */
export function passedOnLine(count: number, toName: string): string {
	return `${count === 1 ? '1 comment' : `${count} comments`} passed on to ${toName}`;
}

/** The server's refusals, in words. */
export const PASS_ON_MESSAGES: Record<string, string> = {
	not_available: 'This person cannot take work right now. Choose someone else.',
	not_yours_anymore: 'Someone else has this now. Nothing was changed.',
	comment_closed: 'This comment is closed, so there is nothing to pass on.',
	extra_round_pending: 'This waits for a decision on the extra round. Pass it on after that.',
	project_archived: 'This project is archived.',
	reason_too_long: 'Keep the reason under 300 characters.'
};
