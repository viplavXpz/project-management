/** Reading an Inbox row (design §8.6). */
import type { InboxChannel, InboxFilter, InboxItem } from './types';

export const CHANNEL_LABEL: Record<InboxChannel, string> = {
	whatsapp: 'WhatsApp',
	email: 'Email',
	call: 'Missed call'
};

/** "WhatsApp · Email". */
export function channelsText(item: Pick<InboxItem, 'channels'>): string {
	return item.channels.map((c) => CHANNEL_LABEL[c.channel]).join(' · ');
}

/** How long a row has waited, in short plain words: "just now", "12 min", "3 h", "2 days". */
export function waitingText(since: string, now: Date = new Date()): string {
	const ms = now.getTime() - Date.parse(since);
	if (Number.isNaN(ms) || ms < 60_000) return 'just now';
	const min = Math.floor(ms / 60_000);
	if (min < 60) return `${min} min`;
	const h = Math.floor(min / 60);
	if (h < 24) return `${h} h`;
	const d = Math.floor(h / 24);
	return d === 1 ? '1 day' : `${d} days`;
}

/** The newest wait the rep is looking at: what Done compares with (nothing newer is cleared). */
export function seenAtFor(item: Pick<InboxItem, 'channels'>): string {
	let best = item.channels[0]?.last_at ?? new Date().toISOString();
	for (const c of item.channels) if (Date.parse(c.last_at) > Date.parse(best)) best = c.last_at;
	return best;
}

/** The query string of a list: only what differs from the usual view. */
export function listQuery(filter: InboxFilter, channel: InboxChannel | null, cursor?: string | null): string {
	const q = new URLSearchParams();
	if (filter !== 'usual') q.set('filter', filter);
	if (channel) q.set('channel', channel);
	if (cursor) q.set('cursor', cursor);
	const s = q.toString();
	return s ? `?${s}` : '';
}

export const FILTER_LABEL: Record<InboxFilter, string> = {
	usual: 'Mine and unassigned',
	mine: 'Mine',
	unassigned: 'Unassigned',
	all: 'Everyone'
};

/** The filters this person may pick (Everyone needs to see all). */
export function filtersFor(canSeeAll: boolean): InboxFilter[] {
	return canSeeAll ? ['usual', 'mine', 'unassigned', 'all'] : ['usual', 'mine', 'unassigned'];
}

/** After a row is done, the one to open next: the one below, else the one above, else none. */
export function nextAfter(items: Pick<InboxItem, 'person_id'>[], doneId: string): string | null {
	const i = items.findIndex((x) => x.person_id === doneId);
	if (i < 0) return items[0]?.person_id ?? null;
	return items[i + 1]?.person_id ?? items[i - 1]?.person_id ?? null;
}

/** How urgent a wait is: under an hour is fine, up to a day is late, past a day is long overdue.
 *  (The studio sets no target of its own; one hour is the plain default.) */
export type WaitLevel = 'ok' | 'late' | 'overdue';
export function waitLevel(since: string, now: Date = new Date()): WaitLevel {
	const ms = now.getTime() - Date.parse(since);
	if (Number.isNaN(ms) || ms < 3_600_000) return 'ok';
	return ms < 86_400_000 ? 'late' : 'overdue';
}

/** The age with its meaning in words, so colour is never the only sign: "2 h, waiting". */
export function waitingLine(since: string, now: Date = new Date()): string {
	const base = waitingText(since, now);
	const level = waitLevel(since, now);
	if (level === 'ok') return base;
	return level === 'late' ? `${base}, waiting` : `${base}, overdue`;
}

/** Who a row belongs to, in a word or two: "Unassigned", or the rep's name when the server gives
 *  it. The viewer's own rows say nothing (null): the list is theirs already. */
export function ownerTag(
	item: { unassigned: boolean; owner_id: string | null; owner_name?: string | null },
	meId: string
): { text: string; kind: 'open' | 'other' } | null {
	if (item.unassigned || !item.owner_id) return { text: 'Unassigned', kind: 'open' };
	if (item.owner_id === meId) return null;
	return { text: item.owner_name ?? 'With another rep', kind: 'other' };
}
