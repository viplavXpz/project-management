/**
 * The words of "where things stand" on the client's project page (Plan 6 D11-D13): the one
 * place they are written. The facts come from the server (`GET …/progress`: `domain::progress`
 * decides which milestone is next and which version was seen last); nothing here decides them.
 * The client is never told they are late.
 */
import type { ClientProgress } from '$lib/home/types';
import { dayText, viaPhrase } from './history';
import { shortDay } from './review-summary';

/** The page shows this many history entries before "See all history" (also on the server). */
export const RECENT_HISTORY = 5;

type Next = NonNullable<ClientProgress['next_from_us']>;
type Seen = NonNullable<ClientProgress['latest_seen']>;
type Withdrawn = ClientProgress['withdrawn_finals'][number];

/** "Fri 12 Dec", with the year when it is not the current one. */
function weekdayDay(day: string, today: string): string {
	const text = shortDay(day);
	const year = Number(day.slice(0, 4));
	return year === Number(today.slice(0, 4)) ? text : `${text} ${year}`;
}

/**
 * "Next from us: Layout review · Fri 12 Dec" (a diamond marks an agreed date). A date that has
 * passed reads "was planned for Fri 5 Dec": it states the fact and never says late (P-5).
 */
export function nextFromUsLine(n: Next, today: string): string {
	const day = n.due_on ? weekdayDay(n.due_on, today) : '';
	const when = !n.due_on
		? 'date to be agreed'
		: n.due_on < today
			? `was planned for ${day}`
			: `${n.agreed ? '◆ ' : ''}${day}`;
	return `Next from us: ${n.milestone_name} · ${when}`;
}

/** "Latest seen: Version 2 of Hero film, shared 1 Dec · waiting on you". */
export function latestSeenLine(s: Seen, today: string): string {
	const what = s.client_number ? `Version ${s.client_number} of ${s.milestone_name}` : `the latest version of ${s.milestone_name}`;
	return `Latest seen: ${what}, shared ${dayText(s.shared_on, today)} · ${seenState(s, today)}`;
}

function seenState(s: Seen, today: string): string {
	switch (s.state) {
		case 'with_client':
			return 'waiting on you';
		case 'with_studio':
			return 'with the studio';
		case 'extra_pending':
			return 'waiting for the studio to accept your extra round';
		case 'approved':
			if (s.on_behalf) {
				return `approved by the studio on your behalf · agreed ${viaPhrase(s.on_behalf.via)}, ${dayText(s.on_behalf.agreed_on, today)}`;
			}
			return s.approved_on ? `approved ${dayText(s.approved_on, today)}` : 'approved';
		default:
			return 'not shared yet';
	}
}

/** "Final 1: Hero cut, taken back by the studio on 3 Dec: “reason”". It never says who. */
export function withdrawnFinalLine(f: Withdrawn, today: string): string {
	const name = f.label ? `Final ${f.client_number}: ${f.label}` : `Final ${f.client_number}`;
	return `${name}, taken back by the studio on ${dayText(f.withdrawn_on, today)}: “${f.reason}”`;
}
