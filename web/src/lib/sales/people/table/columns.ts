/**
 * The People table's columns, from the contract (section 1.1). Pure: no component. The page adds
 * the drawn parts (`cell` and `editor` snippets for Status, Owner, Company, Numbers and
 * Follow-up) to the definitions made here, by column id.
 *
 * A rep gets no Owner and no Booked by (as today: they are for `sales.see_all` only). Owner is
 * editable only for someone who may move leads (`sales.assign`). A preview edits nothing.
 */
import { instantDay, rowDay } from '$lib/format';
import { waitingWords } from '../next-action';
import { localTime } from '../local-time';
import { marketLabel, marketOptions, type Market } from '$lib/sales/market';
import type { PersonItem, StatusDef } from '../types';
import type { ColumnDef } from '$lib/ui/table/columns';
import type { Option } from '$lib/ui/types';

/** A row of the table: what the old list sent, and what the new one adds (all optional: an older server leaves them out). */
export interface PersonRow extends PersonItem {
	updated_at?: string;
	last_note?: string | { text: string } | null;
	last_note_at?: string | null;
	last_call_at?: string | null;
	emails_sent?: number | null;
	last_email_at?: string | null;
	last_email_from?: string | null;
	last_email_subject?: string | null;
	local_time?: string | null;
	inside_hours?: boolean | null;
	email?: string | null;
	linkedin_url?: string | null;
	location?: string | null;
	list_id?: string | null;
	list_name?: string | null;
	data_source?: string | null;
	added_at?: string | null;
	parked_at?: string | null;
	do_not_contact?: boolean;
	whatsapp_opt_out?: boolean;
	email_opt_out?: boolean;
	status_code?: string;
	status_label?: string;
	market?: Market | null;
	market_fit?: boolean | null;
}

/** What the Status editor saves and what an Undo sends back. */
export interface StatusValue {
	code: string;
	follow_up_on?: string | null;
	follow_up_time?: string | null;
	meeting_at?: string | null;
	meeting_remarks?: string | null;
	lost_reason?: string | null;
	/** Not a status field: the booked meeting to cancel once the status is saved. */
	cancel_meeting_id?: string;
}

/** What the Next action editor saves (and an Undo sends back): the day and time, and what to do
 *  and what we wait for when they are part of the change. */
export interface FollowUpValue {
	follow_up_on: string | null;
	follow_up_time: string | null;
	follow_up_action?: string | null;
	waiting_for?: string | null;
}

/** The Next action editor's answer: null when nothing changed. Do and Waiting for go with it only
 *  when they changed (a closed lead's day can still be moved), never with a removed day. */
export function nextActionValue(
	row: Pick<PersonRow, 'follow_up_on' | 'follow_up_time' | 'follow_up_action' | 'waiting_for'>,
	f: { day: string; time: string; action: string; waitingFor: string }
): FollowUpValue | null {
	const on = f.day || null;
	const time = on && f.time ? f.time : null;
	const value: FollowUpValue = { follow_up_on: on, follow_up_time: time };
	const was = { action: row.follow_up_action || 'call', waiting: row.waiting_for?.trim() ?? '' };
	if (on && f.action !== was.action) value.follow_up_action = f.action;
	if (on && f.waitingFor.trim() !== was.waiting) value.waiting_for = f.waitingFor.trim() || null;
	const same =
		on === (row.follow_up_on ?? null) &&
		time === ((row.follow_up_time ?? '').slice(0, 5) || null) &&
		value.follow_up_action === undefined &&
		value.waiting_for === undefined;
	return same ? null : value;
}

/** The PATCH fields of a Next action value (and of its Undo, which names every part). */
export function nextActionPatch(v: FollowUpValue): Record<string, unknown> {
	const out: Record<string, unknown> = { follow_up_on: v.follow_up_on, follow_up_time: v.follow_up_time };
	if (v.follow_up_on && v.follow_up_action !== undefined) out.follow_up_action = v.follow_up_action;
	if (v.follow_up_on && v.waiting_for !== undefined) out.waiting_for = v.waiting_for;
	return out;
}

/** What the Company editor saves: a company that exists, a new name, or none. */
export type CompanyValue = { id: string; name: string } | { id: null; name: string } | null;

