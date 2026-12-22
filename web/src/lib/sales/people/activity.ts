/**
 * The lead page's one Activity list (16 Dec 2026, owner's decision: the Calls, WhatsApp and Email
 * tabs are gone). Everything that happened with the lead, newest first, by day: the history's
 * entries (calls, notes, status changes, meetings, moves), every WhatsApp message (theirs too:
 * the history only notes our sends) and every email. Pure, so it runs in the unit tests;
 * `Activity.svelte` loads the pieces and draws the list.
 *
 * A send that is both a history entry and a message (a WhatsApp send, an email) is shown once,
 * as the message, which carries its words; a brochure keeps its name from the entry.
 */
import { dayIn, rowDay } from '$lib/format';
import { CALENDAR, HISTORY, MAIL, MESSAGE, PHONE } from '$lib/ui/icons';
import type { PersonCall } from '../calls/api';
import type { EmailThread } from '../google/types';
import type { WaMessage, WaThread } from '../whatsapp/types';
import { entryLine } from './timeline-words';
import type { TimelineItem, TimelinePage } from './types';

/** What the Activity box writes. */
export type ComposeMode = 'note' | 'whatsapp' | 'email';
/** Where the WhatsApp thread's loading stands. */
export type WaPhase = 'loading' | 'ready' | 'claim' | 'gone' | 'failed';

export type ActivityGroup = 'calls' | 'whatsapp' | 'email' | 'notes' | 'changes';
export type ActivityFilter = 'all' | ActivityGroup;
export type ActivityIcon = 'call' | 'whatsapp' | 'email' | 'note' | 'meeting' | 'change';

export interface ActivityItem {
	key: string;
	at: string;
	group: ActivityGroup;
	icon: ActivityIcon;
	/** The bold words: "No answer", "WhatsApp from Ankit", "Note". */
	title: string;
	/** After the title: "try 2 of 6", "read", "Re: CGI films". */
	detail: string;
	/** The text under it: a note, a remark, a message. */
	body: string;
	/**
	 * A message or an email is a bubble on its writer's side, like WhatsApp (owner, 17 Dec):
	 * theirs on the left, ours on the right. Calls, notes and changes are not a conversation: null.
	 */
	side: 'ours' | 'theirs' | null;
	/** Next to a bubble: the lead's first name, "You", a colleague's first name, or empty. */
	by: string;
	/** Who did it (a rep's name); empty for the lead or the tool. */
	who: string;
	/** The history entry behind it, for Edit / Change / Delete. */
	entry: TimelineItem | null;
	/** The call behind it, for Play. */
	callId: string | null;
	/** The WhatsApp message behind it, for Retry and its picture or file. */
	wa: WaMessage | null;
	/** The email thread behind it, for Reply. */
	threadId: string | null;
}

/** A note's pencil. */
export const NOTE_ICON = 'M4 20h4L19 9l-4-4L4 16v4zM13.5 6.5l4 4';

/** One icon per kind, the same in the list and on the box's Note · WhatsApp · Email row
 *  (owner, 17 Dec: one design for the three). */
export const ACTIVITY_ICON: Record<ActivityIcon, string> = {
	call: PHONE,
	whatsapp: MESSAGE,
	email: MAIL,
	note: NOTE_ICON,
	meeting: CALENDAR,
	change: HISTORY
};

export const FILTERS: { value: ActivityFilter; label: string }[] = [
	{ value: 'all', label: 'All' },
	{ value: 'calls', label: 'Calls' },
	{ value: 'whatsapp', label: 'WhatsApp' },
	{ value: 'email', label: 'Email' },
	{ value: 'notes', label: 'Notes' },
	{ value: 'changes', label: 'Changes' }
];

const text = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** The lead's first name, for "WhatsApp from Ankit". */
function first(name: string): string {
	return name.trim().split(/\s+/)[0] || name;
}

const WA_STATUS: Record<string, string> = { queued: 'sending', sent: 'sent', delivered: 'delivered', read: 'read', failed: 'not sent' };

