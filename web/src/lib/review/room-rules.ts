/**
 * What the review room says and offers (redesign W1). Every sentence and every choice of main
 * button is decided here, from data, so it can be tested without a browser. The rules of truth:
 * never say a person did something they did not (M1), never "all look good" unless that is so (M5),
 * one main button by state, names instead of roles.
 */
import { dayText, viaPhrase } from '$lib/project/history';
import { firstName } from '$lib/project/contact';
import type { components } from '$lib/api/schema';
import { uploaderNames } from '$lib/project/versions';
import type { RoundPanelClient, RoundPanelStudio } from './dialogs';
import { draftButtons, qcStatus, type DraftButton, type QcView } from './qc-rules';
import { answersBy } from './share-rules';
import { isStudioComment, isUnsent, type Comment } from './types';

type ApprovalHow = components['schemas']['ApprovalHow'];
type Fps = { num: number; den: number };

export const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** "Riya", "Riya and Dev", "Riya, Dev and Asha". First names. */
export function nameList(names: string[]): string {
	const all = names.map(firstName);
	if (all.length <= 1) return all[0] ?? '';
	return `${all.slice(0, -1).join(', ')} and ${all.at(-1)}`;
}

// ---- The number shown on a comment ----------------------------------------------------------

/**
 * Every comment has a number from the start. A sent one has its own; an unsent one shows the
 * number it gets when all are sent: the next after the highest known, in the order written.
 * Those likely to stay behind (disputed, left out) come last, so sending the rest changes none.
 */
export function shownNumbers(comments: Comment[], known: number[] = [], disputed: ReadonlySet<string> = new Set()): Map<string, number> {
	const out = new Map<string, number>();
	let top = 0;
	for (const n of [...known, ...comments.map((c) => c.number ?? 0)]) top = Math.max(top, n);
	for (const c of comments) if (c.number != null) out.set(c.id, c.number);
	const behind = (c: Comment) => Number(disputed.has(c.id) || (!isStudioComment(c) && !!c.held_back_by_name));
	const unsent = comments
		.filter((c) => c.number == null && isUnsent(c))
		.sort((a, b) => behind(a) - behind(b) || a.created_at.localeCompare(b.created_at) || a.id.localeCompare(b.id));
	for (const c of unsent) out.set(c.id, ++top);
	return out;
}

// ---- The second review ----------------------------------------------------------------------

export type Answer = 'good' | 'not_yet' | 'fine' | null;

/** One thing the client asked for earlier, to check on this version. */
export interface Change {
	id: string;
	number: number | null;
	body: string;
	item: string;
	/** The studio says it is made in this version. */
	made: boolean;
	/** The studio will not make it, and why. */
	declined?: boolean;
	reason?: string | null;
	/** Sent back to the studio already: there is nothing more to answer. */
	back?: boolean;
	answer: Answer;
	/** It was answered, or it was displayed. Never a scroll past (M5). */
	looked: boolean;
}

/** A comment of an earlier version the studio has not made yet, with its words. */
export interface NotMade {
	comment_id: string;
	number?: number | null;
	body: string;
	item: string;
	declined?: boolean;
	reason?: string | null;
}

/** Of the comments of earlier versions, those declined since the client got the version before this one
 *  (`since`): an older refusal was in that version's review. A change asked on that version itself
 *  (`previous`) was always declined after it was shared, whatever the two clocks say. */
export function declinedOf(earlier: Comment[], since: string | null | undefined, previous?: string | null): NotMade[] {
	return earlier
		.filter((c) => !isStudioComment(c) && c.status === 'not_changing' && (!since || c.version_id === previous || Date.parse(c.updated_at) > Date.parse(since)))
		.map((c) => ({ comment_id: c.id, number: c.number, body: c.body, item: c.slot_name, declined: true, reason: c.not_changing_reason }));
}

