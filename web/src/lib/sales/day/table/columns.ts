/**
 * The columns of Today's table (sales tables, Lane E; contract 1.3): Lane C's People columns
 * (`peopleColumns`, the same ids, kinds, filters and rights), made unsortable (Today keeps its own
 * order), with Today's own default set. The Call button is not a column: `DataTable` draws it
 * last, outside the view. A Today row has the People row's fields, so the People column
 * definitions read it as they read a person.
 *
 * Why now is gone (the owner's rule C, 23 Dec 2026): Status stands in its place, and the reason
 * ("2 days late", "15:30", "try 2 of 5") is a muted second line under the lead's name
 * (`reasonLine`). A saved view that still names `why_now` opens with Status (`renamedColumn`).
 */
import { dayAndClock } from '$lib/format';
import type { ColumnDef } from '$lib/ui/table/columns';
import { type PersonRow, type PeopleContext, peopleColumns } from '$lib/sales/people/table/columns';
import { showTheirTime, splitCalls, todayStatus } from '../today';
import { waitingWords } from '$lib/sales/people/next-action';
import type { TodayRow } from './rows';

/** "attempt 3 of 4" reads "try 3 of 4"; "today" reads "Today"; who the rep covers for stays. */
export function whyNow(reason: string): string {
	const covering = /\s*·\s*(covering for .+)$/.exec(reason)?.[1];
	const { rest: bare, calls } = splitCalls(reason.replace(/\s*·\s*covering for [^·]+/, '').trim());
	const attempt = /^attempt (\d+) of (\d+)$/.exec(bare);
	const word = attempt ? `try ${attempt[1]} of ${attempt[2]}` : bare === 'new' ? 'New lead' : bare === 'today' ? 'Today' : bare;
	return [word, splitCalls(covering ?? '').rest, calls].filter(Boolean).join(' · ');
}

/** The line under a Today row's name (review 8.8, then rule C of 23 Dec 2026): the reason, then
 *  what the follow-up is (Email, WhatsApp) and what it waits for, as the phone's rows say it:
 *  "Today · Email · waiting for a reply to my email". A reply says only itself; a new lead says
 *  nothing more than its status does ("New lead"), so only who the rep covers for or when it may
 *  be called is left. A done row says what it was set to ("Called 14:10"). */
export function reasonLine(r: Pick<TodayRow, 'reason' | 'follow_up_action' | 'waiting_for' | 'replied_on'> & { done?: boolean; section?: { key: string } }): string {
	if (r.done) return r.reason;
	let said = whyNow(r.reason);
	// Under Priority the group already says "today" (29 Dec).
	if (r.section?.key === 'due') said = said.split(' · ').filter((p) => p !== 'Today').join(' · ');
	const parts = [said === 'New lead' ? '' : said.replace(/^New lead · /, '')];
	if (!r.replied_on) {
		if (r.follow_up_action === 'email') parts.push('Email');
		else if (r.follow_up_action === 'whatsapp') parts.push('WhatsApp');
		const w = r.waiting_for?.trim();
		if (w) parts.push(`waiting for ${waitingWords(w)}`);
	}
	return parts.filter(Boolean).join(' · ');
}

/** The column a saved view's old id means now: Why now is Status (23 Dec 2026). */
export function renamedColumn(id: string): string {
	return id === 'why_now' ? 'status' : id;
}

/** A stored view with its old column ids under their new names (Why now is Status, 23 Dec 2026;
 *  the server says the same, this covers a view read before it did). A column listed twice that
 *  way is kept once. */
export function renamed<V extends { columns: { id: string; width?: number }[] }>(view: V): V {
	const seen = new Set<string>();
	const columns = view.columns
		.map((c) => ({ ...c, id: renamedColumn(c.id) }))
		.filter((c) => !seen.has(c.id) && (seen.add(c.id), true));
	return { ...view, columns };
}

/** Their clock, only when it is not the rep's own; "outside working hours" says so. */
export function theirTime(row: Pick<TodayRow, 'local_time' | 'inside_hours'>, mine: string): string {
	if (!row.local_time || !showTheirTime(row.local_time, mine)) return '';
	return row.inside_hours ? row.local_time : `${row.local_time}, outside working hours`;
}

/** "Mon 14 Dec" or "Mon 14 Dec, 10:30" (the one short form, review 2.2). */
export function followUpText(on: string | null | undefined, time?: string | null): string {
	return dayAndClock(on, time);
}

/** The columns a person starts with (screen review 07, ruling 4; rule C of 23 Dec 2026): who
 *  (with the reason under the name), where, the status and the last note; Job title and Their
 *  time are in Columns. */
export const DEFAULT_IDS = ['name', 'company', 'status', 'last_note'];

export function todayColumns(ctx: PeopleContext, mine: () => string): ColumnDef<TodayRow>[] {
	const people = peopleColumns(ctx) as unknown as ColumnDef<TodayRow>[];
	// Today has no email columns (29 Dec).
	const list: ColumnDef<TodayRow>[] = people.filter((c) => c.id !== 'last_email' && c.id !== 'emails_sent').map((c) => ({ ...c, sortable: false, defaultShown: DEFAULT_IDS.includes(c.id) }));
	return list.map((c) => {
		if (c.id === 'their_time') return { ...c, label: 'Their time', field: 'local_time', text: (r: TodayRow) => theirTime(r, mine()) };
		// Where Why now stood (rule C, 23 Dec 2026); a new lead reads "New lead".
		if (c.id === 'status') return { ...c, text: (r: TodayRow) => todayStatus(r.status, c.text ? c.text(r) : r.status_label || r.status) };
		return c;
	});
}

export type { PersonRow };
