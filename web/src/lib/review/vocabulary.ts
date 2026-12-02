/**
 * The review's words per audience (D14, D34, D38): what clients read for each status, the
 * studio's stored words, how logged feedback is credited ("the studio", never a name), the
 * feedback due line, and a short summary of a mark. Pure, so it is unit-tested.
 */
import { IST_DEADLINE } from '$lib/format';
import { timecode, type Fps } from '$lib/media/frames';
import { dayText } from '$lib/project/history';
import type { ClientStatus, CommentStatus } from './types';
import type { AnchorLike } from './anchors';

/** Every client status, in lifecycle order. */
export const CLIENT_STATUSES: readonly ClientStatus[] = [
	'draft',
	'with_studio',
	'being_changed',
	'changed',
	'confirmed',
	'reopened',
	'not_changing'
];

/** What a client reads for a status: "Changed in Version 3", "Not changing: {reason}". */
export function clientStatusText(
	status: ClientStatus,
	addressedIn: number | null | undefined,
	reason?: string | null
): string {
	switch (status) {
		case 'draft':
			return 'Not sent yet';
		case 'with_studio':
			return 'With the studio';
		case 'being_changed':
			return 'Being worked on';
		case 'changed':
			return addressedIn ? `Fixed in Version ${addressedIn}` : 'Fixed in a newer version';
		case 'confirmed':
			return 'Looks good';
		case 'reopened':
			return 'Sent back';
		case 'not_changing':
			return reason?.trim() ? `Not changing: ${reason.trim()}` : 'Not changing';
	}
}

/** The stored status as studio lists show it. */
export function studioStatusText(status: CommentStatus): string {
	switch (status) {
		case 'pending':
			return 'Not sent yet';
		case 'logged':
			return 'From the client, not recorded yet';
		case 'open':
			return 'Not started';
		case 'in_progress':
			return 'In progress';
		case 'addressed':
			return 'Fixed';
		case 'verified':
			return 'Client: looks good';
		case 'reopened':
			return 'Client: not yet';
		case 'not_changing':
			return 'Not changing';
		case 'resolved':
			return 'Resolved';
	}
}

const VIA_NOUN: Record<string, string> = {
	call: 'call',
	meeting: 'meeting',
	email: 'email',
	whatsapp: 'WhatsApp message',
	other: 'conversation'
};

/** "Added by the studio from your call, 2 Dec": how the client agreed it, never who typed it. */
export function loggedLine(onBehalf: { via: string; agreed_on: string; note?: string }, today?: string): string {
	const noun = VIA_NOUN[onBehalf.via] ?? 'conversation';
	return `Added by the studio from your ${noun}, ${dayText(onBehalf.agreed_on, today)}`;
}

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];

/** "Tue 2 Dec" (the year when it is not this year's). */
export function weekdayDay(day: string, today?: string): string {
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d) return day;
	const weekday = WEEKDAYS[new Date(Date.UTC(y, m - 1, d)).getUTCDay()];
	return `${weekday} ${dayText(day, today)}`;
}

/** "Feedback due Tue 2 Dec", "Feedback due today", "Feedback was due Tue 2 Dec"; '' without a date. */
export function dueLine(due: string | null | undefined, today: string): string {
	if (!due) return '';
	if (due === today) return `Feedback due today (${IST_DEADLINE})`;
	return due < today ? `Feedback was due ${weekdayDay(due, today)}` : `Feedback due ${weekdayDay(due, today)} (${IST_DEADLINE})`;
}

type MarkInput = AnchorLike & { fps?: Fps | null };

const KIND_WORD = { point: 'Point', rect: 'Area' } as const;

/**
 * A mark in a few words: "Point · frame 121 · 00:00:05:00" (frames count from 1, like the
 * player's readout), "Whole frame · …", "Point · range 00:00:04:12–00:00:06:00", "Area",
 * "Whole item", "Pin on Cap/Mesh_2".
 */
export function markSummary(a: MarkInput): string {
	if (a.kind === 'pin') return `Pin on ${a.pin?.mesh_path ?? 'the model'}${a.pin?.approximate ? ' (approximate)' : ''}`;
	const fps = a.fps;
	const video = fps && a.frame != null;
	const what = a.kind === 'whole' ? (video ? 'Whole frame' : 'Whole item') : KIND_WORD[a.kind];
	if (!video) return what;
	if (a.range && a.range.length === 2) {
		return `${what} · range ${timecode(a.range[0], fps)}–${timecode(a.range[1], fps)}`;
	}
	return `${what} · frame ${a.frame! + 1} · ${timecode(a.frame!, fps)}`;
}
