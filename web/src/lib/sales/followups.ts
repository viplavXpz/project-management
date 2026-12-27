/** The sales lead's follow-ups (Dec 2026): "Later today" on the wrap-up card, the WhatsApp
 *  follow-up after an email with files (the Brochure template's PDF), the follow-up settings and who booked the meeting once a lead
 *  went to the closer. Pure, so it runs in the unit tests; the components draw it. */
import type { Option } from '$lib/ui/types';
import { clock, weekdayName } from '$lib/format';
import { zonedToday } from './rep-zone';
import type { PendingWrapUp } from './wrapup.svelte';

/** The wrap-up body of "Later today": a connected call; the server sets CB and its time. */
export function laterTodayBody(pending: Pick<PendingWrapUp, 'callId' | 'source' | 'key'>, remark: string): Record<string, unknown> {
	const body: Record<string, unknown> = { source: pending.source, connected: true };
	if (pending.callId) body.call_id = pending.callId;
	if (pending.key) body.client_key = pending.key;
	body.later_today = true;
	if (remark.trim()) body.remark = remark.trim();
	return body;
}


/** What the card says after "Later today": when the person is back on the rep's list. */
export function laterTodayText(
	res: { follow_up_on: string | null; follow_up_time: string | null },
	now: Date,
	zone: string
): string {
	if (!res.follow_up_on || !res.follow_up_time) return 'Call saved';
	const at = clock(res.follow_up_time);
	if (res.follow_up_on === zonedToday(zone, now)) return `Back on your list at ${at}`;
	return `Back on your list ${weekdayName(res.follow_up_on)} at ${at}`;
}

/** Why the WhatsApp follow-up did not go, in plain words. */
export const FOLLOW_UP_WA_MESSAGES: Record<string, string> = {
	opted_out: 'This person has opted out of WhatsApp.',
	do_not_contact: 'This person is marked do not contact.',
	no_main_number: 'This person has no main number for WhatsApp.',
	unknown_template: 'The follow-up template is switched off. Ask the sales manager to choose another.',
	claim_first: 'Claim this lead in Inbox first.',
	provider_refused: 'WhatsApp did not take the message. Try again later.'
};

/** "Later today" is 1 to 8 hours ahead (the server checks again). */
export function hoursProblem(hours: number): string | null {
	return Number.isInteger(hours) && hours >= 1 && hours <= 8 ? null : 'Use 1 to 8 hours.';
}

/** The choice "nobody closes": the setting is off. */
export const NOBODY = 'nobody';

/** The closer as the API takes it: null for nobody. */
export function closerBody(choice: string): string | null {
	return choice === NOBODY || !choice ? null : choice;
}

/** Who may close deals after a meeting: nobody (off), then each sales user. */
export function closerOptions(people: { user_id: string; name: string; is_lead?: boolean }[]): Option[] {
	return [
		{ value: NOBODY, label: 'Nobody (leads stay with their rep)' },
		...people.map((p) => ({ value: p.user_id, label: p.name }))
	];
}

/** The templates to choose the follow-up from: the active ones, and the chosen one even when it
 *  has been switched off since (so the screen shows what is set). */
export function templateOptions(templates: { name: string; label: string; active: boolean; market?: string | null }[], chosen: string): Option[] {
	// Only templates for both markets (22 Dec 2026): the follow-up goes to every lead. One saved
	// before that stays listed, said so, until another is chosen.
	const both = (t: { market?: string | null }) => !t.market || t.market === 'both';
	return templates
		.filter((t) => (t.active && both(t)) || t.name === chosen)
		.map((t) => ({ value: t.name, label: !t.active ? `${t.label} (switched off)` : !both(t) ? `${t.label} (one market only)` : t.label }));
}

/** Said under a template picker in Settings: only templates marked Both are offered. */
export const BOTH_ONLY = 'Only templates marked Both are offered: this goes to leads of both markets.';

/** The refusal of a template marked for one market only. */
export const TEMPLATE_MUST_BE_BOTH = 'Choose a template marked Both: this one is for one market only.';

/** Who handed the lead to the closer: "Meeting booked by Ravi Rep" when a meeting exists, else
 *  "Handed over by Ravi Rep" (UI round 2, no. 2: a Discovery call done hand-over has no meeting,
 *  and the card under the header said "None booked"); empty when the lead never went over. */
export function sdrText(p: { sdr_name?: string | null; meeting_at?: string | null; meeting_id?: string | null }): string {
	if (!p.sdr_name) return '';
	return p.meeting_at || p.meeting_id ? `Meeting booked by ${p.sdr_name}` : `Handed over by ${p.sdr_name}`;
}