/** The choices a column offers (from `GET /api/sales/people/choices`, else the old endpoints). */
export interface Choices {
	owner?: Option[];
	booked_by?: Option[];
	list?: Option[];
	source?: Option[];
	country?: Option[];
}

export interface PeopleContext {
	canSeeAll: boolean;
	/** May move leads (`sales.assign` and `sales.see_all`). */
	canMove: boolean;
	/** False in a preview. */
	editable: boolean;
	statuses: StatusDef[];
	choices: Choices;
	/** The try limit of the studio, for "2 of 5"; null until the server says. */
	triesMax: () => number | null;
	today: () => string;
}

export const STAGE_OPTIONS: Option[] = [
	{ value: 'working', label: 'Working' },
	{ value: 'meeting', label: 'Meeting' },
	{ value: 'closed', label: 'Closed' }
];

/** "India" for "IN"; the code when the browser does not know it. */
export function countryName(code: string | null | undefined): string {
	const c = (code ?? '').trim().toUpperCase();
	if (!c) return '';
	try {
		const name = new Intl.DisplayNames(['en'], { type: 'region', fallback: 'code' }).of(c);
		return !name || /^unknown/i.test(name) ? c : name;
	} catch {
		return c;
	}
}

/** Country options from ISO codes, by name. */
export function countryOptions(codes: string[]): Option[] {
	return [...new Set(codes.map((c) => c.trim().toUpperCase()).filter(Boolean))]
		.map((value) => ({ value, label: countryName(value) }))
		.sort((a, b) => a.label.localeCompare(b.label));
}

/** The statuses to pick from: not hidden, in the studio's order; a hidden one stays when it is the current. */
export function statusOptions(defs: StatusDef[], current?: string): Option[] {
	return defs
		.filter((d) => !d.hidden || d.code === current)
		.slice()
		.sort((a, b) => a.position - b.position)
		.map((d) => ({ value: d.code, label: d.label, hint: d.short_code ?? undefined }));
}

/** The Status column's least width: its longest status name whole in its pill (UI round 2, no.
 *  11: "Discovery call …", "Fresh Unqualifi…"), at 7.2 px a letter plus 52 for the pill's and the
 *  cell's padding (round 3, ui no. 4: 6.6 + 40 was about 15 px short, "Fresh Unqualified Le…");
 *  never under 150. */
export function statusMinWidth(defs: Pick<StatusDef, 'label' | 'hidden'>[]): number {
	const longest = defs.filter((d) => !d.hidden).reduce((n, d) => Math.max(n, d.label.trim().length), 0);
	return Math.max(150, Math.ceil(longest * 7.2 + 52));
}

/** The Status column's least width for the rows on screen (round 4, ui no. 1: it held about 190 px
 *  for "New lead" while names were cut): the longest status name among them whole in its pill,
 *  measured in the pill's own font (the table's heading font, `measure`; without it 7.2 px a
 *  letter), plus 48 for the pill's and the cell's padding. No "Late" pill stands beside it: the
 *  orange date in Next action says that (small laptops, 29 Dec). */
export function statusFitWidth(labels: string[], measure?: (text: string) => number): number {
	const width = (t: string) => (measure ? measure(t) : t.length * 7.2);
	const longest = labels.reduce((n, l) => Math.max(n, l.trim() ? width(l.trim()) : 0), 0);
	return Math.ceil(longest + 48);
}

export const noteText = (row: PersonRow): string => {
	const n = row.last_note;
	const t = typeof n === 'string' ? n : (n?.text ?? '');
	return t.split('\n')[0].trim();
};

/** The next action in words: "Mon 14 Dec", "Mon 14 Dec, 10:30"; '' when none. An Email or
 *  WhatsApp action, and what we wait for, follow it: "Mon 14 Dec · Email · waiting for a reply to
 *  my email" (CRM feedback, 14 Dec). */
export function followUpText(
	row: Pick<PersonRow, 'follow_up_on' | 'follow_up_time'> & { follow_up_action?: string | null; waiting_for?: string | null },
	today: string
): string {
	return followUpParts(row, today).join(' · ');
}

