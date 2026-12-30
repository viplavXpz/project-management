/**
 * The words of the client's pages: home, project, files, people. Names, not roles ("Riya is
 * confirming the dates"), and never a lateness count for something the client still has to do.
 * What waits, who can act and the dates come from the server; nothing here decides them.
 */
import { firstName } from '$lib/project/contact';
import { IST_DEADLINE, istToday, rowDay } from '$lib/format';
import type { ClientHome, ClientProgress, NeedItem } from '$lib/home/types';
import { dayText, viaPhrase } from '$lib/project/history';
import type { ClientProject, DateChange, OnBehalfClient } from '$lib/project/types';
import type { StatusKind } from '$lib/ui/icons';
import type { components } from '$lib/api/schema';
import type { Urgency } from '$lib/urgency';
import { stepCounts, type RoundCounts } from '$lib/review/round-lines';

type S = components['schemas'];
export type Timeline = ClientProgress['timeline'][number];
export type ApprovalHow = S['ApprovalHow'];
type Contact = ClientProgress['contact'];

/** "Riya", "Riya or Kim", "Riya, Kim or Asha", by first name. */
export function orNames(names: readonly string[]): string {
	const n = names.map(firstName);
	return n.length < 2 ? (n[0] ?? '') : `${n.slice(0, -1).join(', ')} or ${n[n.length - 1]}`;
}

/** Who to ask, by name when the project has a contact. */
export const askWhom = (contact: Contact): string => (contact ? firstName(contact.name) : 'the studio');

/** "by Thu 3 Dec", or "was due Tue 1 Dec" once the day has passed (never "late"). */
export function byDay(due: string | null | undefined, today: string): string {
	if (!due) return '';
	return due < today ? `was due ${rowDay(due, today)}` : `by ${rowDay(due, today)}`;
}

/** "Hero film, Version 2". */
export function versionName(n: { milestone_name?: string | null; client_number?: number | null }): string {
	return n.client_number ? `${n.milestone_name}, Version ${n.client_number}` : (n.milestone_name ?? 'the new version');
}

/**
 * What to do with a version, without doubling "review" (UX review 11.5): "Review Hero film,
 * Version 2", but "Layout review, Version 1 is ready for you".
 */
export function reviewTitle(n: { milestone_name?: string | null; client_number?: number | null }): string {
	return /\breview$/i.test((n.milestone_name ?? '').trim()) ? `${versionName(n)} is ready for you` : `Review ${versionName(n)}`;
}

/** What a date change asks, as a question. */
export function changeQuestion(c: { change_kind?: string | null; milestone_name?: string | null; to?: string | null }, today: string): string {
	const name = c.milestone_name ?? '';
	if (c.change_kind === 'remove') return `take ${name} off the plan?`;
	if (c.change_kind === 'make_internal') return `make ${name} a studio step, without a date agreed with you?`;
	return c.to ? `move ${name} to ${rowDay(c.to, today)}?` : `move ${name}?`;
}

/** The two answers of a date change: equal weight, each saying its result. */
export function changeAnswers(c: Pick<DateChange, 'kind' | 'from_date'>, today: string): { yes: string; no: string } {
	if (c.kind === 'remove') return { yes: 'Yes, take it off', no: `No, keep ${rowDay(c.from_date, today)}` };
	if (c.kind === 'make_internal') return { yes: 'Yes, change it', no: `No, keep ${rowDay(c.from_date, today)}` };
	return { yes: 'Yes, move it', no: `No, keep ${rowDay(c.from_date, today)}` };
}

/** The project page's sentence for the first thing to do. */
export function turnSentence(n: NeedItem, today: string): string {
	switch (n.kind) {
		case 'confirm_plan': {
			// The bar says when; without one the day stays in the sentence.
			const by = n.urgency ? '' : byDay(n.due_on, today);
			const what = n.plan_update ? 'confirm the changed dates' : 'confirm the dates';
			return `Your turn: ${what}${by ? (by.startsWith('by') ? ` ${by}` : `, ${by}`) : ''}`;
		}
		case 'decide_date_change':
			return `Your turn: ${changeQuestion(n, today)}`;
		default: {
			const t = reviewTitle(n);
			return `Your turn: ${t.startsWith('Review ') ? `review ${versionName(n)}` : t}`;
		}
	}
}

