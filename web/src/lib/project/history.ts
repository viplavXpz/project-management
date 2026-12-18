/**
 * The project history as sentences, per audience (Plan 3B D10). The client reads "on a call. Added
 * by the studio" (by name only for the project's contact) and no other studio person's name; the studio reads "for the client" and the
 * recorder (named by the API, "Studio" without `people.view_artist_names`). Never "override" or
 * "proxy".
 */
import { istToday } from '$lib/format';
import type {
	Channel,
	DateChangeFacts,
	DelayFacts,
	FinalsFacts,
	HistoryEntryClient,
	HistoryEntryStudio,
	PlanConfirmedFacts,
	ReviewEventFacts
} from './types';

/** Every channel, in the order the record dialog offers them. */
export const CHANNELS: readonly Channel[] = ['call', 'meeting', 'email', 'whatsapp', 'other'];

/** The channel's label in the record dialog. */
export const CHANNEL_LABEL: Record<Channel, string> = {
	call: 'Call',
	meeting: 'Meeting',
	email: 'Email',
	whatsapp: 'WhatsApp',
	other: 'Other'
};

/** How the agreement reads in a sentence ("agreed on a call"): the same as `domain::on_behalf::via_phrase`. */
export function viaPhrase(via: Channel): string {
	switch (via) {
		case 'call':
			return 'on a call';
		case 'meeting':
			return 'in a meeting';
		case 'email':
			return 'by email';
		case 'whatsapp':
			return 'on WhatsApp';
		default:
			return 'outside the portal';
	}
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/**
 * A calendar day (`YYYY-MM-DD`) as "2 Dec", with no time zone involved. The year is added when
 * it is not the current one (in IST, or `today`'s), so an old entry is never taken for this year's.
 */
export function dayText(day: string, today: string = istToday()): string {
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d || m < 1 || m > 12) return day;
	const text = `${d} ${MONTHS[m - 1]}`;
	return y === Number(today.slice(0, 4)) ? text : `${text} ${y}`;
}

/** A note or reason as quoted detail text. */
function quoted(text: string | null | undefined): string | undefined {
	const t = text?.trim();
	return t ? `“${t}”` : undefined;
}

/** D34: plan snapshots are never "versions" to people: the first is the plan, later ones updates. */
function planName(f: PlanConfirmedFacts): string {
	return (f.version ?? 1) > 1 ? 'Plan update' : 'Plan';
}

function finalName(f: FinalsFacts): string {
	return f.label ? `Final ${f.client_number}: ${f.label}` : `Final ${f.client_number}`;
}

/** The same set of finals in the client's words (UX review 11.5): "Final files (set 1)". */
function clientFinalName(f: FinalsFacts): string {
	return f.label ? `Final files (set ${f.client_number}): ${f.label}` : `Final files (set ${f.client_number})`;
}

/** What a decided date change asked for, with the verb ("agreed" or "declined"). */
function changeText(f: DateChangeFacts, verb: string, today: string): string {
	switch (f.change_kind) {
		case 'move':
			return `New date for ${f.milestone_name} ${verb}: ${dayText(f.from, today)} → ${f.to ? dayText(f.to, today) : ''}`.trimEnd();
		case 'remove':
			return `Removing ${f.milestone_name} from the plan ${verb}`;
		default:
			return `Making ${f.milestone_name} studio-only ${verb}`;
	}
}

/** "Version 2 of Hero film" (or the milestone alone when no version is named). */
function reviewTarget(f: ReviewEventFacts): string {
	return f.version_client_number ? `Version ${f.version_client_number} of ${f.milestone_name}` : f.milestone_name;
}

/**
 * The review events of Plan 4 (D41). `who` is the decider as this audience reads it ("by Riya",
 * "on a call. Added by the studio", "for the client by Lena · …"); `studioName`
 * is who acted for the studio's own events ("the studio" for clients, the person for the studio).
 */
