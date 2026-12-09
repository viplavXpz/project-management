/** The sentences above the team board (design §9.4). */
import type { Alert } from './board';

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

/** One alert as a plain sentence. */
export function alertText(a: Alert): string {
	switch (a.kind) {
		case 'fresh_leads_low':
			if (a.left === 0) return 'There are no fresh leads left.';
			if (a.days_left === 0) return `Fresh leads will run out today (${a.left} left).`;
			return `Fresh leads will run out in about ${a.days_left} ${plural(a.days_left, 'day', 'days')} (${a.left} left).`;
		case 'parked_waiting':
			return a.count === 1
				? '1 lead is parked and waiting for review.'
				: `${a.count} leads are parked and waiting for review.`;
		case 'number_rating_dropped':
			return `The WhatsApp number's quality rating is now ${a.rating.toLowerCase()}.`;
	}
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