/** The answer's date and time, kept beside the bar (`DayBar`) and in the room. */
export function answerDay(due: string | null | undefined, today: string): string {
	if (!due) return '';
	return `Your answer ${due < today ? 'was due' : 'by'} ${rowDay(due, today)}, ${IST_DEADLINE}`;
}

/** Beside what waits while the project is on hold (0126): it stays, and nothing is due. */
export const NO_RUSH = 'No rush while the project is on hold';

/** The line under a review without a bar: by when it is answered. With one the bar carries it. */
export function reviewDue(n: NeedItem, today: string): string {
	if (n.on_hold) return NO_RUSH;
	return n.urgency ? '' : answerDay(n.due_on, today);
}

/** "2 comments not sent yet" (people who can send). */
export function unsentLine(n: NeedItem): string {
	const d = n.drafts ?? 0;
	return d > 0 ? `${d} ${d === 1 ? 'comment' : 'comments'} not sent yet` : '';
}

const FINISHES: Record<NeedItem['kind'], string> = {
	confirm_plan: 'confirm the dates',
	decide_date_change: 'answer this',
	review: 'send or approve'
};

/** Said beside something the person sees but cannot finish. */
export function cannotFinish(n: NeedItem, contact: Contact): string {
	if (n.can_finish) return '';
	const who = n.waits_for ?? [];
	if (who.length === 0) return `No one on your side can ${FINISHES[n.kind]} here. Ask ${askWhom(contact)}.`;
	return n.kind === 'review'
		? `${orNames(who)} sends your comments and approves.`
		: `Only ${orNames(who)} can ${FINISHES[n.kind]}.`;
}

/** "Riya is confirming the dates": what a colleague is doing, for someone who cannot. */
export function waitingLine(n: NeedItem, today: string, contact: Contact): string {
	const who = n.waits_for ?? [];
	if (who.length === 0) return cannotFinish(n, contact);
	const name = orNames(who);
	switch (n.kind) {
		case 'confirm_plan':
			return `${name} is confirming the dates`;
		case 'decide_date_change':
			return n.change_kind === 'move' && n.to
				? `${name} is answering about ${rowDay(n.to, today)} for ${n.milestone_name}`
				: `${name} is answering about ${n.milestone_name}`;
		default:
			return `${name} is reviewing ${versionName(n)}`;
	}
}

// ---- Home ------------------------------------------------------------------------------------

/** One row of "things for you". */
export interface Thing {
	key: string;
	title: string;
	/** Project and date. */
	detail: string;
	/** The project's name, and the day alone ("by Mon 14 Dec"; empty when the bar carries it): the home groups by project. */
	project: string;
	by: string;
	href: string;
	button: string;
	/** The button's full name. */
	name: string;
	/** The bar of the day it is due (`DayBar`), when there is a due day. */
	urgency?: Urgency;
	/** Under the bar: "Your answer by Mon 7 Dec, 18:00 IST". */
	due?: string;
	/** Final files: the day they were released (the row goes once this device started them all). */
	files?: string;
}

/** The home's list: one row per thing, a date question folded into the plan it waits for. */
export function things(home: ClientHome, projects: readonly { id: string; name: string }[]): Thing[] {
	const today = home.today;
	const out: Thing[] = [];
	for (const n of home.needs_you) {
		if (!n.can_act || !n.can_open) continue;
		// With a bar the answer's date and time stand under it; without one the day stays in the line.
		const by = n.on_hold ? 'no rush while it is on hold' : n.urgency ? '' : byDay(n.due_on, today);
		const detail = by ? `${n.project_name}, ${by}` : n.project_name;
		const due = n.urgency ? answerDay(n.due_on, today) : '';
		if (n.kind === 'confirm_plan') {
			const more = home.needs_you.filter((c) => c.project_id === n.project_id && c.blocked_by_plan && c.can_act);
			const title =
				more.length === 1
					? `Answer a date change for ${more[0].milestone_name}, and confirm the dates`
					: more.length > 1
						? `Answer ${more.length} date changes, and confirm the dates`
						: 'Confirm the dates';
			out.push({ key: n.key, title, detail, project: n.project_name, by, href: n.href, button: 'Open', name: `Open ${n.project_name}: ${title}`, urgency: n.urgency ?? undefined, due });
		} else if (n.kind === 'decide_date_change') {
			const plan = home.needs_you.some((p) => p.project_id === n.project_id && p.kind === 'confirm_plan' && p.can_act);
			if (n.blocked_by_plan && plan) continue;
			const q = changeQuestion(n, today);
			const title = q[0].toUpperCase() + q.slice(1);
			out.push({ key: n.key, title, detail, project: n.project_name, by, href: n.href, button: 'Answer', name: `Answer ${n.project_name}: ${title}`, urgency: n.urgency ?? undefined, due });
		} else {
			const title = reviewTitle(n);
			out.push({ key: n.key, title, detail, project: n.project_name, by, href: n.href, button: 'Review', name: `Review ${n.project_name}: ${versionName(n)}`, urgency: n.urgency ?? undefined, due });
		}
	}
	for (const v of home.projects) {
		if (!v.files_ready_on) continue;
		const name = projects.find((p) => p.id === v.project_id)?.name;
		if (!name) continue;
		out.push({
			key: `files:${v.project_id}:${v.files_ready_on}`,
			title: 'Your final files are ready',
			detail: name,
			project: name,
			by: '',
			href: `/projects/${v.project_id}`,
			button: 'Open',
			name: `Open ${name}: Your final files are ready`,
			files: v.files_ready_on
		});
	}
	return out;
}

