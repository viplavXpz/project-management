/** The lead settings form: what the person types, and what the server takes. */
import type { components } from '$lib/api/schema';

/** With the "Waiting for" list (CRM feedback, 14 Dec). */
type Settings = components['schemas']['LeadSettings'] & { waiting_for?: string[] };

export interface SettingsForm {
	/** The team's share, in percent (the server keeps 0 to 1). */
	pickupPercent: number;
	pickupDays: number;
	pickupMinDials: number;
	lateFollowUps: number;
	freshDays: number;
	/** One reason per line. */
	reasons: string;
	/** What a next action can wait for, one per line. */
	waiting: string;
}

export function toForm(s: Settings): SettingsForm {
	return {
		pickupPercent: Math.round(s.board.pickup_ratio * 100),
		pickupDays: s.board.pickup_days,
		pickupMinDials: s.board.pickup_min_dials,
		lateFollowUps: s.board.late_follow_ups,
		freshDays: s.board.fresh_days,
		reasons: s.lost_reasons.join('\n'),
		waiting: (s.waiting_for ?? []).join('\n')
	};
}

export function fromForm(f: SettingsForm): Settings {
	return {
		board: {
			pickup_ratio: Number(f.pickupPercent) / 100,
			pickup_days: Number(f.pickupDays),
			pickup_min_dials: Number(f.pickupMinDials),
			late_follow_ups: Number(f.lateFollowUps),
			fresh_days: Number(f.freshDays)
		},
		lost_reasons: f.reasons
			.split('\n')
			.map((r) => r.trim())
			.filter((r) => r !== ''),
		waiting_for: f.waiting
			.split('\n')
			.map((r) => r.trim())
			.filter((r) => r !== '')
	};
}

export const SETTINGS_MESSAGES: Record<string, string> = {
	invalid_pickup_ratio: 'Enter a share between 1 and 100 percent.',
	invalid_pickup_days: 'Enter between 1 and 14 working days.',
	invalid_count: 'Enter a number of 10000 or less.',
	invalid_fresh_days: 'Enter between 1 and 60 working days.',
	invalid_reason: 'Each reason can be up to 60 characters.',
	invalid_reasons: 'Enter between 1 and 20 reasons.',
	invalid_waiting_for: 'Enter between 1 and 20 "waiting for" lines of up to 60 characters each.'
};
