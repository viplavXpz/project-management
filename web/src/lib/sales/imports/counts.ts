import { marketLabel, type Market } from '../market';
import type { Counts, Decision, ImportView, IncomingRow, ReviewPerson } from './types';

const number = new Intl.NumberFormat('en-US');

/** `1,240` */
export function n(value: number): string {
	return number.format(value);
}

/** "1,240 new, 86 already here, 31 skipped (no mobile), 12 to review". No mobile: no number, or
 *  only landline, toll-free or company numbers (the owner, 23 Dec). */
export function countsSentence(c: Pick<Counts, 'new' | 'repeats' | 'no_number' | 'review'>): string {
	return [
		`${n(c.new)} new`,
		`${n(c.repeats)} already here`,
		`${n(c.no_number)} skipped (no mobile)`,
		`${n(c.review)} to review`
	].join(', ');
}

/** What a finished (or running) import did, for the progress page. */
export function resultLines(v: Pick<ImportView, 'created' | 'merged' | 'skipped_no_number' | 'skipped_other' | 'review_open'>): string[] {
	const out = [`${n(v.created)} added`, `${n(v.merged)} already here and updated`];
	// "Skipped, no mobile: N" is the server's summary line, with its reason (said once, 23 Dec).
	if (v.skipped_other) out.push(`${n(v.skipped_other)} left out`);
	if (v.review_open) out.push(`${n(v.review_open)} waiting for you`);
	return out;
}

/** How far a running import has got, 0 to 100. */
export function percent(done: number, total: number): number {
	if (total <= 0) return 100;
	return Math.min(100, Math.floor((done / total) * 100));
}

/** The confirmation before an undo. */
export function undoText(removable: number, kept: number): string {
	const people = (k: number) => (k === 1 ? '1 person' : `${n(k)} people`);
	const first = `Removes ${people(removable)} nobody has contacted.`;
	if (kept === 0) return first;
	return `${first} ${n(kept)} already contacted ${kept === 1 ? 'stays' : 'stay'}.`;
}

type Outcome = Pick<ImportView, 'state' | 'total' | 'created' | 'merged' | 'skipped_no_number' | 'skipped_other'>;

/** Why a finished import added nobody, in a few plain words ("every row matched a lead you already have"). */
export function nothingAddedReason(v: Outcome): string {
	if (v.total === 0) return 'the file had no rows we could read. Check it has a header row and a phone or email column';
	if (v.merged > 0 && v.skipped_no_number === 0 && v.skipped_other === 0) return 'every row matched a lead you already have';
	if (v.skipped_no_number > 0 && v.merged === 0) return 'the rows had no mobile number';
	return 'no row could be added';
}

/** The result line of a finished import: honest about a zero ("Finished. 0 added: every row matched a lead you already have."). */
export function finishedLine(v: Outcome): string {
	if (v.created > 0) return `Finished. ${n(v.created)} added${v.merged ? `, ${n(v.merged)} already here and updated` : ''}.`;
	return `Finished. 0 added: ${nothingAddedReason(v)}.`;
}

/** A finished import that added nobody is not a plain success: the list shows it amber with its reason. */
export function addedNobody(v: Outcome): boolean {
	return v.state === 'done' && v.created === 0;
}

/** Why Undo is not offered, or '' when it is (a finished import with people nobody has contacted). */
export function undoWhy(v: Outcome & { undo?: { removable: number; kept: number } | null }): string {
	if (v.state === 'running') return 'Undo is offered once the import has finished.';
	if (v.state === 'undone') return 'This import was already undone.';
	if (v.state !== 'done' && v.state !== 'failed') return 'This import did not finish, so there is nothing to undo.';
	if ((v.undo?.removable ?? 0) > 0) return '';
	if (v.created === 0) return 'Nothing to undo: this import added nobody.';
	return 'Nothing to undo: everyone it added has been contacted, so they stay.';
}

/** The confirmation before "Close safe conflicts": how many rows, and exactly what happens to them. */
export function closeSafeText(count: number): string {
	const rows = count === 1 ? '1 row' : `${n(count)} rows`;
	return (
		`Closes ${rows} whose only doubt is a different status for one lead. ` +
		'Each is merged into that lead, which keeps its own status; only empty fields are filled. ' +
		'Rows with any other doubt stay for you.'
	);
}

const DECISIONS: Record<Decision, string> = {
	merge: 'Merge into this lead',
	move_company: 'Move them to the new company',
	create: 'Add as a new lead',
	mark_repeat: 'They are the same: mark the newer as a repeat',
	skip: 'Leave this row out'
};

/** A review button's words. For a person at another company in the file they name the company. */
export function decisionLabel(
	d: Decision,
	item: { reason: string; incoming: Pick<IncomingRow, 'company_name'>; matches: Pick<ReviewPerson, 'company_name'>[] }
): string {
	if (item.reason !== 'moved_company') return DECISIONS[d];
	const from = item.matches[0]?.company_name;
	const to = item.incoming.company_name;
	if (d === 'merge') return from ? `Keep them at ${from}` : 'Keep the company as it is';
	if (d === 'move_company' && to) return `Move them to ${to}`;
	return DECISIONS[d];
}

/** The Undo button's words, saying what it does. */
export function undoLabel(removable: number): string {
	return `Undo this import: removes ${removable === 1 ? '1 person' : `${n(removable)} people`}`;
}

/**
 * The one orange button of a review: merging, or adding as new when nothing can be merged. A
 * client's contact who matches nobody or two leads is not a plain add, so no choice is orange.
 */
export function isMainChoice(d: Decision, item: { reason: string; choices: Decision[] }): boolean {
	if (d === 'merge') return true;
	return d === 'create' && !item.choices.includes('merge') && item.reason !== 'client_contact';
}

// ---- Markets (22 Dec 2026) ----

/** "{n} leads have a number or country outside International. They stay in the list." */
export function misfitLine(misfits: number, market: Market): string {
	return misfits === 1
		? `1 lead has a number or country outside ${marketLabel(market)}. It stays in the list.`
		: `${n(misfits)} leads have a number or country outside ${marketLabel(market)}. They stay in the list.`;
}

/** "See them" under an import's misfits: Leads with "Fits its market: No" in that import's list.
 *  Without the list's id (an import view that does not send it) every misfit is listed, and the
 *  link says so. */
export function misfitsLink(listId: string | null | undefined): { href: string; label: string } {
	if (!listId) return { href: '/sales/people?f=market_fit:no', label: 'See every lead outside its market' };
	return { href: `/sales/people?f=${encodeURIComponent(`list:any_of:${listId}`)}&f=market_fit:no`, label: 'See them' };
}

/** Beside a match on the review screen: its market, and what a merge keeps when they differ. */
export function mergeMarketLine(list: Market | null | undefined, lead: Market | null | undefined): { lead: string; keeps: string } {
	return {
		lead: lead ? `This lead: ${marketLabel(lead)}` : '',
		keeps: list && lead && list !== lead ? `Merged, the lead keeps ${marketLabel(lead)}.` : ''
	};
}

/** The hint under the Market choice of an import. */
export function marketHint(suggested: Market | null | undefined): string {
	return suggested ? "Suggested from the leads' countries. You can change it." : 'Choose the market of this list.';
}