function reviewLine(
	kind: string,
	f: ReviewEventFacts,
	who: string,
	studioName: string,
	note: string | undefined
): HistoryLine | null {
	const target = reviewTarget(f);
	const round = f.round ? ` (round ${f.round})` : '';
	switch (kind) {
		case 'feedback_sent':
			if (f.added) {
				const n = f.comments ?? 0;
				const to = f.round ? ` to round ${f.round}` : '';
				return line(`${n} ${n === 1 ? 'comment' : 'comments'} added${to} on ${target} ${who}`, note);
			}
			return line(`Feedback sent on ${target}${round} ${who}`, note);
		case 'items_approved': {
			const n = f.items_approved ?? 0;
			return line(`${n} ${n === 1 ? 'item' : 'items'} approved on ${target} ${who}`, note);
		}
		case 'version_approved':
			return line(`${target} approved ${who}`, note);
		case 'changes_checked': {
			const n = f.checked ?? 0;
			return line(`${n} ${n === 1 ? 'change' : 'changes'} checked on ${target} ${who}`, note);
		}
		case 'extra_round_requested':
			return line(`Extra round asked for on ${target}${round} ${who}`, note);
		case 'extra_round_decided': {
			const verb = f.decision === 'declined' ? 'not accepted' : 'accepted';
			return line(`Extra round${f.round ? ` ${f.round}` : ''} ${verb} by ${studioName}`, quoted(f.reason));
		}
		case 'review_reopened':
			return line(`Review of ${f.milestone_name} reopened by ${studioName}`, quoted(f.reason));
		default:
			return null;
	}
}

/** 0128: the studio moved the dates, or the project went on hold and came back (both audiences). */
function delayLine(kind: string, f: DelayFacts, today: string, client = false): HistoryLine | null {
	const days = (n: number | null | undefined) => `${n ?? 0} working ${n === 1 ? 'day' : 'days'}`;
	const moves = (f.moves ?? []).map((m) => `${m.milestone_name}: ${dayText(m.to, today)}`).join(', ');
	switch (kind) {
		case 'dates_shifted':
			// The studio's own late step is never put down to the client's feedback.
			if (f.cause === 'studio_late') return line(`Dates updated from ${f.milestone_name ?? 'a step'}`, moves || undefined);
			return line(`Dates moved by ${days(f.days)} after the feedback on ${f.milestone_name ?? 'a step'}`, moves || undefined);
		case 'project_paused':
			return line(`On hold from ${f.paused_on ? dayText(f.paused_on, today) : 'today'}`, quoted(f.reason));
		case 'project_resumed':
			// The client reads of their own dates only; none of them moved, so they were kept.
			return line(f.moved && (moves || !client) ? `Back on, dates moved by ${days(f.days)}` : 'Back on, dates kept', moves || undefined);
		default:
			return null;
	}
}

export interface HistoryLine {
	text: string;
	detail?: string;
}

/** One history entry as a sentence for its audience, with the note or reason as detail. */
export function historyLine(entry: HistoryEntryClient, audience: 'client', today?: string): HistoryLine;
export function historyLine(entry: HistoryEntryStudio, audience: 'studio', today?: string): HistoryLine;
export function historyLine(
	entry: HistoryEntryClient | HistoryEntryStudio,
	audience: 'client' | 'studio',
	today?: string
): HistoryLine;
export function historyLine(
	entry: HistoryEntryClient | HistoryEntryStudio,
	audience: 'client' | 'studio',
	today: string = istToday()
): HistoryLine {
	return audience === 'client'
		? clientLine(entry as HistoryEntryClient, today)
		: studioLine(entry as HistoryEntryStudio, today);
}

function line(text: string, detail?: string): HistoryLine {
	return detail ? { text, detail } : { text };
}

/**
 * "recorded 5 Dec" when a decision was written down on another day than the one agreed (P-4):
 * a backdated record is never mistaken for one made that day. The agreed day itself is the
 * entry's day, so it is not repeated.
 */
export function recordedText(at: string, agreedOn: string, today: string = istToday()): string {
	const recorded = istToday(new Date(at));
	return recorded === agreedOn ? '' : ` · recorded ${dayText(recorded, today)}`;
}

