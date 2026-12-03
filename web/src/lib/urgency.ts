/**
 * The words of the bar (`DayBar`): where something stands against its due day, in working days.
 * The server counts (`domain::urgency`); nothing here decides a day. The words always say what
 * the colour says: grey while there is time, amber on the last day, red when late.
 */
import { IST_DEADLINE, rowDay } from '$lib/format';
import type { components } from '$lib/api/schema';

export type Urgency = components['schemas']['Urgency'];

const days = (n: number) => `${n} working ${n === 1 ? 'day' : 'days'}`;

/** "Day 3 of 6, 3 working days left", "Last day, until 18:00 IST", "2 working days late". */
export function urgencyWords(u: Urgency): string {
	if (u.state === 'late') return `${days(u.late)} late`;
	if (u.state === 'last_day' || u.left === 0) return `Last day, until ${IST_DEADLINE}`;
	return `Day ${u.day} of ${u.total}, ${days(u.left)} left`;
}

/**
 * What it may cost the client, said once as a fact. Only with an agreed delivery date (D3), and
 * for the client's own pages: the studio's lists do not carry it.
 */
export function urgencyCost(u: Urgency, today: string): string {
	if (!u.delivery_on) return '';
	const on = rowDay(u.delivery_on, today);
	if (u.state === 'late') return `Your delivery of ${on} may move by ${days(u.late)}.`;
	if (u.state === 'last_day') return `After today your delivery of ${on} may move.`;
	return '';
}