/** The changes of a version: what it says it fixed, what is still open from before, and what was declined. */
export function changesOf(
	comments: Comment[],
	notMade: NotMade[],
	looked: ReadonlySet<string>,
	fine: ReadonlySet<string>
): Change[] {
	const again = new Set(comments.filter((c) => isUnsent(c) && c.reopens).map((c) => c.reopens!));
	const made: Change[] = [];
	for (const c of comments) {
		// One that was sent back stays in the count: it was asked for, and the list must not shrink.
		const back = c.status === 'reopened' && !isStudioComment(c) && c.addressed_in_client_number != null;
		if (isStudioComment(c) || (c.status !== 'changed' && c.status !== 'confirmed' && !back)) continue;
		const answer: Answer = back || again.has(c.id) ? 'not_yet' : c.pending_verdict || c.status === 'confirmed' ? 'good' : null;
		made.push({
			id: c.id,
			number: c.number ?? null,
			body: c.body,
			item: c.slot_name,
			made: true,
			...(back ? { back } : {}),
			answer,
			looked: answer !== null || looked.has(c.id)
		});
	}
	const open = notMade.map<Change>((c) => ({
		id: c.comment_id,
		number: c.number ?? null,
		body: c.body,
		item: c.item,
		made: false,
		...(c.declined ? { declined: true, reason: c.reason } : {}),
		answer: again.has(c.comment_id) ? 'not_yet' : fine.has(c.comment_id) ? 'fine' : null,
		looked: fine.has(c.comment_id) || looked.has(c.comment_id)
	}));
	return [...made, ...open].sort((a, b) => (a.number ?? 1e9) - (b.number ?? 1e9));
}

/** M5: "Approve", "All 8 look good, approve" (only when literally so), "Approve without 1 change". */
export function approveLabel(changes: Change[]): string {
	if (changes.length === 0 || changes.some((c) => !c.looked)) return 'Approve';
	if (changes.some((c) => c.made && c.answer !== 'good')) return 'Approve';
	const missing = changes.filter((c) => !c.made).length;
	if (missing > 0) return `Approve without ${count(missing, 'change')}`;
	return changes.length === 1 ? 'It looks good, approve' : `All ${changes.length} look good, approve`;
}

/** "What you asked for: 7 of 8 made, 1 not changing". */
export function madeLine(changes: Change[]): string {
	const no = changes.filter((c) => c.declined).length;
	return `What you asked for: ${changes.filter((c) => c.made).length} of ${changes.length} made${no ? `, ${no} not changing` : ''}`;
}

/** Under a change that is not in this version: "Not made yet", "Not changing: <reason>". */
export function notMadeText(c: Pick<Change, 'declined' | 'reason'>): string {
	if (!c.declined) return 'Not made yet';
	return c.reason?.trim() ? `Not changing: ${c.reason.trim()}` : 'Not changing';
}

// ---- The bar --------------------------------------------------------------------------------

export type BarKey =
	| 'send'
	| 'approve'
	| 'ready'
	| 'add'
	| 'email'
	| 'current'
	| 'share'
	| 'give_all'
	| 'choose'
	| 'said'
	| 'record'
	| 'write'
	| 'stop'
	| 'ask'
	| 'withdraw'
	| 'share_without'
	| 'undo'
	| 'upload'
	| 'delivery';

export interface BarButton {
	key: BarKey;
	label: string;
	/** The full name, where the label is short. */
	name?: string;
}

export interface Bar {
	/** Lines of the note, the first one the state itself. */
	note: string[];
	/** Full-size lines standing over the buttons: what a send costs, why approving waits, by when. */
	lead?: string[];
	/** On a phone the fixed foot keeps only this beside the buttons (UX review 11.7): the note, the
	 *  same words a desktop shows (round 6, ui 14), without the lines over the buttons. The rest is
	 *  in the send dialog. */
	short?: string;
	/** The one orange button. */
	main?: BarButton;
	second?: BarButton;
	menu: BarButton[];
}

export interface ClientBarInput {
	panel: RoundPanelClient;
	/** The studio's contact, when the project has one. */
	contact: { name: string; email?: string | null } | null;
	/** Unsent comments ticked when the dialog opens, and how many of them send a change back. */
	ticked: number;
	tickedBack: number;
	/** Comments of this version that are with the studio, and whether the studio wrote some down. */
	withStudio: number;
	recorded: boolean;
	changes: Change[];
	/** Every item was opened. */
	opened: boolean;
	/** Items ticked "Approve this one", not sent yet; `itemsLeft` are neither approved nor ticked. */
	itemTicks: number;
	itemsLeft: number;
	currentNumber: number | null;
	/** "Feedback due Fri 4 Dec", when it waits for the client. */
	due: string;
	today?: string;
}