/** "3 things for you". */
export function thingsHeading(n: number): string {
	return n === 0 ? 'Nothing for you right now' : n === 1 ? '1 thing for you' : `${n} things for you`;
}

/** A project's state on the home, in one word and shape. */
export function projectStatus(
	p: ClientProject,
	needs: readonly NeedItem[],
	filesReady: boolean
): { kind: StatusKind; text: string } {
	// UX review 11.2: amber and in plain words, never a bare red "Late" (the server only sends
	// lateness with the studio's reason).
	if (p.late) return { kind: 'at_risk', text: 'Running late' };
	const mine = needs.filter((n) => n.project_id === p.id);
	if (mine.some((n) => n.can_act)) return { kind: 'with_client', text: 'Waiting for you' };
	const who = mine.find((n) => n.waits_for?.length)?.waits_for;
	if (who) return { kind: 'in_progress', text: `With ${orNames(who)}` };
	if (filesReady || p.stage === 'delivered') return { kind: 'done', text: 'Delivered' };
	if (p.stage === 'setting_up') return { kind: 'not_started', text: 'Being planned' };
	return { kind: 'in_progress', text: 'With the studio' };
}

/** "We deliver Tue 22 Dec": the project's one delivery fact. It stays the subtitle when a step runs late (the late line says that, under it). */
export function deliveryLine(p: ClientProject, releasedOn: string | null | undefined, today: string): string {
	if (releasedOn) return `Delivered ${rowDay(releasedOn, today)}`;
	return p.delivery_date ? `We deliver ${rowDay(p.delivery_date, today)}` : 'Delivery date to be agreed';
}

// ---- Project ---------------------------------------------------------------------------------

/**
 * "Look review is running late: it was agreed for Tue 8 Dec. <the studio's reason> We now
 * expect it by Thu 10 Dec. Delivery is still planned for Wed 23 Dec." (UX review 11.2). `delivery`: the project's delivery date; it is
 * said only when it is another day, still ahead.
 */
export function lateLine(late: NonNullable<ClientProject['late']>, today: string, delivery?: string | null): string {
	const fact = `${late.milestone_name} is running late: it was agreed for ${rowDay(late.agreed_date, today)}.`;
	const why = late.reason ? ` ${sentenceEnd(late.reason)}` : '';
	// The studio's new date, when it gave one with the reason (and it is not past).
	const expected = late.expected_on && late.expected_on >= today ? ` We now expect it by ${rowDay(late.expected_on, today)}.` : '';
	const still =
		delivery && delivery >= today && delivery !== late.agreed_date ? ` Delivery is still planned for ${rowDay(delivery, today)}.` : '';
	return `${fact}${why}${expected}${still}`;
}