/** One history entry as an Activity item. */
export function fromEntry(i: TimelineItem, triesMax?: number | null): ActivityItem {
	const base: ActivityItem = {
		key: `t:${i.id}`,
		at: i.at,
		group: 'changes',
		icon: 'change',
		title: '',
		detail: '',
		body: '',
		side: null,
		by: '',
		who: i.actor_name ?? '',
		entry: i,
		callId: null,
		wa: null,
		threadId: null
	};
	const d = i.data ?? {};
	switch (i.kind) {
		case 'note':
			return { ...base, group: 'notes', icon: 'note', title: 'Note', body: i.summary };
		case 'call': {
			const connected = d.connected;
			const callId = i.ref_id;
			if (connected === true) {
				// The status by its name, never its key: the stored name, else the summary's first
				// sentence (the server words it with names).
				const to = text(d.to_label) || (i.summary.split('. ')[0] ?? '').replace(/\.$/, '').trim();
				return { ...base, group: 'calls', icon: 'call', title: 'Answered', detail: to, body: text(d.remark), callId };
			}
			if (connected === false) {
				const attempt = num(d.attempt);
				const tries = attempt ? (triesMax ? `try ${attempt} of ${triesMax}` : `try ${attempt}`) : '';
				return { ...base, group: 'calls', icon: 'call', title: 'No answer', detail: tries, body: text(d.remark), callId };
			}
			return { ...base, group: 'calls', icon: 'call', title: entryLine(i).replace(/\.$/, ''), callId };
		}
		case 'whatsapp':
			return { ...base, group: 'whatsapp', icon: 'whatsapp', title: 'WhatsApp', detail: '', body: entryLine(i) };
		case 'email': {
			if (d.bounced === true) return { ...base, group: 'email', icon: 'email', title: 'Email bounced' };
			if (d.brochure === true) {
				const name = i.summary.replace(/^Brochure sent:\s*/, '');
				return { ...base, group: 'email', icon: 'email', title: 'Brochure sent', detail: name ? `${name} · by email` : 'by email' };
			}
			if (d.reminder === true) return { ...base, group: 'email', icon: 'email', title: entryLine(i).replace(/\.$/, '') };
			const inbound = d.direction === 'in';
			const subject = i.summary.replace(/^Email (sent|reply):\s*/, '');
			return { ...base, group: 'email', icon: 'email', title: inbound ? 'Email reply' : 'Email sent', detail: subject };
		}
		case 'meeting':
			return { ...base, icon: 'meeting', title: entryLine(i).replace(/\.$/, '') };
		default:
			return { ...base, title: entryLine(i).replace(/\.$/, '') };
	}
}

/** Who wrote ours, next to the bubble: "You" when it was the rep looking, else their first name. */
function byline(senderId: string | null | undefined, who: string, me: string | null | undefined): string {
	if (me && senderId && senderId === me) return 'You';
	return who ? first(who) : '';
}

/** One WhatsApp message as an Activity item. `name` is the lead's; `who` the rep who sent it,
 *  when known; `me` the rep looking (their own messages say "You"). */
export function fromWhatsApp(m: WaMessage, name: string, who = '', me: string | null = null): ActivityItem {
	const out = m.direction === 'out';
	const pictureOnly = m.media && ['(picture)', '(document)'].includes(m.body);
	return {
		key: `w:${m.id}`,
		at: m.at,
		group: 'whatsapp',
		icon: 'whatsapp',
		title: out ? (m.template ? 'WhatsApp template sent' : 'WhatsApp sent') : `WhatsApp from ${first(name)}`,
		detail: out ? [m.template ?? '', WA_STATUS[m.status] ?? ''].filter(Boolean).join(' · ') : '',
		body: pictureOnly ? '' : m.body,
		side: out ? 'ours' : 'theirs',
		by: out ? byline(m.sent_by, who, me) : first(name),
		who: out ? who : '',
		entry: null,
		callId: null,
		wa: m,
		threadId: null
	};
}

/** One email as an Activity item; `brochure` names a brochure sent in it (before 17 Dec),
 *  `files` the template's files it carried (since). */
export function fromEmail(
	m: EmailThread['messages'][number],
	thread: Pick<EmailThread, 'id' | 'subject' | 'mine'>,
	name: string,
	brochure: string | null,
	who = '',
	senderId: string | null = null,
	me: string | null = null,
	files: string[] = []
): ActivityItem {
	const inbound = m.direction === 'in';
	const subject = thread.subject || '(no subject)';
	return {
		key: `e:${m.id}`,
		at: m.at,
		group: 'email',
		icon: 'email',
		title: inbound ? `Email from ${first(name)}` : brochure !== null ? 'Brochure sent' : 'Email sent',
		detail: files.length ? `${files.join(', ')} · ${subject}` : brochure ? `${brochure} · ${subject}` : subject,
		body: (m.body_text || m.snippet || '').trim(),
		side: inbound ? 'theirs' : 'ours',
		by: inbound ? first(name) : byline(senderId, who, me),
		who: inbound ? '' : who,
		entry: null,
		callId: null,
		wa: null,
		threadId: thread.mine ? thread.id : null
	};
}

export interface ActivitySources {
	entries: TimelineItem[];
	whatsapp: WaMessage[];
	threads: EmailThread[];
	/** The lead's name. */
	name: string;
	triesMax?: number | null;
	/** The rep looking (their user id): their own messages say "You". */
	me?: string | null;
	/**
	 * The oldest moment every source has loaded down to (a source with older items still to
	 * fetch stops there); older items wait for "Show older", so the list never skips a gap.
	 */
	horizon?: string | null;
}