const quote = (note: string) => (note.trim() ? [`“${note.trim()}”`] : []);

/** M1: how it was approved, in words that are true for this reader. */
export function approvedLines(how: ApprovalHow | null | undefined, on: string, today?: string): string[] {
	if (!how) return [`Approved, ${dayText(on, today)}`];
	if (how.how === 'portal') return [`Approved by ${how.by_you ? 'you' : how.name}, ${dayText(on, today)}`];
	return [
		`Approved ${viaPhrase(how.via)}, ${dayText(how.agreed_on, today)}. Added by ${how.added_by ?? 'the studio'}`,
		...quote(how.note)
	];
}

/** "2 by Dev, 1 by you". */
export function unsentBy(unsent: { name: string; mine: boolean; count: number }[]): string {
	return [...unsent]
		.sort((a, b) => Number(a.mine) - Number(b.mine))
		.map((u) => `${u.count} by ${u.mine ? 'you' : firstName(u.name)}`)
		.join(', ');
}

type Cost = { joins_round?: number | null; round_next: { number: number; limit: number; extra: boolean; step?: string | null } };

/** " on Look" when each review step has its own rounds (0125). */
const onStep = (p: Cost): string => (p.round_next.step ? ` on ${p.round_next.step}` : '');

/**
 * What a send costs, as a plain full-size sentence over the client's Send button (owner ruling 6).
 * From the panel's real numbers: never a price. A round the studio must accept is said so.
 */
export function roundCostSentence(p: Cost, studio = 'the studio'): string {
	if (p.joins_round != null) return `These join round ${p.joins_round}, so no new feedback round is used.`;
	const { number, limit, extra } = p.round_next;
	if (extra) return `This would be an extra feedback round, so ${studio} has to say yes first.`;
	const left = Math.max(0, limit - number);
	const rounds = `${limit} feedback ${limit === 1 ? 'round' : 'rounds'}`;
	return `Sending uses 1 of your ${rounds}${onStep(p)}. ${left === 0 ? 'None left after this.' : `${left} left after this.`}`;
}

/** Said beside a client's bar while comments wait to be sent and approving is blocked. Kept for
 *  the one case it is still true: an extra round waits for the studio (D7). */
export const APPROVE_AFTER_SEND = 'To approve this version, send or delete your comments first';

/** D7 (owner, 16 Dec): the two ways on with draft comments, side by side. */
/** No "(no new round)": it wrapped under the main button, and the line above already says it (round 3, 18). */
export const APPROVE_WITH_NOTES = 'Approve with these notes';
export const APPROVE_WITH_NOTES_LINE = 'Or approve it now: your comments go to the studio as notes, and no feedback round is used.';
/** "Send for changes (uses a round)", or what the send really costs when it is no new round. */
export function sendForChanges(p: Cost): string {
	if (p.joins_round != null) return `Send for changes (joins round ${p.joins_round})`;
	if (p.round_next.extra) return 'Send for changes (extra round)';
	return 'Send for changes (uses a round)';
}

/** What a send costs, in one line. */
export function roundCost(p: Cost, studio = 'the studio'): string {
	if (p.joins_round != null) return `Joins round ${p.joins_round}`;
	if (p.round_next.extra) return `Extra round: ${studio} has to say yes first`;
	return `Uses round ${p.round_next.number} of ${p.round_next.limit}${onStep(p)}`;
}

/** The note as one text, a line each (the phone's foot says what a desktop's does: round 6, ui 14). */
const lines = (...note: string[]) => note.join('\n');