/** A sentence that ends with a stop. */
const sentenceEnd = (t: string): string => (/[.!?…”"]$/.test(t.trim()) ? t.trim() : `${t.trim()}.`);

/** "Next from us: Extra review, Tue 22 Dec". */
export function nextLine(n: NonNullable<ClientProgress['next_from_us']>, today: string): string {
	const when = !n.due_on
		? 'date to be agreed'
		: n.due_on < today
			? `was planned for ${rowDay(n.due_on, today)}`
			: rowDay(n.due_on, today);
	return `Next from us: ${n.milestone_name}, ${when}`;
}

/**
 * The one state of a step (UX review 11.3), in client words: what waits on whom first (with you,
 * an extra round, approved, done), else how firm its date is ("Confirmed", "Proposed", "Waiting
 * for your yes"). `need`: the review that waits on it; `asked`: the studio asks to change its
 * date.
 */
export function stepStatus(
	row: Timeline,
	o: { late: boolean; need?: NeedItem; asks?: string; delivered?: boolean; asked?: boolean }
): { kind: StatusKind; text: string } {
	if (o.late) return { kind: 'at_risk', text: 'Running late' };
	switch (row.state) {
		case 'with_you':
			if (o.need && !o.need.can_act) {
				const who = o.need.waits_for ?? [];
				return { kind: 'with_client', text: who.length ? `With ${orNames(who)}` : 'With your team' };
			}
			return { kind: 'with_client', text: 'With you' };
		case 'approved':
			return { kind: 'done', text: 'Approved' };
		case 'done':
			return { kind: 'done', text: row.kind === 'delivery' && o.delivered ? 'Delivered' : 'Done' };
	}
	if (row.state === 'with_studio' && row.version?.state === 'extra_pending')
		return { kind: 'in_progress', text: `Waiting for ${o.asks ?? 'the studio'}'s answer` };
	// The shape says whether work has started; the words say how firm the date is.
	const kind: StatusKind = row.state === 'not_started' ? 'not_started' : 'in_progress';
	if (!row.due_on) return { kind, text: row.state === 'not_started' ? 'Not started' : 'With the studio' };
	if (o.asked) return { kind: 'with_client', text: 'Waiting for your yes' };
	return { kind, text: row.agreed ? 'Confirmed' : 'Proposed' };
}

/**
 * How a recorded answer reads to the client, the same everywhere: "Approved on a call, 2 Dec.
 * Added by Lena" (the studio when it was somebody else there). Never as the client's own act.
 */
export function recordedLine(
	verb: string,
	o: Pick<OnBehalfClient, 'via' | 'agreed_on'> & { added_by?: string | null },
	today: string = istToday()
): string {
	const day = rowDay(o.agreed_on, today);
	return `${verb} ${viaPhrase(o.via)}, ${day}. Added by ${o.added_by ? firstName(o.added_by) : 'the studio'}`;
}

/** How a version was approved. */
export function approvalLine(how: ApprovalHow, approvedOn: string | null | undefined, today: string): string {
	if (how.how === 'recorded') return recordedLine('Approved', how, today);
	const day = approvedOn ? `, ${rowDay(approvedOn, today)}` : '';
	return how.by_you ? `Approved by you${day}` : `Approved by ${how.name || 'your team'}${day}`;
}

/** No rounds are included on the steps: the studio answers each send. */
const EVERY_SEND_ASKS = 'The studio says yes to each round of changes you send';

/** "1 of 3 rounds used", with the extra ones apart; one that waits (`asked`: who answers) is named.
 *  On each review step (0125): "You get 2 feedback rounds on each review step. Look: 1 of 2 used". */
export function roundsLine(p: RoundCounts, asked = '', names: Record<string, string> = {}): string {
	if (p.round_mode === 'milestone') {
		if (p.round_limit === 0) return `${EVERY_SEND_ASKS}${asked ? `. ${extraAsked(asked)}` : ''}`;
		const each = `You get ${p.round_limit} feedback ${p.round_limit === 1 ? 'round' : 'rounds'} on each review step`;
		const steps = stepCounts(p, names).map((s) => `${s.name}: ${s.used} of ${p.round_limit} used${s.extra > 0 ? `, and ${s.extra} extra` : ''}`);
		return `${each}${steps.length ? `. ${steps.join('; ')}` : ''}${asked ? `. ${extraAsked(asked)}` : ''}`;
	}
	// A round that waits for a yes is counted by the server: it is none of the agreed ones (S5).
	const used = Math.min(p.round_limit, Math.max(0, p.rounds_used - p.extra_rounds));
	const extra = p.extra_rounds > 0 ? `, and ${p.extra_rounds} extra` : '';
	return `${used} of ${p.round_limit} feedback ${p.round_limit === 1 ? 'round' : 'rounds'} used${extra}${asked ? `. ${extraAsked(asked)}` : ''}`;
}

/** "Feedback rounds: 1 of 3 used", for the line beside the Review button. Before the first one it
 *  says what a round is (UX review 11.5). */
export function roundsNear(p: RoundCounts, step?: { id: string; name: string } | null): string {
	if (p.round_mode === 'milestone') {
		if (p.round_limit === 0) return EVERY_SEND_ASKS;
		const s = step ? stepCounts(p, { [step.id]: step.name })[0] : undefined;
		const n = `${p.round_limit} feedback ${p.round_limit === 1 ? 'round' : 'rounds'}`;
		if (!step) return `You get ${n} on each review step: each time you send changes uses one.`;
		if (!s || (s.used === 0 && s.extra === 0)) return `You get ${n} on ${step.name}: each time you send changes uses one. None used yet.`;
		return `Feedback rounds on ${step.name}: ${s.used} of ${p.round_limit} used${s.extra > 0 ? `, and ${s.extra} extra` : ''}`;
	}
	const used = Math.min(p.round_limit, Math.max(0, p.rounds_used - p.extra_rounds));
	if (used === 0 && p.extra_rounds === 0)
		return `You get ${p.round_limit} feedback ${p.round_limit === 1 ? 'round' : 'rounds'}: each time you send changes uses one. None used yet.`;
	return `Feedback rounds: ${used} of ${p.round_limit} used${p.extra_rounds > 0 ? `, and ${p.extra_rounds} extra` : ''}`;
}

/** An extra round waits for the studio's yes (also before a plan gives the steps their rows). */
export const extraWaits = (progress: ClientProgress, review: { milestones: { state: string }[] } | null): boolean =>
	progress.timeline.some((r) => r.version?.state === 'extra_pending') || !!review?.milestones.some((m) => m.state === 'extra_pending');

/** "Extra round asked, Lena will answer". */
export const extraAsked = (who: string): string => `Extra round asked, ${who} will answer`;

/**
 * What a client person may do, in plain words. Custom roles keep their own name. `membersSend`:
 * the project lets every member send their own comments (UX review 12.2: the words match what
 * the server allows).
 */
export function roleWords(p: { role_name: string; can_confirm: boolean }, membersSend = false): string {
	if (p.role_name === 'Client lead') return 'Can comment, send, approve and confirm dates';
	if (p.role_name === 'Client reviewer') return membersSend ? 'Can comment and send their own comments' : 'Can comment';
	return p.role_name;
}

/** The role a new colleague gets: one that cannot confirm, unless the tick asks for it. */
export function roleFor<R extends { name: string; can_confirm: boolean }>(roles: readonly R[], confirm: boolean): R | undefined {
	const fit = roles.filter((r) => r.can_confirm === confirm);
	return fit.find((r) => r.name === (confirm ? 'Client lead' : 'Client reviewer')) ?? fit[0];
}

/** An email link to the contact, with the project in the subject. */
export function mailTo(contact: Contact, subject: string): string | null {
	const email = contact?.email?.trim();
	return email ? `mailto:${email}?subject=${encodeURIComponent(subject)}` : null;
}

/** "Final files (set 1): Hero cut were replaced on 3 Dec: “reason”" (UX review 11.5). It never says who. */
export function withdrawnFinalLine(f: ClientProgress['withdrawn_finals'][number], today: string): string {
	const name = f.label ? `Final files (set ${f.client_number}): ${f.label}` : `Final files (set ${f.client_number})`;
	return `${name} were replaced on ${dayText(f.withdrawn_on, today)}: “${f.reason}”`;
}

// ---- Review 06 (13 Dec): the date question, the help, the people ----------------------------------

/** What a date question asks, as one sentence for the person who answers it: "Can Final delivery move from Fri 1 Jan to Fri 8 Jan?" */
export function askSentence(c: Pick<DateChange, 'kind' | 'milestone_name' | 'from_date' | 'to_date'>, today: string): string {
	if (c.kind === 'remove') return `Can ${c.milestone_name} come off the plan?`;
	if (c.kind === 'make_internal') return `Can ${c.milestone_name} become a studio step, with no date agreed with you?`;
	return c.to_date
		? `Can ${c.milestone_name} move from ${rowDay(c.from_date, today)} to ${rowDay(c.to_date, today)}?`
		: `Can ${c.milestone_name} move from ${rowDay(c.from_date, today)}?`;
}

/**
 * What the confirm button will lock, in the words of the answers given so far. `answers` maps a
 * date question to the person's choice; a question with no choice yet is `missing`.
 */
export function confirmSummary(
	asks: readonly { id: string; kind: string; milestone_name: string; from_date: string; to_date?: string | null }[],
	answers: Readonly<Record<string, boolean | undefined>>,
	today: string
): { missing: number; lines: string[] } {
	const missing = asks.filter((a) => answers[a.id] === undefined).length;
	const lines = asks.flatMap((a) => {
		const yes = answers[a.id];
		if (yes === undefined) return [];
		if (!yes) return [`${a.milestone_name} stays on ${rowDay(a.from_date, today)}`];
		if (a.kind === 'move' && a.to_date) return [`${a.milestone_name} moves to ${rowDay(a.to_date, today)}`];
		return [a.kind === 'remove' ? `${a.milestone_name} comes off the plan` : `${a.milestone_name} becomes a studio step`];
	});
	return { missing, lines };
}

/** The tag beside a step's date: agreed, or what it waits for. Nothing for a step that is already done. */
export function dateTag(row: Pick<Timeline, 'agreed' | 'due_on' | 'state'>, asked: boolean): { kind: StatusKind; text: string } | null {
	if (row.state === 'approved' || row.state === 'done') return null;
	if (!row.due_on) return null;
	if (row.agreed) return { kind: 'done', text: 'Agreed' };
	return asked ? { kind: 'with_client', text: 'Waiting for your yes' } : { kind: 'not_started', text: 'Not agreed yet' };
}

/** A month heading for the history: "December 2026". */
export function monthOf(day: string): string {
	const [y, m] = day.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, 1)).toLocaleString('en-GB', { month: 'long', year: 'numeric', timeZone: 'UTC' });
}

