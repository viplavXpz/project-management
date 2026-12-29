/**
 * The one line above Save that says what saving does to the lead's next action: kept or cleared
 * (the owner, 29 Dec). `keptByDefault` is the server's own rule for a save that does not say
 * (domain `sales/status.rs`); the form then always sends the choice shown, so Save does what the
 * line says. Pure, so it runs in the unit tests.
 */
import type { NextAction } from './next-action';
import { dayWords, meetingNextAction } from './status-picker';
import type { SetStatusBody, StatusDef } from './types';

/** The statuses whose misses count tries (the server's `COUNTS_TRIES`). */
const COUNTS_TRIES: readonly string[] = ['UNKNOWN', 'FU', 'NR', 'NC'];
const NO_ANSWER: readonly string[] = ['NR', 'NC'];

/** The lead as it is before the save. */
export interface LineLead {
	status: string;
	lane?: string | null;
	follow_up_on: string | null;
	follow_up_action?: string | null;
}

/** The lead just before an outcome, as the timeline gives it to the outcome's author. */
export interface BeforeNext extends LineLead {
	tries: number;
	last_try_at: string | null;
}

/** How the outcome is saved: a call's wrap-up that was answered or not ("miss" is also a change
 *  to No answer), "Log an outcome" by hand, the table's status cell, or a change of an outcome. */
export type SaveHow = 'answered' | 'miss' | 'log' | 'table' | 'edit';

export interface LineInput {
	lead: LineLead;
	/** The status the save sets; null: a miss that leaves the status as it is. */
	def: Pick<StatusDef, 'code' | 'lane' | 'needs_follow_up'> | null;
	how: SaveHow;
	/** The call's day on the lead's clock (today, except when an outcome is changed). */
	today: string;
	/** A miss this morning or afternoon already counted: this one spends nothing. */
	repeatMiss?: boolean;
}

/** A call due on the day or earlier: this call was it. */
function dueCall(lead: LineLead, today: string): boolean {
	return !!lead.follow_up_on && lead.follow_up_on <= today && (lead.follow_up_action ?? 'call') === 'call';
}

/** No response by hand on a lead someone qualified changes nothing, whatever is sent. */
export function choiceIgnored(i: Pick<LineInput, 'lead' | 'def' | 'how'>): boolean {
	const { lead, def, how } = i;
	if (!def) return true;
	return (how === 'log' || how === 'table') && NO_ANSWER.includes(def.code) && def.lane !== 'closed' && lead.lane !== 'closed' && !COUNTS_TRIES.includes(lead.status);
}

/** What the server does with the next action when the request says nothing (for a status that
 *  needs no follow-up, or a miss). */
export function keptByDefault(i: LineInput): boolean {
	const { lead, def, how, today } = i;
	if (!def || choiceIgnored(i)) return true;
	// A closed status removes it (`apply_status`).
	if (def.lane === 'closed') return false;
	// Into the meeting lane: the call after the meeting takes its place (`meeting_next_action`).
	if (def.lane === 'meeting') return lead.lane === 'meeting';
	// Call back or Mail brochure given up (`clear_on_give_up`).
	if ((lead.status === 'CB' || lead.status === 'MB') && (def.code === 'NR' || def.code === 'FOK')) return false;
	const noAnswer = NO_ANSWER.includes(def.code);
	// A miss on a lead nobody has reached spends a call due (`spent_call_back`).
	const miss = how === 'miss' || ((how === 'log' || how === 'table') && noAnswer);
	if (miss) return !(COUNTS_TRIES.includes(lead.status) && lead.lane !== 'closed' && !i.repeatMiss && dueCall(lead, today));
	// An answer to a status with no follow-up spends a call due (`spend_on_answer`): after a call
	// or Log outcome; the table only on a change of status; a changed outcome never.
	const answered = how === 'answered' || how === 'log' || (how === 'table' && def.code !== lead.status);
	return !(answered && !noAnswer && dueCall(lead, today));
}

export interface NextActionLine {
	text: string;
	/** What the request says (`keep_next_action`); null: nothing to say. */
	keep: boolean | null;
	/** The words of the switch; null: no switch. */
	toggle: string | null;
	/** Into the meeting lane (`data-meeting-next`): "kept", or the day of the call after it. */
	meeting?: string;
}

const KIND: Record<NextAction, string> = { call: 'call', email: 'email', whatsapp: 'WhatsApp' };

/** "Next action Wed 23 Dec (call)". */
function named(lead: LineLead): string {
	const a = lead.follow_up_action === 'email' || lead.follow_up_action === 'whatsapp' ? lead.follow_up_action : 'call';
	return `Next action ${dayWords(lead.follow_up_on!)} (${KIND[a]})`;
}