/** The reason of a date change (shown to both audiences, P-5) then the note of a recorded decision. */
function reasonAndNote(reason: string | null | undefined, note: string | null | undefined): string | undefined {
	const r = quoted(reason);
	const n = quoted(note);
	if (r && n) return `Reason: ${r}
Note: ${n}`;
	if (r) return `Reason: ${r}`;
	return n;
}

function clientLine(e: HistoryEntryClient, today: string): HistoryLine {
	const ob = e.on_behalf ?? null;
	// Who decided, as the client reads it. The day is the entry's own (the column beside it).
	// A recorded decision says how it was given and who added it, never that the client did it here.
	const how = e.approved_how?.how === 'recorded' ? e.approved_how : null;
	const added = ob ? recordedText(e.at, ob.agreed_on, today).replace(' · recorded', ',') : '';
	const who = ob
		? `${viaPhrase(ob.via)}. Added by ${how?.added_by ?? 'the studio'}${added}`
		: e.by.side === 'client'
			? // The reader's own act says "you" (UX review 11.5).
				'by_you' in e.by && e.by.by_you
				? 'by you'
				: `by ${e.by.name}`
			: 'by the studio';
	const note = quoted(ob?.note);
	switch (e.kind) {
		case 'plan_confirmed': {
			return line(`${planName(e.facts as PlanConfirmedFacts)} confirmed ${who}`, note);
		}
		case 'date_change_approved':
		case 'date_change_declined': {
			const verb = e.kind === 'date_change_approved' ? 'agreed' : 'declined';
			const f = e.facts as DateChangeFacts;
			return line(`${changeText(f, verb, today).replace(' → ', ' to ')}, ${who}`, reasonAndNote(f.reason, ob?.note));
		}
		case 'finals_released':
			return line(`${clientFinalName(e.facts as FinalsFacts)} delivered`);
		case 'finals_withdrawn': {
			const f = e.facts as FinalsFacts;
			// UX review 11.5: "replaced", not studio jargon about taking files back.
			return line(`${clientFinalName(f)} were replaced`, quoted(f.reason));
		}
		case 'dates_shifted':
		case 'project_paused':
		case 'project_resumed':
			return delayLine(e.kind, e.facts as DelayFacts, today, true) ?? line('');
		default:
			return reviewLine(e.kind, e.facts as ReviewEventFacts, who, 'the studio', note) ?? line('');
	}
}

function studioLine(e: HistoryEntryStudio, today: string): HistoryLine {
	const ob = e.on_behalf ?? null;
	const name = (ob?.recorded_by ?? e.by)?.name ?? 'Studio';
	// A client person is told apart from studio people by their side, not by a name alone.
	const actor = !ob && e.actor_side === 'client' ? `${name} (client)` : name;
	const who = ob
		? `for the client by ${name} · agreed ${viaPhrase(ob.via)}${recordedText(e.at, ob.agreed_on, today)}`
		: `by ${actor}`;
	const note = quoted(ob?.note);
	switch (e.kind) {
		case 'plan_confirmed': {
			return line(`${planName(e.facts as PlanConfirmedFacts)} confirmed ${who}`, note);
		}
		case 'date_change_approved':
		case 'date_change_declined': {
			const verb = e.kind === 'date_change_approved' ? 'agreed' : 'declined';
			const f = e.facts as DateChangeFacts;
			return line(`${changeText(f, verb, today)} · ${who}`, reasonAndNote(f.reason, ob?.note));
		}
		case 'finals_released':
			return line(`${finalName(e.facts as FinalsFacts)} delivered by ${name}`);
		case 'finals_withdrawn': {
			const f = e.facts as FinalsFacts;
			return line(`${finalName(f)} taken back by ${name}`, quoted(f.reason));
		}
		case 'dates_shifted':
		case 'project_paused':
		case 'project_resumed': {
			const l = delayLine(e.kind, e.facts as DelayFacts, today) ?? line('');
			return { ...l, text: `${l.text} · by ${name}` };
		}
		default:
			return reviewLine(e.kind, e.facts as ReviewEventFacts, who, name, note) ?? line('');
	}
}
