/**
 * The project history as sentences, per audience (Plan 3B D10). The client reads "by the studio
 * on your behalf" and never a studio person's name; the studio reads "for the client" and the
 * recorder (named by the API, "Studio" without `people.view_artist_names`). Never "override" or
 * "proxy".
 */
import type {
	Channel,
	DateChangeFacts,
	FinalsFacts,
	HistoryEntryClient,
	HistoryEntryStudio,
	PlanConfirmedFacts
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

/** A calendar day (`YYYY-MM-DD`) as "2 Dec", with no time zone involved. */
export function dayText(day: string): string {
	const [, m, d] = day.split('-').map(Number);
	if (!m || !d || m < 1 || m > 12) return day;
	return `${d} ${MONTHS[m - 1]}`;
}

/** A note or reason as quoted detail text. */
function quoted(text: string | null | undefined): string | undefined {
	const t = text?.trim();
	return t ? `“${t}”` : undefined;
}

function finalName(f: FinalsFacts): string {
	return f.label ? `Final ${f.client_number}: ${f.label}` : `Final ${f.client_number}`;
}

/** What a decided date change asked for, with the verb ("agreed" or "declined"). */
function changeText(f: DateChangeFacts, verb: string): string {
	switch (f.change_kind) {
		case 'move':
			return `New date for ${f.milestone_name} ${verb}: ${dayText(f.from)} → ${f.to ? dayText(f.to) : ''}`.trimEnd();
		case 'remove':
			return `Removing ${f.milestone_name} from the plan ${verb}`;
		default:
			return `Making ${f.milestone_name} studio-only ${verb}`;
	}
}

export interface HistoryLine {
	text: string;
	detail?: string;
}

/** One history entry as a sentence for its audience, with the note or reason as detail. */
export function historyLine(entry: HistoryEntryClient, audience: 'client'): HistoryLine;
export function historyLine(entry: HistoryEntryStudio, audience: 'studio'): HistoryLine;
export function historyLine(
	entry: HistoryEntryClient | HistoryEntryStudio,
	audience: 'client' | 'studio'
): HistoryLine;
export function historyLine(
	entry: HistoryEntryClient | HistoryEntryStudio,
	audience: 'client' | 'studio'
): HistoryLine {
	return audience === 'client'
		? clientLine(entry as HistoryEntryClient)
		: studioLine(entry as HistoryEntryStudio);
}

function line(text: string, detail?: string): HistoryLine {
	return detail ? { text, detail } : { text };
}

function clientLine(e: HistoryEntryClient): HistoryLine {
	const day = dayText(e.happened_on);
	const ob = e.on_behalf ?? null;
	// Who decided, as the client reads it.
	const who = ob
		? `by the studio on your behalf · agreed ${viaPhrase(ob.via)}, ${dayText(ob.agreed_on)}`
		: e.by.side === 'client'
			? `by ${e.by.name} · ${day}`
			: `by the studio · ${day}`;
	const note = quoted(ob?.note);
	switch (e.kind) {
		case 'plan_confirmed':
			return line(`Plan confirmed ${who}`, note);
		case 'date_change_approved':
		case 'date_change_declined': {
			const verb = e.kind === 'date_change_approved' ? 'agreed' : 'declined';
			return line(`${changeText(e.facts as DateChangeFacts, verb)} · ${who}`, note);
		}
		case 'finals_released':
			return line(`Final files released · ${finalName(e.facts as FinalsFacts)} · ${day}`);
		case 'finals_withdrawn': {
			const f = e.facts as FinalsFacts;
			return line(`${finalName(f)} taken back by the studio · ${day}`, quoted(f.reason));
		}
		default:
			return line(day);
	}
}

function studioLine(e: HistoryEntryStudio): HistoryLine {
	const day = dayText(e.happened_on);
	const ob = e.on_behalf ?? null;
	const name = (ob?.recorded_by ?? e.by)?.name ?? 'Studio';
	const who = ob
		? `for the client by ${name} · agreed ${viaPhrase(ob.via)}, ${dayText(ob.agreed_on)}`
		: `by ${name} · ${day}`;
	const note = quoted(ob?.note);
	switch (e.kind) {
		case 'plan_confirmed': {
			const v = (e.facts as PlanConfirmedFacts).version;
			return line(`Plan v${v} confirmed ${who}`, note);
		}
		case 'date_change_approved':
		case 'date_change_declined': {
			const verb = e.kind === 'date_change_approved' ? 'agreed' : 'declined';
			return line(`${changeText(e.facts as DateChangeFacts, verb)} · ${who}`, note);
		}
		case 'finals_released':
			return line(`${finalName(e.facts as FinalsFacts)} released by ${name} · ${day}`);
		case 'finals_withdrawn': {
			const f = e.facts as FinalsFacts;
			return line(`${finalName(f)} withdrawn by ${name} · ${day}`, quoted(f.reason));
		}
		default:
			return line(day);
	}
}