/** The parts of `followUpText`: the day (and time), then the action and what we wait for, if any. */
function followUpParts(row: Parameters<typeof followUpText>[0], today: string): string[] {
	if (!row.follow_up_on) return [];
	// No year for a date in the next six months, even across New Year (small laptops, 29 Dec): the
	// column is narrow, and "Sat 2 Jan" cannot be read as last January.
	const ahead = (Date.parse(row.follow_up_on) - Date.parse(today)) / 86_400_000;
	const day = rowDay(row.follow_up_on, ahead >= 0 && ahead <= 183 ? row.follow_up_on : today);
	const when = row.follow_up_time ? `${day}, ${row.follow_up_time.slice(0, 5)}` : day;
	const action = row.follow_up_action === 'email' ? 'Email' : row.follow_up_action === 'whatsapp' ? 'WhatsApp' : '';
	const waiting = row.waiting_for?.trim() ? `waiting for ${waitingWords(row.waiting_for.trim())}` : '';
	return [when, action, waiting].filter(Boolean);
}

/** The phone row's second line: the next action's day first, named ("Next Sat 26 Dec", "Due Mon
 *  14 Dec" when it is late: round 4, ux no. 10, a bare date read as the day added), the one fact a
 *  rep scans for, so the line's end can be cut without losing it (round 3, ui no. 2); then company
 *  and job, the Email or WhatsApp action and what we wait for, and the rep (when it is someone
 *  else). One string, joined with " · " (a space typed after a template block is lost). */
export function phoneSecondLine(row: PersonRow, today: string, owner = ''): string {
	const where = [row.company_name, row.job_title].filter(Boolean).join(' · ') || 'No company';
	const [day = '', ...rest] = followUpParts(row, today);
	const when = day ? `${isLate(row, today) ? 'Due' : 'Next'} ${day}` : '';
	return [when, where, ...rest, owner].filter(Boolean).join(' · ');
}

const dayOfInstant = (at: string | null | undefined, today: string): string => (at ? rowDay(instantDay(at), today) : '');

const yesNo = (v: boolean | undefined): string => (v === undefined ? '' : v ? 'Yes' : 'No');

/** A late follow-up on a person still being worked (the old list's rule). */
export const isLate = (row: Pick<PersonRow, 'follow_up_on' | 'lane'>, today: string): boolean =>
	!!row.follow_up_on && row.follow_up_on < today && row.lane === 'working';

type Def = ColumnDef<PersonRow>;
type Spec = Pick<Def, 'id' | 'label' | 'kind' | 'width' | 'minWidth'> & Partial<Def>;

