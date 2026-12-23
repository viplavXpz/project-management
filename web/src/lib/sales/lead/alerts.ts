/** The sentences above the team board (design §9.4). */
import { marketLabel } from '../market';
import type { Alert } from './board';

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

/** One alert as a plain sentence. */
export function alertText(a: Alert): string {
	switch (a.kind) {
		case 'fresh_leads_low': {
			// Told per market (22 Dec 2026): "Fresh International leads…".
			const leads = a.market ? `fresh ${marketLabel(a.market)} leads` : 'fresh leads';
			const Leads = leads[0].toUpperCase() + leads.slice(1);
			if (a.left === 0) return `There are no ${leads} left.`;
			if (a.days_left === 0) return `${Leads} will run out today (${a.left} left).`;
			return `${Leads} will run out in about ${a.days_left} ${plural(a.days_left, 'day', 'days')} (${a.left} left).`;
		}
		case 'parked_waiting':
			return a.count === 1
				? '1 lead is parked and waiting for review.'
				: `${a.count} leads are parked and waiting for review.`;
		case 'number_rating_dropped':
			return `The WhatsApp number's quality rating is now ${a.rating.toLowerCase()}.`;
		case 'qualified_unanswered':
			// sdr #1 (23 Dec): a qualified lead stays with its rep however many calls go unanswered.
			return a.count === 1
				? `1 qualified lead has had its last ${a.calls} calls unanswered. Its rep keeps it.`
				: `${a.count} qualified leads have had their last ${a.calls} calls unanswered. Their reps keep them.`;
	}
}

/** One alert's key in the list: "pool low" comes once per market (22 Dec 2026), so the kind
 *  alone is not enough (two of a kind broke the Team page). */
export function alertKey(a: Alert): string {
	return a.kind === 'fresh_leads_low' ? `${a.kind}:${a.market ?? 'all'}` : a.kind;
}

/** Where an alert leads, when somewhere does. */
export function alertHref(a: Alert): string | null {
	switch (a.kind) {
		case 'parked_waiting':
			return '/sales/parked';
		case 'fresh_leads_low':
			return '/sales/imports';
		default:
			return null;
	}
}

/** The button's words: it says where it goes, not just "Open". */
export function alertLabel(a: Alert): string {
	switch (a.kind) {
		case 'fresh_leads_low':
			return 'Add leads';
		case 'parked_waiting':
			return 'Review parked leads';
		default:
			return 'Open';
	}
}

/** How loud the alert is: running out of leads stops the team's work tomorrow; the rest can wait. */
export function alertTone(a: Alert): 'warn' | 'quiet' {
	return a.kind === 'fresh_leads_low' || a.kind === 'number_rating_dropped' ? 'warn' : 'quiet';
}
