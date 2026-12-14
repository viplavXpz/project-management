/** Words of the lead page's header and summary row (sales redesign, Part 3). Pure, so it runs in
 *  the unit tests. */
import { lastNoteLine } from '../day/today';
import { localTime } from './local-time';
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

const DAY_FORMAT: Intl.DateTimeFormatOptions = { weekday: 'short', day: 'numeric', month: 'short' };

/** "Fri 11 Dec" for a calendar day `YYYY-MM-DD`. */
function dayText(day: string): string {
	const [y, m, d] = day.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d, 12)).toLocaleDateString('en-GB', { ...DAY_FORMAT, timeZone: 'UTC' });
}

/** "3 pm", "3:30 pm" for "15:00:00" / "15:30". */
function clockText(hhmm: string): string {
	const [h, m] = hhmm.split(':').map(Number);
	const h12 = h % 12 === 0 ? 12 : h % 12;
	return `${h12}${m ? `:${String(m).padStart(2, '0')}` : ''} ${h >= 12 ? 'pm' : 'am'}`;
}

/** The lead's next step as a sentence (UI review finding 3): "First call", "Call back today at
 *  3 pm", "Call back on Fri 11 Dec", "Meeting on Fri 11 Dec, 9:00 am", "Try 3 of 5, due today",
 *  "Closed: Not interested". `today` is the rep's day (`YYYY-MM-DD`) and `zone` their time zone,
 *  which the meeting's moment is read in. Empty until the status's name is known. */
export function nextStep(
	p: {
		statusName: string;
		/** The status's key. */
		status?: string;
		lane?: 'working' | 'meeting' | 'closed';
		follow_up_on: string | null;
		follow_up_time: string | null;
		meeting_at: string | null;
		/** Tries made so far, and the limit. */
		tries?: number;
		tries_max?: number;
	},
	ctx: { today: string; zone: string }
): string {
	if (!p.statusName) return '';
	if (p.lane === 'closed') return `Closed: ${p.statusName}`;
	if (p.meeting_at) {
		const at = new Date(p.meeting_at);
		if (!Number.isNaN(at.getTime())) {
			const day = at.toLocaleDateString('en-GB', { ...DAY_FORMAT, timeZone: ctx.zone });
			return `Meeting on ${day}, ${localTime(ctx.zone, at)}`;
		}
	}
	const on = p.follow_up_on;
	if (!on) return p.status === 'UNKNOWN' && !(p.tries && p.tries > 0) ? 'First call' : p.statusName;
	const time = p.follow_up_time ? clockText(p.follow_up_time) : '';
	const when = on === ctx.today ? 'today' : `on ${dayText(on)}`;
	if (p.status === 'NR' && p.tries && p.tries_max) {
		return `Try ${p.tries + 1} of ${p.tries_max}, due ${on === ctx.today ? 'today' : dayText(on)}`;
	}
	const late = on < ctx.today ? ', late' : '';
	const at = time ? ` at ${time}` : '';
	// By its key, not its name: a studio that renamed Call back still reads "Call back today at 3 pm".
	if (p.status === 'CB') return `Call back ${when}${at}${late}`;
	return `${p.statusName}, follow up ${when}${at}${late}`;
}

export type LastNote = string | { text: string; at?: string | null; by?: string | null };

/** The last note as one line; empty when there is none. */
export function lastNote(n: LastNote | null | undefined): string {
	if (!n) return '';
	return lastNoteLine(typeof n === 'string' ? n : n.text, 160);
}

/** The summary's "Next step": what `nextStep` says unless that is only the status again (the chip
 *  beside the name already says "No response"); then "None set". */
export function summaryNext(next: string, statusLabel: string): string {
	if (!next || next.trim().toLowerCase() === statusLabel.trim().toLowerCase()) return 'None set';
	return next;
}
