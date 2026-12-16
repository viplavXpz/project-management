/**
 * The columns of Today's table (sales tables, Lane E; contract 1.3): Lane C's People columns
 * (`peopleColumns`, the same ids, kinds, filters and rights), made unsortable (Today keeps its own
 * order), with Today's own default set and Why now. The Call button is not a column: `DataTable`
 * draws it last, outside the view. A Today row has the People row's fields, so the People column
 * definitions read it as they read a person.
 */
import type { ColumnDef } from '$lib/ui/table/columns';
import { type PersonRow, type PeopleContext, peopleColumns } from '$lib/sales/people/table/columns';
import { showTheirTime } from '../today';
import { waitingWords } from '$lib/sales/people/next-action';
import type { TodayRow } from './rows';

/** "attempt 3 of 4" reads "try 3 of 4"; "today" reads "Today"; who the rep covers for stays. */
export function whyNow(reason: string): string {
	const covering = /\s*·\s*(covering for .+)$/.exec(reason)?.[1];
	const bare = reason.replace(/\s*·\s*covering for .+$/, '').trim();
	const attempt = /^attempt (\d+) of (\d+)$/.exec(bare);
	const word = attempt ? `try ${attempt[1]} of ${attempt[2]}` : bare === 'new' ? 'New lead' : bare === 'today' ? 'Today' : bare;
	return [word, covering].filter(Boolean).join(' · ');
}

/** The Why now cell (review 8.8): the reason, then what the follow-up is (Email, WhatsApp) and
 *  what it waits for, as the phone's rows say it: "Today · Email · waiting for a reply to my
 *  email". A reply says only itself. */
export function whyNowCell(r: Pick<TodayRow, 'reason' | 'follow_up_action' | 'waiting_for' | 'replied_on'>): string {
	const parts = [whyNow(r.reason)];
	if (!r.replied_on) {
		if (r.follow_up_action === 'email') parts.push('Email');
		else if (r.follow_up_action === 'whatsapp') parts.push('WhatsApp');
		const w = r.waiting_for?.trim();
		if (w) parts.push(`waiting for ${waitingWords(w)}`);
	}
	return parts.filter(Boolean).join(' · ');
}

/** Their clock, only when it is not the rep's own; "outside working hours" says so. */
export function theirTime(row: Pick<TodayRow, 'local_time' | 'inside_hours'>, mine: string): string {
	if (!row.local_time || !showTheirTime(row.local_time, mine)) return '';
	return row.inside_hours ? row.local_time : `${row.local_time}, outside working hours`;
}

/** "Mon 14 Dec" or "Mon 14 Dec 10:30". */
export function followUpText(on: string | null | undefined, time?: string | null): string {
	if (!on) return '';
	const [y, m, d] = on.split('-').map(Number);
	const day = new Date(Date.UTC(y, m - 1, d, 12)).toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' });
	return time ? `${day} ${time.slice(0, 5)}` : day;
}

/** The columns a person starts with (screen review 07, ruling 4): who, where, why now and the last
 *  note; Job title and Their time are in Columns. */
export const DEFAULT_IDS = ['name', 'company', 'why_now', 'last_note'];

export function todayColumns(ctx: PeopleContext, mine: () => string): ColumnDef<TodayRow>[] {
	const people = peopleColumns(ctx) as unknown as ColumnDef<TodayRow>[];
	const list: ColumnDef<TodayRow>[] = people.map((c) => ({ ...c, sortable: false, defaultShown: DEFAULT_IDS.includes(c.id) }));
	const why: ColumnDef<TodayRow> = {
		id: 'why_now',
		label: 'Why now',
		kind: 'text',
		width: 240,
		minWidth: 100,
		sortable: false,
		filterable: false,
		editable: false,
		defaultShown: true,
		field: 'reason',
		text: (r) => whyNowCell(r)
	};
	const at = list.findIndex((c) => c.id === 'last_note');
	list.splice(at < 0 ? list.length : at, 0, why);
	return list.map((c) =>
		c.id === 'their_time' ? { ...c, label: 'Their time', field: 'local_time', text: (r: TodayRow) => theirTime(r, mine()) } : c
	);
}

export type { PersonRow };
