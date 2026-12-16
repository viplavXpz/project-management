/** The Flags and warnings form (the team board's rules): what the person types, and what the
 *  server takes. The "Waiting for" list has its own page (WaitingForSettings), and the reasons
 *  for closing are the closed statuses since D3, so neither is part of this form. */
import type { components } from '$lib/api/schema';

/** With the "Waiting for" list (CRM feedback, 14 Dec) and "Behind on calls" (UX review 7.1). */
type Board = components['schemas']['BoardRules'] & { calls_behind_percent?: number };
type Settings = Omit<components['schemas']['LeadSettings'], 'board' | 'lost_reasons'> & { board: Board; lost_reasons?: string[]; waiting_for?: string[] };

export interface SettingsForm {
	/** The team's share, in percent (the server keeps 0 to 1). */
	pickupPercent: number;
	pickupDays: number;
	pickupMinDials: number;
	lateFollowUps: number;
	freshDays: number;
	/** Flag a rep who has called fewer than this percent of the people expected by now. */
	callsBehind: number;
}

export function toForm(s: Settings): SettingsForm {
	return {
		pickupPercent: Math.round(s.board.pickup_ratio * 100),
		pickupDays: s.board.pickup_days,
		pickupMinDials: s.board.pickup_min_dials,
		lateFollowUps: s.board.late_follow_ups,
		freshDays: s.board.fresh_days,
		callsBehind: s.board.calls_behind_percent ?? 70
	};
}

export function fromForm(f: SettingsForm): Settings {
	return {
		board: {
			pickup_ratio: Number(f.pickupPercent) / 100,
			pickup_days: Number(f.pickupDays),
			pickup_min_dials: Number(f.pickupMinDials),
			late_follow_ups: Number(f.lateFollowUps),
			fresh_days: Number(f.freshDays),
			calls_behind_percent: Number(f.callsBehind)
		},
		// Empty lists leave the saved ones as they are.
		lost_reasons: [],
		waiting_for: []
	};
}

export const SETTINGS_MESSAGES: Record<string, string> = {
	invalid_pickup_ratio: 'Enter a share between 1 and 100 percent.',
	invalid_pickup_days: 'Enter between 1 and 14 working days.',
	invalid_count: 'Enter a number of 10000 or less.',
	invalid_fresh_days: 'Enter between 1 and 60 working days.',
	invalid_calls_behind: 'Enter a share between 1 and 100 percent.',
	invalid_reason: 'Each reason can be up to 60 characters.',
	invalid_reasons: 'Enter between 1 and 20 reasons.',
	invalid_waiting_for: 'Enter between 1 and 20 "waiting for" lines of up to 60 characters each.'
};
