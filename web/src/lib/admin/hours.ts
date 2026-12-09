import type { Option } from '$lib/ui/types';

/** "09:00" → "9:00 am", "18:30" → "6:30 pm", "00:00" → "12:00 am". */
export function timeLabel(hhmm: string): string {
	const [h, m] = hhmm.split(':').map(Number);
	return `${h % 12 === 0 ? 12 : h % 12}:${String(m).padStart(2, '0')} ${h < 12 ? 'am' : 'pm'}`;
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
