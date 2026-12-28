/**
 * The Sales settings day form's pure parts: the Retries switch's words and the body of
 * `PUT /api/sales/settings/day` (the retry rule with its on/off switch, and the working hours).
 */
import type { DaySettings } from './types';

export interface DayForm {
	retries: boolean;
	maxTries: number;
	gap: number;
	alternate: boolean;
	/** `HH:MM`. */
	start: string;
	/** `HH:MM`. */
	end: string;
}

/** The line under the Retries switch: what on and off do. */
export function retriesHint(on: boolean): string {
	return on
		? 'On: an unanswered call brings the lead back in Try again on a later day, and when the tries run out it moves to another rep.'
		: 'Off: no Try again. Unanswered leads stay with their rep, off Today and not counted toward the target, so fresh leads fill the day. Nothing is deleted; switching it on brings Try again back.';
}

/** The body the page's Save sends. */
export function daySettingsBody(f: DayForm): DaySettings {
	return {
		retry: {
			enabled: f.retries,
			max_tries: Number(f.maxTries),
			gap_working_days: Number(f.gap),
			alternate_half_day: f.alternate
		},
		hours: { start: `${f.start}:00`, end: `${f.end}:00` }
	};
}
