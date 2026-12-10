/** Words of the lead page's header and summary row (sales redesign, Part 3). Pure, so it runs in
 *  the unit tests. */
import { lastNoteLine } from '../day/today';
import type { MenuItem } from '../types';

/** "Call +91 98…" (the number it dials), or "Call from my phone" where browser calling is not
 *  available; "Call" while there is no number. */
export function callText(item: Pick<MenuItem, 'label'> | null, e164: string | undefined): string {
	if (!item || !e164) return 'Call';
	return item.label === 'Call' ? `Call ${e164}` : item.label;
}

/** Call is the page's one main button. While the outcome form is open its Save and next is the
 *  one main button of that view, so Call steps back to a quiet one. */
export function callTone(formOpen: boolean): 'main' | 'quiet' {
	return formOpen ? 'quiet' : 'main';
}

/** "Call back, Mon 14 Dec 10:30": the status by name and the follow-up. A booked meeting is
 *  shown by its own line. Empty until the name is known. */
export function nextStep(p: {
	statusName: string;
	follow_up_on: string | null;
	follow_up_time: string | null;
	meeting_at: string | null;
}): string {
	if (!p.statusName) return '';
	if (!p.follow_up_on || p.meeting_at) return p.statusName;
	const [y, m, d] = p.follow_up_on.split('-').map(Number);
	const day = new Date(Date.UTC(y, m - 1, d, 12)).toLocaleDateString('en-GB', {
		weekday: 'short',
		day: 'numeric',
		month: 'short',
		timeZone: 'UTC'
	});
	return `${p.statusName}, ${day}${p.follow_up_time ? ` ${p.follow_up_time.slice(0, 5)}` : ''}`;
}

export type LastNote = string | { text: string; at?: string | null; by_name?: string | null };

/** The last note as one line; empty when there is none. */
export function lastNote(n: LastNote | null | undefined): string {
	if (!n) return '';
	return lastNoteLine(typeof n === 'string' ? n : n.text, 160);
}