/** The client's Help: short answers from what the app really does. Nothing about prices or terms. */
export interface Answer {
	id: string;
	question: string;
	/** Paragraphs. */
	text: string[];
}

export function helpAnswers(rounds?: { limit: number } | null): Answer[] {
	const limit = rounds?.limit;
	return [
		{
			id: 'round',
			question: 'What is a feedback round?',
			text: [
				'A round is one go at sending your comments on a version. You write your comments, check them, then press Send. The studio makes the changes and shows you a new version.',
				limit
					? `Your project has ${limit} feedback ${limit === 1 ? 'round' : 'rounds'}. The project page shows how many you have used, and the Send button says what a send uses before you press it. Comments you send before the studio answers join the same round.`
					: 'The project page shows how many rounds you have used, and the Send button says what a send uses before you press it. Comments you send before the studio answers join the same round.'
			]
		},
		{
			id: 'approve',
			question: 'What does approving do?',
			text: [
				'Approving tells the studio you are happy with this version. The studio moves on to the next step. If it is the final review, it is your sign-off for delivery.',
				'Have small comments that are not sent yet? Choose "Approve with these notes": they go to the studio with your approval and use no feedback round. For bigger changes, choose "Send for changes" instead.'
			]
		},
		{
			id: 'dates',
			question: 'What does confirming the dates mean?',
			text: [
				'Confirming says you agree to the dates the studio has planned. We keep to them, and ask you before changing any: you answer Yes or No each time.',
				'If you confirmed by mistake, write to the studio soon after and they can help.'
			]
		},
		{
			id: 'colleague',
			question: 'How do I add a colleague?',
			text: [
				'Open the project, choose People, then Add a colleague. Give their name and email, and a WhatsApp number if you like. They get an invitation that lasts 7 days.',
				'A new colleague can comment. Tick the box if they may also approve and confirm dates.'
			]
		},
		{
			id: 'finals',
			question: 'How do I get my final files?',
			text: [
				'When they are ready, they show on your home page and at the top of the project. They are also under Files, in the project. Press Download beside each file.'
			]
		},
		{
			id: 'late',
			question: 'What happens if I answer late?',
			text: [
				'Every question shows the day the studio needs your answer, in India time. The studio plans its work around those days, so an answer after the day can move your delivery date. The page says so when that is close.',
				'If you need more time, write to the studio before the day.'
			]
		}
	];
}
