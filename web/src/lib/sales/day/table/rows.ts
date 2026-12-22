/**
 * Today as rows of a table (sales tables, Lane E). Pure, so the unit tests run it.
 *
 * The page keeps reading Today's own answer (`GET /api/sales/today`): its sections in Today's
 * order, then the people called today. Here that answer becomes one flat list of rows, each
 * marked with its section, which `DataTable` draws as group rows ("Next actions due", ...). The
 * order is the server's and is never changed here: there is no sort.
 */
import { doneLine } from '../today';
import { toAddress, type View } from '$lib/ui/table/view';
import type { DoneItem, Today, TodayItem } from '../types';

/** The headings of the groups, as the rep reads them (the server's own labels differ). */
export const SECTION_LABELS: Record<string, string> = {
	// D1 (owner, 16 Dec): people who wrote back, first.
	replied: 'Replied',
	due: 'Next actions due',
	timed: 'Timed call-backs',
	retry: 'Try again',
	fresh: 'Fresh',
	done: 'Done today'
};
export const DONE_KEY = 'done';

/** The fields a later server adds to a Today item (contract 1.3); each may be missing. */
interface More {
	updated_at?: string | null;
	company_id?: string | null;
	lane?: string | null;
	last_note_at?: string | null;
	follow_up_on?: string | null;
	follow_up_time?: string | null;
	/** The next action and what we wait for (CRM feedback, 14 Dec). */
	follow_up_action?: string | null;
	waiting_for?: string | null;
	/** A row of Replied: the channel of the newest reply (D1). */
	replied_on?: string | null;
	/** Outside calling hours: when the lead can next be called (22 Dec 2026). */
	calls_from?: string | null;
	tries?: number | null;
	last_activity_at?: string | null;
	last_call_at?: string | null;
	owner_id?: string | null;
	owner_name?: string | null;
	sdr_id?: string | null;
	sdr_name?: string | null;
	country?: string | null;
	time_zone?: string | null;
	email?: string | null;
	linkedin_url?: string | null;
	location?: string | null;
	list_id?: string | null;
	list_name?: string | null;
	data_source?: string | null;
	added_at?: string | null;
	parked?: boolean | null;
	parked_at?: string | null;
	do_not_contact?: boolean | null;
	whatsapp_opt_out?: boolean | null;
	email_opt_out?: boolean | null;
}

export interface TodayRow extends More {
	/** The person's id (the table's row key). */
	id: string;
	name: string;
	company_name: string | null;
	job_title: string | null;
	status: string;
	status_label: string;
	last_note: string | null;
	main_phone: string | null;
	/** "2 days late", "attempt 3 of 4", for a done row "Called 2:10 pm". */
	reason: string;
	local_time: string;
	inside_hours: boolean;
	/** The group the row sits under. */
	section: { key: string; label: string; total?: number };
	/** A row of "Done today". */
	done: boolean;
}

type Extra = TodayItem & More;
type DoneExtra = DoneItem & More & { job_title?: string | null; last_note?: string | null; local_time?: string | null; inside_hours?: boolean | null; main_phone?: string | null; reason?: string | null };

function fromItem(i: Extra, key: string, label: string, total?: number): TodayRow {
	const { person_id, ...rest } = i;
	return {
		...rest,
		id: person_id,
		company_name: i.company_name ?? null,
		job_title: i.job_title ?? null,
		last_note: i.last_note ?? null,
		main_phone: i.main_phone ?? null,
		section: { key, label, total },
		done: false
	};
}

function fromDone(d: DoneExtra, total?: number): TodayRow {
	const { person_id, at: _at, ...rest } = d;
	return {
		...rest,
		id: person_id,
		company_name: d.company_name ?? null,
		job_title: d.job_title ?? null,
		last_note: d.last_note ?? null,
		main_phone: d.main_phone ?? null,
		reason: d.reason || doneLine(d) || 'Called today',
		local_time: d.local_time ?? '',
		inside_hours: d.inside_hours ?? true,
		section: { key: DONE_KEY, label: SECTION_LABELS[DONE_KEY], total },
		done: true
	};
}

/**
 * Today's answer as rows: every section that has somebody, in the server's order, then "Done
 * today". A person listed in a section and also called today stays in their section (a row's id is
 * the person's, and a table shows a person once), as the calling queue does.
 */
export function rowsOf(today: Pick<Today, 'sections'> & { done_today?: DoneItem[] }): TodayRow[] {
	const nDone = today.done_today?.length ?? 0;
	const out: TodayRow[] = [];
	const seen = new Set<string>();
	for (const s of today.sections) {
		for (const i of s.items) {
			if (seen.has(i.person_id)) continue;
			seen.add(i.person_id);
			out.push(fromItem(i as Extra, s.key, SECTION_LABELS[s.key] ?? s.label, s.total));
		}
	}
	for (const d of today.done_today ?? []) {
		if (seen.has(d.person_id)) continue;
		seen.add(d.person_id);
		out.push(fromDone(d as DoneExtra, nDone));
	}
	return out;
}

/** "Fresh: the first 100 of 240 are shown." for each section with more people than it lists. */
export function moreNotes(sections: { key: string; label: string; total: number; items: unknown[] }[]): string[] {
	return sections
		.filter((s) => s.total > s.items.length)
		.map((s) => `${SECTION_LABELS[s.key] ?? s.label}: the first ${s.items.length} of ${s.total} are shown.`);
}

/** The address of a read of Today: the rep whose day it is (the sales lead's read-only view) and
 *  the view's filters. Today has no sort, so none is sent. */
export function todayQuery(view: Pick<View, 'filters'>, repId: string | null): string {
	const p = toAddress({ sort: null, filters: view.filters });
	if (repId) p.set('rep_id', repId);
	return p.toString();
}

/** What the server says about filters: it takes them only when it answers `filtered`. An older
 *  server ignores `f` and lists everybody. */
export function filtersTaken(answer: { filtered?: boolean | null }, filtersSent: number): boolean {
	return filtersSent === 0 || answer.filtered === true;
}

/** The line under the filter bar while a filter is on. */
export const WHOLE_LIST_LINE = 'Save and next still follows the whole list.';
export const NOT_YET_LINE = 'This server does not filter Today yet, so everybody is listed.';

const ORDER = ['replied', 'due', 'timed', 'retry', 'fresh', DONE_KEY];

/**
 * Today read again while a row of it was changed here: the rows keep their places so the list
 * does not jump under the rep. A row the server still lists takes its new words but stays in its
 * old group (unless it was called meanwhile: then it goes to "Done today"); a changed row the
 * server no longer lists stays, still marked; anybody new comes at the end of their group.
 */
export function mergeRows(prev: TodayRow[], fresh: TodayRow[], updated: ReadonlySet<string>): TodayRow[] {
	const by = new Map(fresh.map((r) => [r.id, r]));
	const groups = new Map<string, TodayRow[]>();
	const put = (r: TodayRow) => {
		const list = groups.get(r.section.key) ?? [];
		list.push(r);
		groups.set(r.section.key, list);
	};
	const kept = new Set<string>();
	for (const p of prev) {
		const f = by.get(p.id);
		if (f) put(f.done && !p.done ? f : { ...f, section: p.section, done: p.done });
		else if (updated.has(p.id)) put(p);
		else continue;
		kept.add(p.id);
	}
	for (const f of fresh) if (!kept.has(f.id)) put(f);
	const keys = [...ORDER.filter((k) => groups.has(k)), ...[...groups.keys()].filter((k) => !ORDER.includes(k))];
	return keys.flatMap((k) => groups.get(k) ?? []);
}