/** The 30 People columns of the contract, with the page's rights applied. */
export function peopleColumns(ctx: PeopleContext): Def[] {
	const labelOf = (opts: Option[] | undefined, v: unknown) => opts?.find((o) => o.value === String(v ?? ''))?.label ?? '';
	const base = (s: Spec): Def => ({ sortable: true, filterable: true, editable: false, ...s });
	const edit = (s: Spec): Def => base({ ...s, editable: ctx.editable });

	const list: Def[] = [
		// A company's name runs longer than a person's: Company starts the wider of the two, so it
		// gives up less when the table is tight (UI round 2, no. 11: "Brightleaf Appli…"). Neither
		// goes under 160, a two-word name whole: every other column gives way, or the table scrolls,
		// first (round 4, ui no. 1: "Ishaan G…" at 1366 while empty columns kept their width).
		edit({ id: 'name', label: 'Name', kind: 'text', width: 200, minWidth: 160, alwaysShown: true, defaultShown: true, grow: true }),
		edit({
			id: 'company',
			label: 'Company',
			kind: 'text',
			width: 260,
			// The manager's table: 180, cut with "…" below it (round 7, 6.4: at 1280 the seven columns
			// were 30 px too wide and the Rep column was cut; B21 had given it 210).
			minWidth: ctx.canSeeAll ? 180 : 160,
			defaultShown: true,
			grow: true,
			value: (r): CompanyValue => (r.company_name ? { id: r.company_id ?? null, name: r.company_name } as CompanyValue : null),
			text: (r) => r.company_name ?? '',
			toPatch: (v) => {
				const c = v as CompanyValue;
				return { company_id: c?.id ?? null, company_name: c?.name ?? null } as Partial<PersonRow>;
			},
			describe: (v) => (v as CompanyValue)?.name ?? 'no company'
		}),
		// Not in the default view, for the manager (B21, owner 27 Dec) or a rep (29 Dec): at 1366 its
		// 110 px go to Last note and Company. It stays on the lead page, the phone row and in Columns.
		edit({ id: 'job_title', label: 'Job title', kind: 'text', width: 150, minWidth: 110 }),
		edit({
			id: 'status',
			label: 'Status',
			kind: 'choice',
			// As wide as the longest status name, no more: Last note gets the rest (29 Dec).
			width: statusMinWidth(ctx.statuses),
			minWidth: statusMinWidth(ctx.statuses),
			defaultShown: true,
			options: statusOptions(ctx.statuses),
			value: (r): StatusValue => ({ code: r.status, follow_up_on: r.follow_up_on, follow_up_time: r.follow_up_time }),
			text: (r) => ctx.statuses.find((s) => s.code === r.status)?.label ?? r.status_label ?? r.status,
			toPatch: (v) => {
				const s = v as StatusValue;
				const def = ctx.statuses.find((d) => d.code === s.code);
				return {
					status: s.code,
					status_code: def?.short_code ?? s.code,
					status_label: def?.label,
					...(def ? { lane: def.lane } : {}),
					...(s.follow_up_on !== undefined ? { follow_up_on: s.follow_up_on, follow_up_time: s.follow_up_time ?? null } : {})
				} as Partial<PersonRow>;
			},
			describe: (v) => ctx.statuses.find((d) => d.code === (v as StatusValue)?.code)?.label ?? String((v as StatusValue)?.code ?? '')
		}),
		base({ id: 'stage', label: 'Stage', kind: 'choice', width: 120, minWidth: 90, field: 'lane', options: STAGE_OPTIONS }),
		edit({
			id: 'follow_up',
			label: 'Next action',
			kind: 'date',
			width: 170,
			minWidth: 120,
			defaultShown: true,
			field: 'follow_up_on',
			emptyWord: 'No next action',
			tone: (r) => (isLate(r, ctx.today()) ? 'late' : undefined),
			value: (r): FollowUpValue => ({ follow_up_on: r.follow_up_on, follow_up_time: r.follow_up_time, follow_up_action: r.follow_up_action ?? null, waiting_for: r.waiting_for ?? null }),
			text: (r) => followUpText(r, ctx.today()),
			toPatch: (v) => nextActionPatch(v as FollowUpValue) as Partial<PersonRow>,
			describe: (v) => {
				const f = v as FollowUpValue;
				return f?.follow_up_on ? followUpText(f as PersonRow, ctx.today()) : 'no date';
			}
		}),
		base({
			id: 'last_note',
			label: 'Last note',
			kind: 'text',
			width: 260,
			// The manager's table: 140, cut with "…" (round 7, 6.4: 180 made it scroll sideways at 1280).
			minWidth: ctx.canSeeAll ? 140 : 120,
			defaultShown: true,
			value: (r) => noteText(r),
			text: (r) => noteText(r)
		}),
		base({
			id: 'tries',
			label: 'Tries',
			kind: 'number',
			width: 100,
			minWidth: 70,
			align: 'end',
			text: (r) => {
				const max = ctx.triesMax();
				return max ? `${r.tries} of ${max}` : String(r.tries ?? '');
			}
		}),
		base({ id: 'last_activity', label: 'Last activity', kind: 'date', width: 150, minWidth: 110, field: 'last_activity_at', text: (r) => dayOfInstant(r.last_activity_at, ctx.today()) }),
		base({ id: 'last_call', label: 'Last call', kind: 'date', width: 150, minWidth: 110, field: 'last_call_at', text: (r) => dayOfInstant(r.last_call_at, ctx.today()) }),
		// Emails sent to the lead, meeting reminders aside (29 Dec). Under Columns: the manager's
		// table has no room for them at 1366.
		base({
			id: 'last_email',
			label: 'Last email',
			kind: 'date',
			width: 140,
			minWidth: 110,
			field: 'last_email_at',
			emptyWord: 'No email sent yet',
			text: (r) => dayOfInstant(r.last_email_at, ctx.today()),
			hint: (r) => (r.last_email_at ? [r.last_email_from, r.last_email_subject || '(no subject)'].filter(Boolean).join(': ') : undefined)
		}),
		base({ id: 'emails_sent', label: 'Emails sent', kind: 'number', width: 150, minWidth: 140, align: 'end', text: (r) => String(r.emails_sent ?? 0) })
	];

	if (ctx.canSeeAll) {
		list.push(
			base({
				id: 'owner',
				label: 'Rep',
				kind: 'choice',
				width: 160,
				// "Unassigned" whole (UI round 2, no. 11: "Unassign…"; round 5, 8.7: 110 cut it again at
				// 1366), and no wider (round 4, ui no. 1). The 10 px come from Name and Company, which give
				// way last: Job title and Last note are already at their heading's width when empty.
				minWidth: 120,
				defaultShown: true,
				editable: ctx.editable && ctx.canMove,
				options: ctx.choices.owner,
				emptyLabel: 'Unassigned',
				value: (r) => r.owner_id ?? '',
				text: (r) => r.owner_name ?? 'Unassigned',
				toPatch: (v) => ({ owner_id: v ? String(v) : null, owner_name: v ? labelOf(ctx.choices.owner, v) : null }) as Partial<PersonRow>,
				describe: (v) => (v ? labelOf(ctx.choices.owner, v) || 'the rep' : 'Unassigned')
			}),
			base({
				id: 'booked_by',
				label: 'Booked by',
				kind: 'choice',
				width: 150,
				minWidth: 110,
				field: 'sdr_id',
				options: ctx.choices.booked_by,
				emptyLabel: 'Nobody',
				text: (r) => r.sdr_name ?? ''
			})
		);
	}

	list.push(
		edit({
			id: 'country',
			label: 'Country',
			kind: 'choice',
			width: 140,
			minWidth: 100,
			options: ctx.choices.country,
			emptyLabel: 'No country',
			value: (r) => r.country ?? '',
			text: (r) => countryName(r.country),
			toPatch: (v) => ({ country: v ? String(v) : null }) as Partial<PersonRow>
		}),
		base({
			id: 'their_time',
			label: 'Their time now',
			kind: 'text',
			width: 140,
			minWidth: 100,
			sortable: false,
			filterable: false,
			text: (r) => r.local_time ?? (r.time_zone ? localTime(r.time_zone) : '')
		}),
		edit({ id: 'main_number', label: 'Main number', kind: 'text', width: 160, minWidth: 110, field: 'main_phone', text: (r) => r.main_phone ?? '' }),
		edit({ id: 'email', label: 'Email', kind: 'text', width: 220, minWidth: 130 }),
		edit({
			id: 'list',
			label: 'List',
			kind: 'choice',
			width: 170,
			minWidth: 110,
			field: 'list_id',
			options: ctx.choices.list,
			emptyLabel: 'No list',
			value: (r) => r.list_id ?? '',
			text: (r) => r.list_name ?? '',
			toPatch: (v) => ({ list_id: v ? String(v) : null, list_name: v ? labelOf(ctx.choices.list, v) || null : null }) as Partial<PersonRow>
		}),
		base({
			id: 'source',
			label: 'Source',
			kind: 'choice',
			width: 150,
			minWidth: 100,
			field: 'data_source',
			options: ctx.choices.source,
			emptyLabel: 'No source',
			value: (r) => r.data_source ?? '',
			text: (r) => r.data_source ?? ''
		}),
		base({ id: 'added_on', label: 'Added on', kind: 'date', width: 140, minWidth: 110, field: 'added_at', text: (r) => dayOfInstant(r.added_at, ctx.today()) }),
		base({ id: 'parked', label: 'Parked', kind: 'yes_no', width: 110, minWidth: 80, text: (r) => yesNo(r.parked) }),
		base({ id: 'parked_on', label: 'Parked on', kind: 'date', width: 140, minWidth: 110, field: 'parked_at', text: (r) => dayOfInstant(r.parked_at, ctx.today()) }),
		edit({ id: 'do_not_contact', label: 'Do not contact', kind: 'yes_no', width: 150, minWidth: 110, text: (r) => yesNo(r.do_not_contact) }),
		edit({ id: 'no_whatsapp', label: 'No WhatsApp', kind: 'yes_no', width: 140, minWidth: 100, field: 'whatsapp_opt_out', text: (r) => yesNo(r.whatsapp_opt_out) }),
		edit({ id: 'no_email', label: 'No email', kind: 'yes_no', width: 130, minWidth: 100, field: 'email_opt_out', text: (r) => yesNo(r.email_opt_out) }),
		edit({ id: 'linkedin', label: 'LinkedIn', kind: 'text', width: 200, minWidth: 120, field: 'linkedin_url' }),
		edit({ id: 'location', label: 'Location', kind: 'text', width: 170, minWidth: 110 }),
		edit({ id: 'time_zone', label: 'Time zone', kind: 'text', width: 160, minWidth: 110 }),
		// Changed on the lead's page ("Change market…"), never in a cell.
		base({ id: 'market', label: 'Market', kind: 'choice', width: 130, minWidth: 100, options: marketOptions(), value: (r) => r.market ?? '', text: (r) => (r.market ? marketLabel(r.market) : '') }),
		// Filter-only (contract 1.1): offered in "Filter by…", never a column.
		base({ id: 'has_email', label: 'Has email', kind: 'yes_no', width: 120, minWidth: 90, sortable: false, filterable: true, filterOnly: true, text: (r) => (r.email ? 'Yes' : '') }),
		// The email reminder's leads (23 Dec): no email or a bounced one, at Call back, Mail brochure,
		// Meeting scheduled, Discovery call done or Future prospect, not marked "won't share".
		base({ id: 'needs_email', label: 'Needs email', kind: 'yes_no', width: 130, minWidth: 90, sortable: false, filterable: true, filterOnly: true, text: () => '' }),
		base({ id: 'never_emailed', label: 'No email sent yet', kind: 'yes_no', width: 160, minWidth: 110, sortable: false, filterable: true, filterOnly: true, text: (r) => yesNo(r.emails_sent === undefined ? undefined : !r.emails_sent) }),
		base({ id: 'has_number', label: 'Has number', kind: 'yes_no', width: 120, minWidth: 90, sortable: false, filterable: true, filterOnly: true, text: (r) => (r.main_phone ? 'Yes' : '') }),
		base({ id: 'market_fit', label: 'Fits its market', kind: 'yes_no', width: 140, minWidth: 100, sortable: false, filterable: true, filterOnly: true, text: (r) => yesNo(r.market_fit ?? undefined) })
	);
	return list;
}