/**
 * The line, or null when there is nothing to say: the status sets a new day, or the lead has no
 * next action (into the meeting lane it still says which call the save adds).
 */
export function nextActionLine(
	i: LineInput & {
		/** The rep's switch; null: not touched. */
		choice?: boolean | null;
		/** A move into the meeting lane, or a meeting moved: its day ('' until picked), today on the
		 *  rep's clock and the meeting's day before. */
		meeting?: { day: string; today: string; was?: string } | null;
		/** Saving books the meeting first: the booking sets the call after it, so no switch. */
		booksFirst?: boolean;
	}
): NextActionLine | null {
	const { lead, def, meeting } = i;
	if (def?.needs_follow_up && def.lane !== 'closed') return null;
	const has = !!lead.follow_up_on;
	const kept = i.choice ?? keptByDefault(i);
	if (def?.lane === 'meeting') {
		const plan = meetingNextAction(meeting?.day ?? '', lead.follow_up_on, meeting?.today ?? i.today);
		if (lead.lane !== 'meeting') {
			if (!has) return { text: `Next action: ${plan.text}.`, keep: null, toggle: null, meeting: plan.after };
			const can = plan.keepable && !i.booksFirst;
			const keeps = can && i.choice === true;
			return {
				text: keeps ? `${named(lead)} will be kept` : `${named(lead)} will be cleared: ${plan.text}`,
				keep: keeps,
				toggle: can ? (keeps ? 'Clear it instead' : 'Keep it instead') : null,
				meeting: keeps ? 'kept' : plan.after
			};
		}
		// Already a meeting: the call after it moves with the meeting's day, whatever is sent.
		const before = meeting?.was ? meetingNextAction(meeting.was, null, meeting.today).after : '';
		if (has && before && plan.after && before !== plan.after && lead.follow_up_on === before && (lead.follow_up_action ?? 'call') === 'call') {
			return { text: `${named(lead)} will move to ${dayWords(plan.after)}`, keep: true, toggle: null };
		}
	}
	if (!has) return null;
	return {
		text: `${named(lead)} will be ${kept ? 'kept' : 'cleared'}`,
		keep: kept,
		toggle: choiceIgnored(i) ? null : kept ? 'Clear it instead' : 'Keep it instead'
	};
}

/** The body with the line's choice, so Save does exactly what the line says. */
export function withKeep<B extends SetStatusBody>(body: B, line: NextActionLine | null): B {
	return line && line.keep !== null ? { ...body, keep_next_action: line.keep } : body;
}

/** A ticked lead as the table holds it. */
export interface BulkLead {
	status: string;
	follow_up_on: string | null;
}

/** A move from these to these clears the next action (the server's `clear_on_give_up`). */
const GIVE_UP_FROM: readonly string[] = ['CB', 'MB'];
const GIVE_UP_TO: readonly string[] = ['NR', 'FOK'];
const GIVE_UP_WORDS = 'on Call back and Mail brochure leads';

/**
 * The same line for the bulk status change. `picked`: the ticked leads, or null when the page does
 * not hold them all ("Select all N matching"). `keep` null: the request says nothing, so each lead
 * follows the server's own rule (only where the ticked leads would differ).
 */
export function bulkNextLine(def: Pick<StatusDef, 'code' | 'lane' | 'needs_follow_up'> | null | undefined, picked: readonly BulkLead[] | null, choice: boolean | null = null): NextActionLine | null {
	if (!def || (def.needs_follow_up && def.lane !== 'closed')) return null;
	const dated = picked?.filter((l) => l.follow_up_on) ?? null;
	if (dated && !dated.length) return null;
	// The call after the meeting takes its place; nothing to choose for many meetings at once.
	if (def.lane === 'meeting') return { text: 'Next actions may be replaced by a call after the meeting.', keep: null, toggle: null };
	const who = dated ? `${dated.length} of the selected leads ${dated.length === 1 ? 'has' : 'have'} a next action: it will be` : 'Any next actions will be';
	let byDefault: boolean | null = def.lane !== 'closed';
	if (byDefault && GIVE_UP_TO.includes(def.code)) {
		const givenUp = dated?.filter((l) => GIVE_UP_FROM.includes(l.status)).length;
		byDefault = givenUp === 0 ? true : givenUp !== undefined && givenUp === dated?.length ? false : null;
	}
	const keep = choice ?? byDefault;
	if (keep === null) {
		const text = dated ? `${who} cleared ${GIVE_UP_WORDS}, kept on the others` : `${who} kept, except ${GIVE_UP_WORDS}`;
		return { text, keep: null, toggle: 'Keep them all' };
	}
	return { text: `${who} ${keep ? 'kept' : 'cleared'}`, keep, toggle: keep ? 'Clear it instead' : 'Keep it instead' };
}
