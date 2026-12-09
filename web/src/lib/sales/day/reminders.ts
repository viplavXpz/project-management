/**
 * Call-back reminders (design §7.3): five minutes before a timed call-back the rep gets an
 * in-app reminder and, when allowed, a browser notification. Neither names the lead.
 */

/** What a reminder says, in the app and in the notification (never a name). */
export const REMINDER_TEXT = 'Call-back in 5 minutes';

/** A timed call-back from Today. */
export type Timed = { person_id: string; due_at: string | null };

const AHEAD_MS = 5 * 60 * 1000;
const LATE_MS = 15 * 60 * 1000;

/** The key a shown reminder is remembered by (a moved call-back reminds again). */
export function reminderKey(item: Timed): string {
	return `${item.person_id}@${item.due_at}`;
}

/** The call-backs to remind about now: five minutes away or less, not yet shown, and not past
 *  by more than 15 minutes. */
export function due<T extends Timed>(items: T[], now: Date, shown: Set<string>): T[] {
	return items.filter((i) => {
		if (!i.due_at) return false;
		const left = new Date(i.due_at).getTime() - now.getTime();
		return left <= AHEAD_MS && left >= -LATE_MS && !shown.has(reminderKey(i));
	});
}