export function clientBar(i: ClientBarInput): Bar {
	const p = i.panel;
	const studio = i.contact ? firstName(i.contact.name) : 'the studio';
	const Studio = i.contact ? studio : 'The studio';
	const email: BarButton | undefined = i.contact?.email ? { key: 'email', label: `Email ${studio}` } : undefined;
	const leads = p.ready.leads;
	const knows = `${nameList(leads)} ${leads.length === 1 ? 'knows' : 'know'} you are done`;

	if (p.approved) {
		const mine = p.approved.how?.how === 'portal' && p.approved.how.by_you;
		return {
			note: approvedLines(p.approved.how, p.approved.on, i.today),
			second: email ? { key: 'email', label: `${mine ? 'By mistake?' : 'Not right?'} ${email.label}` } : undefined,
			menu: []
		};
	}
	if (p.archived) return { note: ['This project is archived: comments can be read, not added.'], menu: [] };
	if (!p.is_current) {
		return {
			note: ['This is an earlier version.'],
			second: i.currentNumber ? { key: 'current', label: `Go to Version ${i.currentNumber}` } : undefined,
			menu: []
		};
	}

	const approve: BarButton | undefined = p.powers.approve ? { key: 'approve', label: approveLabel(i.changes) } : undefined;
	const tell: BarButton | undefined =
		p.ready.may_tell && !p.ready.done ? { key: 'ready', label: `I'm done, tell ${nameList(leads)}` } : undefined;

	// No further round while the extra one waits (CLIENT-8).
	if (p.extra_pending) {
		return { note: ['Sent to the studio.', `${Studio} has to say yes to the extra round first.`], second: approve, menu: [] };
	}

	if (p.drafts.length > 0) {
		const others = p.unsent.filter((u) => !u.mine);
		const who = [unsentBy(p.unsent)];
		const done = others.filter((u) => u.done).map((u) => u.name);
		const writing = others.filter((u) => !u.done).map((u) => u.name);
		if (p.powers.approve && done.length) who.push(`${nameList(done)} ${done.length === 1 ? 'is' : 'are'} done`);
		if (p.powers.approve && writing.length) who.push(`${nameList(writing)} ${writing.length === 1 ? 'is' : 'are'} still writing`);
		const first = who.join('. ');
		// UX review 12.2: someone who may not approve sends only their own comments.
		const own = p.unsent.filter((u) => u.mine).reduce((a, u) => a + u.count, 0);
		if (!p.powers.send || (!p.powers.approve && own === 0)) {
			const line = p.ready.done
				? knows
				: leads.length
					? `${nameList(leads)} can send`
					: `No one on your side can send yet. Ask ${studio}.`;
			return { note: [first, line], main: tell, second: leads.length ? undefined : email, menu: [] };
		}
		const n = p.powers.approve ? i.ticked || p.drafts.length : own;
		const send: BarButton = {
			key: 'send',
			label: i.tickedBack === n ? `Send ${count(n, 'change')} back` : `Send ${count(n, 'comment')}`
		};
		if (!p.powers.approve && p.round_next.extra && !p.powers.request_extra) {
			// UX review 12.2: the included rounds are used up and only those who may ask for an extra
			// round can send now (the server refuses the rest): said before, never after a press.
			const asker = leads.length ? nameList(leads) : 'Your client lead';
			return { note: [first, `The included rounds are used up. ${asker} can ask ${studio} for an extra round.`], main: tell, menu: [] };
		}
		if (!p.powers.approve) {
			// What the send costs and by when stand over the buttons, full size.
			const lead = [roundCostSentence(p, studio), ...(i.due ? [i.due] : [])];
			const mine: BarButton = { ...send, label: `Send my ${count(n, 'comment')}`, name: `Send my ${count(n, 'comment')} to the studio` };
			const rest = leads.length ? `${nameList(leads)} ${leads.length === 1 ? 'sends' : 'send'} the rest` : 'Your client lead sends the rest';
			// They handed over to the lead: sending stays possible, never the loud thing (S9).
			if (p.ready.done && leads.length) return { note: [first, knows], lead, short: lines(first, knows), second: mine, menu: [] };
			// A reviewer's own thing is "I'm done"; sending their own is beside it.
			const yours = `You can send yours. ${rest}.`;
			return { note: [first, yours], lead, short: lines(first, yours), main: tell, second: mine, menu: [] };
		}
		// D7: Approve is always there. "Send for changes" says what it costs; beside it, approving
		// with the comments as notes uses no round. An extra round that waits holds both back.
		const changes: BarButton = { ...send, label: sendForChanges(p), name: `${send.label}: ${sendForChanges(p).toLowerCase()}` };
		const notes: BarButton | undefined = approve ? { key: 'approve', label: APPROVE_WITH_NOTES } : undefined;
		const lead = [roundCostSentence(p, studio), ...(notes ? [APPROVE_WITH_NOTES_LINE] : []), ...(i.due ? [i.due] : [])];
		const short = lines(first);
		// S3: not the loudest thing while only a colleague wrote and not everything was opened.
		const loud = i.ticked > 0 && (p.unsent.some((u) => u.mine) || i.opened);
		return loud
			? { note: [first], lead, short, main: changes, second: notes, menu: [] }
			: { note: [first], lead, short, second: changes, menu: notes ? [notes] : [] };
	}

	if (i.itemTicks > 0 && i.itemsLeft > 0 && p.powers.send) {
		return {
			note: [`${count(i.itemTicks, 'item')} ticked to approve`, i.due].filter(Boolean),
			main: { key: 'send', label: `Approve ${i.itemTicks} of ${i.itemTicks + i.itemsLeft}` },
			menu: approve ? [{ key: 'approve', label: 'Approve the whole version' }] : []
		};
	}

	// The checks alone can go to the studio too (that is not a round).
	const checks: BarButton | undefined =
		p.powers.send && p.verdicts.length > 0 ? { key: 'send', label: `Send ${count(p.verdicts.length, 'check')}` } : undefined;

	// What was sent is said first, also with changes still unanswered beside it.
	if (i.withStudio > 0) {
		return {
			note: [
				i.recorded ? `${count(i.withStudio, 'comment')} with the studio.` : `Sent to the studio, ${count(i.withStudio, 'comment')}.`,
				i.contact ? `${studio}'s team is on it.` : 'The studio is on it.'
			],
			second: p.powers.comment ? { key: 'add', label: 'Add something?' } : undefined,
			menu: [...(checks ? [checks] : []), ...(approve ? [{ key: 'approve' as const, label: 'Approve this version' }] : [])]
		};
	}

	if (i.changes.length > 0) {
		const seen = i.changes.filter((c) => c.looked).length;
		const no = i.changes.filter((c) => c.declined).length;
		const yet = i.changes.filter((c) => !c.made).length - no;
		const missing = [yet && `${count(yet, 'change')} not made yet`, no && `${yet ? no : count(no, 'change')} not being made`].filter(Boolean).join(', ');
		const all = seen === i.changes.length;
		const note = [
			all ? 'You looked at every change' : `${seen} of ${i.changes.length} looked at`,
			missing || i.due
		].filter(Boolean);
		if (!approve && p.ready.done && leads.length) note.push(knows);
		if (!approve) return { note, main: tell, second: checks, menu: [] };
		const menu = checks ? [checks] : [];
		// 5a: the approval is the main button only once every change was looked at.
		return all ? { note, main: approve, menu } : { note, second: approve, menu };
	}

	const invite = p.powers.comment ? 'Want changes? Tap the picture.' : '';
	if (!approve) {
		const line = p.ready.done
			? knows
			: leads.length
				? `${nameList(leads)} can approve`
				: `No one on your side can approve yet. Ask ${studio}.`;
		return { note: [invite, line].filter(Boolean), main: tell, second: leads.length ? undefined : email, menu: [] };
	}
	if (!i.opened) return { note: ['You have not opened every item yet', i.due].filter(Boolean), second: approve, menu: [] };
	return { note: [invite, i.due].filter(Boolean), main: approve, menu: [] };
}

