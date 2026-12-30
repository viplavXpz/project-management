import { clock } from '$lib/format';
import type { Option } from '$lib/ui/types';

/** "09:00" → "09:00", "18:30" → "18:30": the app's one 24-hour clock (review 2.2). */
export function timeLabel(hhmm: string): string {
	return clock(hhmm);
}

/**
 * The times of day to choose working hours from: every half hour, plus any time already saved
 * that is not on a half hour (so a saved 09:15 is shown as it is, never silently changed).
 */
export function timeOptions(saved: string[] = []): Option[] {
	const all = new Set<string>();
	for (let h = 0; h < 24; h++) for (const m of ['00', '30']) all.add(`${String(h).padStart(2, '0')}:${m}`);
	for (const s of saved) if (/^\d{2}:\d{2}$/.test(s)) all.add(s);
	return [...all].sort().map((value) => ({ value, label: timeLabel(value) }));
}

/** "14:00" → "14:00 (2 PM)", "09:30" → "09:30 (9:30 AM)": a meeting time with its twelve-hour
 *  reading beside it (reps picked 02:00 meaning 2 PM). Sales meeting pickers only. */
export function meetingTimeLabel(hhmm: string): string {
	const [h, m] = hhmm.split(':').map(Number);
	return `${timeLabel(hhmm)} (${h % 12 || 12}${m ? `:${String(m).padStart(2, '0')}` : ''} ${h < 12 ? 'AM' : 'PM'})`;
}

export function meetingTimeOptions(saved: string[] = []): Option[] {
	return timeOptions(saved).map((o) => ({ value: o.value, label: meetingTimeLabel(o.value) }));
}

/** The meeting time for digits typed in the list: 1 to 7 alone mean the afternoon ("2" is 14:00);
 *  "02" is 02:00, "14" is 14:00. Null for anything else. */
export function typedMeetingTime(typed: string): string | null {
	if (!/^\d{1,2}$/.test(typed)) return null;
	let h = Number(typed);
	if (typed.length === 1) {
		if (h === 0) return null;
		if (h <= 7) h += 12;
	}
	return h < 24 ? `${String(h).padStart(2, '0')}:00` : null;
}
