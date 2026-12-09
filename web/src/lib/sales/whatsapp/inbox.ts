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