// ---- The studio's bar -----------------------------------------------------------------------

export interface StudioBarInput {
	panel: RoundPanelStudio;
	final: boolean;
	shared: boolean;
	currentNumber: number | null;
	company: string;
	/** Who made this version ("Studio" when the reader may not know), and the day. */
	madeBy: string;
	madeOn: string;
	mayShare: boolean;
	/** Why it cannot be shared now ("2 files are still being prepared"). */
	shareBlocked: string;
	/** Who still sends a file to this draft. */
	uploading: string[];
	/** QC and who shares, once the project's settings are known; without it the bar offers Share as before. */
	qcFacts?: {
		qc: QcView | null;
		required: boolean;
		shareBy: 'artist' | 'lead';
		role: 'artist' | 'lead';
		/** The share waits for its time ("waiting") or went ("sent"): from the version's own fields. */
		shared?: 'no' | 'waiting' | 'sent';
		/** The caller may share this version (`may_share`); `mayUndo`: they pressed it or hold `version.share`. */
		mayShare?: boolean;
		mayUndo?: boolean;
		/** The caller may send it for QC and withdraw that (`may_ask_qc`). */
		mayAsk?: boolean;
		/** The caller asked for the check that is open. */
		askedByMe?: boolean;
		/** The client had it once (taken back). */
		everShared?: boolean;
		/** The milestone is internal: never shared. */
		internal?: boolean;
		/** When the share that waits goes out (the server's `due_at`), and its countdown line. */
		waitDue?: string;
		waitText?: string;
		/** The caller pressed Share. */
		waitMine?: boolean;
	};
	fixed: { made: number; total: number } | null;
	mayAssign: boolean;
	mayUpload: boolean;
	/** The client's sent comments still to make. */
	open: number;
	unassigned: number;
	disputed: number;
	done: number;
	mine: number;
	mineDone: number;
	/** The one person the milestone is with. */
	person: string | null;
	givenOn: string;
	due: string;
	/** The day the client answers by, while it has not passed. */
	dueOn?: string;
	today?: string;
}

