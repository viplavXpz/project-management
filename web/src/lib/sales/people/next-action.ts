/**
 * The next action on a lead (CRM feedback, 14 Dec): what to do (Call, Email, WhatsApp; none is a
 * call), on which day, and what we are waiting for. It rides on the follow-up. Pure, so it runs in
 * the unit tests.
 */

export type NextAction = 'call' | 'email' | 'whatsapp';

export const ACTION_LABEL: Record<NextAction, string> = { call: 'Call', email: 'Email', whatsapp: 'WhatsApp' };

/** The lead's follow-up fields as the API sends them. */
export interface NextActionFields {
	follow_up_on: string | null;
	follow_up_time?: string | null;
	follow_up_action?: string | null;
	waiting_for?: string | null;
}

/** "Other…" in the Waiting for list: the rep types their own words. */
export const WAITING_OTHER = '__other__';

/** The longest "waiting for". */
export const WAITING_MAX = 200;

function actionOf(a: string | null | undefined): NextAction {
	return a === 'email' || a === 'whatsapp' ? a : 'call';
}

/** "A reply to my email" reads "a reply to my email" after "waiting for"; words that start with
 *  an abbreviation ("PO from Ravi") stay as typed. The same rule as the history line. */
export function waitingWords(w: string): string {
	const [a, b] = [w.charAt(0), w.charAt(1)];
	const upper = (c: string) => c !== c.toLowerCase() && c === c.toUpperCase();
	if (a && b && upper(a) && !upper(b)) return a.toLowerCase() + w.slice(1);
	return w;
}

/** "Thu 18 Dec", "Thu 18 Dec 15:30". */
function whenText(on: string, time: string | null | undefined): string {
	const [y, m, d] = on.split('-').map(Number);
	const day = new Date(Date.UTC(y, m - 1, d, 12)).toLocaleDateString('en-GB', {
		weekday: 'short',
		day: 'numeric',
		month: 'short',
		timeZone: 'UTC'
	});
	return time ? `${day} ${time.slice(0, 5)}` : day;
}

/** "Email on Thu 18 Dec · waiting for a reply to my email", "Call on Thu 18 Dec 15:30"; empty
 *  without a date. */
export function nextActionText(p: NextActionFields): string {
	if (!p.follow_up_on) return '';
	const what = ACTION_LABEL[actionOf(p.follow_up_action)];
	const waiting = p.waiting_for?.trim() ? ` · waiting for ${waitingWords(p.waiting_for.trim())}` : '';
	return `${what} on ${whenText(p.follow_up_on, p.follow_up_time)}${waiting}`;
}

/** The action due on `today` (`YYYY-MM-DD`) or earlier; null with no date or a later one. */
export function dueAction(p: NextActionFields, today: string): NextAction | null {
	if (!p.follow_up_on || p.follow_up_on > today) return null;
	return actionOf(p.follow_up_action);
}

/** The lead's next action in words worth saying instead of the status's own Next step: an Email
 *  or WhatsApp action, or one that says what we wait for. A plain call keeps the status's words
 *  ("Call back today at 3 pm"). */
export function speaksForItself(p: NextActionFields): boolean {
	return !!p.follow_up_on && (actionOf(p.follow_up_action) !== 'call' || !!p.waiting_for?.trim());
}
