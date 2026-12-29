/** Words of the lead page's header and summary row (sales redesign, Part 3). Pure, so it runs in
 *  the unit tests. */
import { lastNoteLine } from '../day/today';
import { clock, dayAt, rowDay } from '$lib/format';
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

/** "Fri 11 Dec" for a calendar day `YYYY-MM-DD` (the one short form, review 2.2). */
const dayText = (day: string): string => rowDay(day);

/** The lead's next step as a sentence (UI review finding 3): "First call", "Call back today at
 *  15:00", "Call back on Fri 11 Dec", "Call today", "Meeting on Fri 11 Dec, 09:00", "Try 3 of 5,
 *  due today", "Closed: Not interested". `today` is the rep's day (`YYYY-MM-DD`) and `zone` their time zone,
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
			return `Meeting on ${dayAt(at, ctx.zone)}, ${localTime(ctx.zone, at)}`;
		}
	}
	const on = p.follow_up_on;
	if (!on) return (p.status === 'FU' || p.status === 'UNKNOWN') && !(p.tries && p.tries > 0) ? 'First call' : p.statusName;
	const time = p.follow_up_time ? clock(p.follow_up_time) : '';
	const when = on === ctx.today ? 'today' : `on ${dayText(on)}`;
	if (p.status === 'NR' && p.tries && p.tries_max) {
		return `Try ${p.tries + 1} of ${p.tries_max}, due ${on === ctx.today ? 'today' : dayText(on)}`;
	}
	const late = on < ctx.today ? ', late' : '';
	const at = time ? ` at ${time}` : '';
	// By its key, not its name: a studio that renamed Call back still reads "Call back today at 15:00".
	if (p.status === 'CB') return `Call back ${when}${at}${late}`;
	// The status is the chip in the header already (UI round 2, no. 3: "Discovery call done, next
	// action today" read garbled): the next step is the call and its day.
	return `Call ${when}${at}${late}`;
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

/** The header's place, from the lead's own location only (never the market, never the phone):
 *  "Lahore, Punjab, Pakistan" reads "Lahore, Pakistan" (the city, then the country it ends with);
 *  "Mumbai, India" and "London" as written. Empty when there is none. */
export function placeText(location: string | null | undefined): string {
	const parts = (location ?? '')
		.split(',')
		.map((p) => p.trim())
		.filter(Boolean);
	if (parts.length <= 2) return parts.join(', ');
	return `${parts[0]}, ${parts[parts.length - 1]}`;
}

/** The lead's market as its own label ("India market"), never joined to the place. Nothing when
 *  it is the viewer's only market (`me.sales_markets`): it would repeat on every lead. */
export function marketTag(market: 'india' | 'international' | null | undefined, mine: readonly string[] = []): string {
	if (mine.length === 1 && mine[0] === market) return '';
	if (market === 'india') return 'India market';
	if (market === 'international') return 'International market';
	return '';
}

/** The reply banner at the top of the lead page (audit 23 Dec): "Replied on WhatsApp 2 hours ago",
 *  in Today's words, with the reply's first words; null when no reply waits. Its Done clears it
 *  (the Inbox's Done, up to `replied_at`). `now` in ms. */
export function replyBanner(
	p: { replied_on?: string | null; replied_at?: string | null; reply_preview?: string | null },
	now: number
): { text: string; preview: string } | null {
	if (!p.replied_at || (p.replied_on !== 'whatsapp' && p.replied_on !== 'email')) return null;
	const at = Date.parse(p.replied_at);
	if (Number.isNaN(at)) return null;
	const mins = Math.max(0, Math.floor((now - at) / 60_000));
	const ago =
		mins <= 1
			? 'just now'
			: mins < 60
				? `${mins} min ago`
				: mins < 120
					? '1 hour ago'
					: mins < 1440
						? `${Math.floor(mins / 60)} hours ago`
						: mins < 2880
							? '1 day ago'
							: `${Math.floor(mins / 1440)} days ago`;
	const how = p.replied_on === 'whatsapp' ? 'on WhatsApp' : 'by email';
	return { text: `Replied ${how} ${ago}`, preview: lastNoteLine(p.reply_preview ?? '', 120) };
}