/** Everything, merged, newest first, each thing once. */
export function mergeActivity(s: ActivitySources): ActivityItem[] {
	const waIds = new Set(s.whatsapp.map((m) => m.id));
	const mailIds = new Set(s.threads.flatMap((t) => t.messages.map((m) => m.id)));
	const brochures = new Map<string, string>();
	// The files an email carried, by its message (review, 17 Dec: "Email · Brochure.pdf").
	const files = new Map<string, string[]>();
	// Who sent a message, as the history names them (a message carries only an id or an address).
	const senders = new Map<string, string>();
	const senderIds = new Map<string, string>();
	// Reps by id, as the history names them: a message carries only the sender's id.
	const names = new Map<string, string>();
	const items: ActivityItem[] = [];
	for (const e of s.entries) {
		const ref = e.ref_id;
		if (e.actor_id && e.actor_name) names.set(e.actor_id, e.actor_name);
		if (ref && e.actor_id) senderIds.set(ref, e.actor_id);
		if (e.kind === 'whatsapp' && ref && waIds.has(ref) && e.data?.opt_out !== true) {
			if (e.actor_name) senders.set(ref, e.actor_name);
			continue;
		}
		if (e.kind === 'email' && ref && mailIds.has(ref)) {
			if (e.data?.brochure === true) brochures.set(ref, e.summary.replace(/^Brochure sent:\s*/, ''));
			const carried = e.data?.files;
			if (Array.isArray(carried) && carried.length) files.set(ref, carried.map(String));
			if (e.actor_name) senders.set(ref, e.actor_name);
			continue;
		}
		items.push(fromEntry(e, s.triesMax));
	}
	const me = s.me ?? null;
	for (const m of s.whatsapp) items.push(fromWhatsApp(m, s.name, senders.get(m.id) ?? (m.sent_by ? names.get(m.sent_by) : undefined) ?? '', me));
	for (const t of s.threads)
		for (const m of t.messages) items.push(fromEmail(m, t, s.name, brochures.get(m.id) ?? null, senders.get(m.id) ?? '', senderIds.get(m.id) ?? null, me, files.get(m.id) ?? []));
	const horizon = s.horizon ? Date.parse(s.horizon) : null;
	return items
		.filter((i) => horizon === null || Date.parse(i.at) >= horizon)
		.sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || (a.key < b.key ? 1 : -1));
}

/** How many items each filter shows. */
export function countByGroup(items: ActivityItem[]): Record<ActivityFilter, number> {
	const c: Record<ActivityFilter, number> = { all: items.length, calls: 0, whatsapp: 0, email: 0, notes: 0, changes: 0 };
	for (const i of items) c[i.group]++;
	return c;
}

/**
 * The "Show" list over Activity (owner, 17 Dec): one dropdown, not a row of chips, so the channel
 * names are on screen once, on the box's Note · WhatsApp · Email row. "Everything", then each
 * kind with how many it shows ("Calls · 3"; no number when there are none).
 */
export function filterOptions(counts: Record<ActivityFilter, number>): { value: ActivityFilter; label: string }[] {
	return FILTERS.map((f) => ({
		value: f.value,
		label: f.value === 'all' ? 'Everything' : counts[f.value] > 0 ? `${f.label} · ${counts[f.value]}` : f.label
	}));
}

export function applyFilter(items: ActivityItem[], f: ActivityFilter): ActivityItem[] {
	return f === 'all' ? items : items.filter((i) => i.group === f);
}

/** The day heading: "Today · Wed 16 Dec", "Yesterday · Tue 15 Dec", "Mon 14 Dec". */
export function dayHeading(day: string, today: string, yesterday: string): string {
	const d = rowDay(day, today);
	if (day === today) return `Today · ${d}`;
	if (day === yesterday) return `Yesterday · ${d}`;
	return d;
}

/** The items by the day they fall on in `zone`, newest day first. */
export function byDay(items: ActivityItem[], zone: string, now: Date = new Date()): { day: string; heading: string; items: ActivityItem[] }[] {
	const today = dayIn(now, zone);
	const yesterday = dayIn(new Date(now.getTime() - 86_400_000), zone);
	const out: { day: string; heading: string; items: ActivityItem[] }[] = [];
	for (const i of items) {
		const day = dayIn(new Date(i.at), zone);
		const last = out[out.length - 1];
		if (last && last.day === day) last.items.push(i);
		else out.push({ day, heading: dayHeading(day, today, yesterday), items: [i] });
	}
	return out;
}