/** The PATCH body field a text, flag or country column writes (`linkedin` writes `linkedin_url`). */
export function patchField(column: Pick<Def, 'id' | 'field'>): string {
	return column.field ?? column.id;
}

/** Column ids whose cell is drawn by the page (they need `cell` or `editor` snippets). */
export const DRAWN_COLUMNS = ['status', 'owner', 'company', 'main_number', 'follow_up'] as const;

/** The statuses a picker offers: as `statusOptions`, without "Company onboarded" (it is set by onboarding the company) unless it is the current one. */
export function pickableStatuses(defs: StatusDef[], current?: string): Option[] {
	return statusOptions(defs.filter((d) => d.code !== 'CO' || d.code === current), current);
}

/** Statuses set one lead at a time, never in bulk (sdr #36, 23 Dec; the server refuses them):
 *  Meeting scheduled, Discovery call done and Company onboarded. */
export const SET_ONE_BY_ONE = ['MS', 'DC', 'CO'];

/** The bulk bar's statuses: those of the Status cell, less the ones set one lead at a time. */
export function bulkStatuses(defs: StatusDef[]): Option[] {
	return pickableStatuses(defs.filter((d) => !SET_ONE_BY_ONE.includes(d.code)));
}

/** Does choosing this status ask for more (a follow-up day, a meeting time)? The same rules as
 *  the lead's page (`status-picker.ts`). A close asks nothing more: the closed status is the
 *  reason (D3). `from` stays for the callers. */
export function statusNeedsMore(def: StatusDef, _from: string): boolean {
	return def.needs_follow_up || def.lane === 'meeting';
}

/** What `GET /api/sales/people/choices` answers (contract 5). */
export interface ChoicesAnswer {
	column: string;
	options: { id: string; label: string; count?: number; gone?: boolean }[];
	has_empty?: boolean;
	empty_count?: number;
}

/** The options of one choice column from the server's answer: a country by its name, an owner who left marked and not pickable. */
export function choiceOptions(column: string, answer: ChoicesAnswer): Option[] {
	return answer.options.map((o) => {
		const label = column === 'country' ? countryName(o.id) : o.label;
		return o.gone ? { value: o.id, label, hint: 'no longer takes leads', disabled: true } : { value: o.id, label };
	});
}