/** The button that writes down what a client said outside the portal (a call, an email, a message). */
export const SAID_LABEL = 'Record the client\'s answer…';

export function studioBar(i: StudioBarInput): Bar {
	const p = i.panel;
	const said: BarButton | undefined = p.may_record ? { key: 'said', label: SAID_LABEL } : undefined;
	// The picture takes a comment too, with "The client said this" chosen already.
	const write: BarButton | undefined = p.may_record ? { key: 'write', label: 'Note their words on the picture' } : undefined;
	const menu = write ? [write] : [];
	/** Beside a wide main button the record button stands in "..." (a phone's bar holds two). */
	const withSaid = [...(said ? [said] : []), ...menu];
	if (i.final) return { note: ['Final files'], second: { key: 'delivery', label: 'Open final delivery' }, menu: [] };
	if (p.approved) {
		const b = p.approved.on_behalf;
		const note = b
			? [`Approved ${viaPhrase(b.via)}, ${dayText(b.agreed_on, i.today)}. Added by ${b.recorded_by.name}`, ...quote(b.note)]
			: [`Approved by the client, ${dayText(p.approved.on, i.today)}`];
		return { note, menu: [] };
	}
	if (p.archived) return { note: ['This project is archived: comments can be read, not added.'], menu: [] };
	if (!i.shared && i.qcFacts) {
		const f = i.qcFacts;
		const d = draftButtons({
			qc: f.qc?.state ?? null,
			qcRequired: f.required,
			shareBy: f.shareBy,
			role: f.role,
			mayUpload: i.mayUpload,
			shared: f.shared ?? 'no',
			mayShare: f.mayShare,
			mayUndo: f.mayUndo,
			mayAsk: f.mayAsk,
			askedByMe: f.askedByMe,
			everShared: f.everShared,
			internal: f.internal
		});
		const note = [`From ${i.madeBy}, ${i.madeOn}`, qcStatus(f.qc).text];
		if (i.shareBlocked) note.push(i.shareBlocked);
		else if (f.shared === 'waiting' && f.waitText) note.push(f.waitText);
		else if (d.note) note.push(d.note);
		const asBar = (b: DraftButton): BarButton => ({ key: b.key, label: b.label });
		// A share the files block is not offered; asking a colleague to check is.
		const offered = (b: DraftButton) => !i.shareBlocked || (b.key !== 'share' && b.key !== 'share_without');
		const asked = [...(d.main ? [d.main] : []), ...d.others].filter(offered).map(asBar);
		const main = d.main && offered(d.main) ? asBar(d.main) : undefined;
		const rest = asked.filter((b) => b.key !== main?.key);
		const files: BarButton[] = i.mayUpload && f.shared !== 'waiting' && !rest.some((b) => b.key === 'upload') && main?.key !== 'upload' ? [{ key: 'upload', label: 'Add files' }] : [];
		const stop: BarButton[] = i.mayShare && i.uploading.length > 0 ? [{ key: 'stop', label: `Stop waiting for ${uploaderNames(i.uploading)}` }] : [];
		const [second, ...more] = [...rest, ...files];
		return { note, main, second, menu: [...more, ...stop] };
	}
	if (!i.shared) {
		const note = [`From ${i.madeBy}, ${i.madeOn}`];
		if (i.shareBlocked) note.push(i.shareBlocked);
		else if (i.fixed && i.fixed.total > 0) note.push(`${i.fixed.made} of ${count(i.fixed.total, 'comment')} fixed`);
		return {
			note,
			main: i.mayShare && !i.shareBlocked ? { key: 'share', label: 'Share with client' } : undefined,
			second: i.mayUpload ? { key: 'upload', label: 'Add files' } : undefined,
			menu: i.mayShare && i.uploading.length > 0 ? [{ key: 'stop', label: `Stop waiting for ${uploaderNames(i.uploading)}` }] : []
		};
	}
	if (!p.is_current) {
		return {
			note: ['This is an earlier version.'],
			second: i.currentNumber ? { key: 'current', label: `Go to Version ${i.currentNumber}` } : undefined,
			menu: []
		};
	}
	if (p.may_record && p.logged.length > 0) {
		return {
			note: [`${count(p.logged.length, 'comment')} from the client, not recorded yet`],
			main: { key: 'record', label: `Record ${count(p.logged.length, 'comment')}` },
			menu: withSaid
		};
	}
	if (p.extra_pending) return { note: ['The client asked for an extra round.', 'Work waits for an answer.'], second: said, menu };
	if (i.unassigned > 0 && i.mayAssign) {
		const give = i.unassigned - i.disputed;
		const note = [`${count(i.unassigned, 'comment')} to assign`];
		if (i.disputed) note.push(`${i.disputed} disputed, ask the client first`);
		const what = i.disputed ? String(give) : 'all';
		const giveLabel = (n: number, to: string) => `Assign ${what === 'all' && n > 1 ? `all ${n}` : n} ${to ? `to ${to}` : n === 1 ? 'comment…' : 'comments…'}`;
		const main: BarButton | undefined =
			give <= 0
				? undefined
				: i.unassigned < 10
					? { key: 'give_all', label: giveLabel(what === 'all' ? i.unassigned : give, i.person ? firstName(i.person) : '') }
					: { key: 'choose', label: 'Choose who gets them' };
		// UX 3.4: beside the long "Assign all N comments…" the record button would run off a 1366
		// screen: it stands in "..." then.
		return main ? { note, main, menu: withSaid } : { note, second: said, menu };
	}
	if (i.mine > 0 && i.mayUpload) {
		return { note: [`${i.mineDone} of ${i.mine} done`], main: { key: 'upload', label: 'Upload' }, menu: withSaid };
	}
	if (i.open > 0) {
		const all = i.done === i.open;
		return {
			note: [all ? 'Every comment is done' : `${i.done} of ${count(i.open, 'comment')} done`],
			main: all && i.mayUpload ? { key: 'upload', label: 'New version' } : undefined,
			second: said,
			menu
		};
	}
	const note = [`With ${i.company}${i.givenOn ? ` since ${i.givenOn}` : ''}`];
	if (p.nobody_can_send || p.nobody_can_approve) {
		note.push(`No one at ${i.company} can ${p.nobody_can_send ? 'send feedback' : 'approve'} here`);
		if (i.dueOn) note.push(answersBy(i.company, ''));
	} else if (i.dueOn) note.push(answersBy(i.company, i.dueOn));
	else if (i.due) note.push(i.due);
	return { note, second: said, menu };
}