/** A row of the list: one item, or a run of WhatsApp messages folded into one block. */
export type ActivityRow =
	| { type: 'item'; item: ActivityItem }
	| {
			type: 'run';
			/** The run's first message (its oldest): a new message joins at the other end, so an
			 *  opened run stays open across a live reload. */
			key: string;
			/** Newest first, as the list is. */
			items: ActivityItem[];
	  };

/** How many WhatsApp messages in a row fold into one block, and how many it shows folded. */
export const RUN_MIN = 3;
export const RUN_SHOW = 3;

const isMessage = (i: ActivityItem) => i.wa !== null;

/**
 * Long chats fold (owner, 17 Dec): three or more WhatsApp messages in a row (both sides, nothing
 * else between them) become one block; calls, notes, emails and changes stay as they are. Run it
 * on one day's items, so a block never spans two days.
 */
export function foldRuns(items: ActivityItem[]): ActivityRow[] {
	const rows: ActivityRow[] = [];
	let i = 0;
	while (i < items.length) {
		let j = i;
		while (j < items.length && isMessage(items[j])) j++;
		if (j - i >= RUN_MIN) {
			const run = items.slice(i, j);
			rows.push({ type: 'run', key: `run:${run[run.length - 1].key}`, items: run });
			i = j;
		} else {
			// Fewer than RUN_MIN messages, or not a message: one row each.
			const end = Math.max(j, i + 1);
			for (; i < end; i++) rows.push({ type: 'item', item: items[i] });
		}
	}
	return rows;
}

/** A run's messages on show: the last (newest) RUN_SHOW, or all once it is opened. */
export function runShown(run: { key: string; items: ActivityItem[] }, open: ReadonlySet<string>): ActivityItem[] {
	return open.has(run.key) ? run.items : run.items.slice(0, RUN_SHOW);
}

/** The oldest moment all sources have reached; null when every source is complete. */
export function horizonOf(sources: { oldest: string | null; more: boolean }[]): string | null {
	let h: number | null = null;
	let at: string | null = null;
	for (const s of sources) {
		if (!s.more || !s.oldest) continue;
		const t = Date.parse(s.oldest);
		if (h === null || t > h) {
			h = t;
			at = s.oldest;
		}
	}
	return at;
}

/** A call's recording, by the call's id. */
export function recordings(calls: PersonCall[]): Map<string, PersonCall['recording']> {
	return new Map(calls.map((c) => [c.id, c.recording]));
}

/** What one "Show older" press brought for the lead it was pressed on (null: nothing to add). */
export interface OlderPages {
	timeline: TimelinePage | null;
	whatsapp: WaThread | null;
}

/** How "Show older" reads a page of each source (null: the read failed). */
export interface OlderReaders {
	timeline: (id: string, before: string) => Promise<TimelinePage | null>;
	whatsapp: (id: string, before: string) => Promise<WaThread | null>;
}

/**
 * One "Show older" press on lead `id`: the next page of the history (from `before`) and of the
 * WhatsApp thread (from `waBefore`, the oldest message shown), each only when there is more.
 * The page is reused from lead to lead (Skip, Save and next), so `current()` (the lead shown
 * now) is asked after every wait: once it is another lead, nothing more is read and nothing
 * read is handed back, so lead A's history never lands on lead B's page.
 */
export async function readOlder(
	id: string,
	current: () => string,
	from: { before: string | null; waBefore: string | null },
	read: OlderReaders
): Promise<OlderPages> {
	const none: OlderPages = { timeline: null, whatsapp: null };
	const out: OlderPages = { timeline: null, whatsapp: null };
	if (from.before) {
		out.timeline = await read.timeline(id, from.before);
		if (current() !== id) return none;
	}
	if (from.waBefore) {
		out.whatsapp = await read.whatsapp(id, from.waBefore);
		if (current() !== id) return none;
	}
	return out;
}

/**
 * The history after the page read its first page again (a live hint, an edit, the rep's own
 * note) for the same lead: the older pages already shown are kept, like the WhatsApp thread's
 * (review minor 9). What the fresh first page holds is dropped from them, and so is anything
 * newer than its oldest entry that it no longer holds (deleted); what a new entry pushed off the
 * first page (`shown`, the first page as it was) joins them, so nothing goes missing. Their
 * cursor stays; with none shown, or when the fresh page holds everything, the fresh page's.
 */
export function keepOlder(
	fresh: TimelinePage,
	shown: TimelineItem[],
	older: TimelineItem[],
	before: string | null
): { older: TimelineItem[]; before: string | null } {
	if (older.length === 0 || fresh.next_before === null) return { older: [], before: fresh.next_before };
	const have = new Set(fresh.items.map((i) => i.id));
	const oldest = fresh.items[fresh.items.length - 1];
	const kept = [...shown, ...older].filter((i) => !have.has(i.id) && (!oldest || i.at <= oldest.at));
	return { older: kept, before };
}