/**
 * The one line at the top of the studio's comment list: which round the client's comments came in,
 * and how far they are ("Round 1 of 3. 3 comments: 1 assigned, 0 fixed."). Nothing before the
 * client has sent a round, and nothing once the version is approved (the bar says that).
 */
export function studioStateLine(i: {
	panel: Pick<RoundPanelStudio, 'state' | 'round_next' | 'approved' | 'client_started'> | null;
	comments: Comment[];
}): string {
	const p = i.panel;
	if (!p || p.approved) return '';
	const open = i.comments
		.filter(isStudioComment)
		.filter((c) => c.side === 'client' && ['open', 'in_progress', 'reopened', 'addressed', 'verified'].includes(c.status));
	if (open.length === 0) return '';
	const sent = p.round_next.extra ? 0 : p.round_next.number - 1;
	const round = sent >= 1 ? `Round ${sent} of ${p.round_next.limit}. ` : '';
	const assigned = open.filter((c) => !!c.assignee).length;
	const fixed = open.filter((c) => c.status === 'addressed' || c.status === 'verified' || c.done).length;
	return `${round}${count(open.length, 'comment')}: ${assigned} assigned, ${fixed} fixed.`;
}

// ---- Small ones -----------------------------------------------------------------------------

/** "0:06" for a frame: what people read instead of a timecode. The frame itself stays exact. */
export function atTime(frame: number, fps: Fps | null | undefined): string {
	if (!fps?.num) return '';
	const s = Math.floor((frame * fps.den) / fps.num + 1e-6);
	return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

export interface WhereInput {
	slot_name: string;
	whole_version?: boolean;
	anchor: { kind: string; frame?: number | null; range?: number[] | null; fps?: Fps | null };
}

/** Where a comment points, under its words: "Hero film, at 0:06", "Bottle, on the model". */
export function whereText(c: WhereInput, fps?: Fps | null): string {
	if (c.whole_version) return 'Whole version';
	const a = c.anchor;
	const f = a.fps ?? fps;
	const parts = [c.slot_name];
	if (a.range?.length === 2 && f) parts.push(`${atTime(a.range[0], f)} to ${atTime(a.range[1], f)}`);
	else if (a.frame != null && f) parts.push(`at ${atTime(a.frame, f)}`);
	if (a.kind === 'pin') parts.push('on the model');
	else if (a.kind === 'whole' && a.frame == null) parts.push('whole picture');
	return parts.join(', ');
}

/** Which unsent comments start ticked (M3, M4): one's own and those of people who are done, never a disputed one. */
export function startTicked(
	unsent: { mine: boolean; done: boolean; drafts: string[] }[],
	disputed: ReadonlySet<string>
): string[] {
	return unsent.filter((u) => u.mine || u.done).flatMap((u) => u.drafts.filter((id) => u.mine || !disputed.has(id)));
}

/**
 * The line over a client's comments: how to make one, and once there are some how to add another.
 * Never for the studio's side, never for someone who may not comment. `press` is the device's word
 * ("Tap" on a touch screen, "Click" with a mouse); with no picture (no preview yet) only a general
 * comment can be written, so the line says that (UI audit 23 Dec, 37).
 */
export function commentHint(
	side: 'client' | 'studio',
	mayComment: boolean,
	comments: number,
	approved?: { contact?: string | null } | null,
	press: 'Tap' | 'Click' = 'Tap',
	picture = true
): string {
	// UX review 11.8: an approved version takes no comments here: say who to write to instead.
	if (side === 'client' && approved) return `Approved. Want a change? Write to ${approved.contact ? firstName(approved.contact) : 'the studio'}.`;
	if (side !== 'client' || !mayComment) return '';
	// Round 4 (7.7): with comments there and no picture, the "Add a general comment" button says it all.
	if (!picture) return comments > 0 ? '' : 'Write a general comment with the changes you want.';
	// With comments there, a short line stays: a person who wants a third must know the picture is pressable.
	if (comments > 0) return `${press} the picture to add another comment.`;
	return `${press} the picture where you want a change, or write a general comment.`;
}

/**
 * A comment card's heading (round 4, 7.7). A comment keeps its number for good, so a list of one can
 * hold "4": the heading says it is the comment's name, not a count. A team note has no number.
 */
export function cardHeading(number: number | null, who: string): string {
	return number != null ? `Comment ${number} · ${who}` : who;
}

/** "Added by …" under a comment the studio logged, unless it only repeats the author (round 4, 7.7). */
export function addedByLine(author: string, loggedBy: string | null | undefined): string {
	return loggedBy && loggedBy !== author ? `Added by ${loggedBy}` : '';
}

/**
 * Whether the checker's comment box shows (round 4, 7.5). On a phone it waits behind one "Add comment"
 * button (the same label that saves it once open: round 6, ui 12), so the draft being checked keeps the screen; words already typed always show. Once the request
 * is no longer open, only words typed before show ("What you wrote").
 */
export function qcBoxShown(o: { phone: boolean; open: boolean; writing: boolean; text: string }): boolean {
	const typed = o.text.trim() !== '';
	if (!o.open) return typed;
	return !o.phone || o.writing || typed;
}
