/**
 * The new project's draft on the Create screen (AI helper plan, Phase 2): one `ProjectDraft`
 * document, edited in place and previewed by the server (`POST /api/projects/draft/preview`),
 * created in one go (`POST /api/projects/draft`). Everything here is pure: what an edit does to
 * the draft, what is sent, and the words for what the preview says.
 *
 * The draft is the whole state of the screen, so it can be started from outside (the helper's
 * draft in Phase 3): `startDraft` for a fresh one, or any `ProjectDraft` as it is.
 */
import type { components } from '$lib/api/schema';
import { rowDay } from '$lib/format';

type S = components['schemas'];
export type ProjectDraft = S['ProjectDraft'];
export type DraftPreview = S['DraftPreview'];
export type DraftIssue = S['DraftIssue'];
export type DraftSuggestion = S['DraftSuggestion'];
export type DraftCandidate = S['DraftCandidate'];
export type DraftPlanRow = S['DraftPlanRow'];
export type DraftMilestone = S['DraftMilestone'];
export type DraftClientPerson = S['DraftClientPerson'];
export type DraftCreated = S['DraftCreated'];

/** A fresh draft: only what the link gave (the helper's Edit link brings a name). Nothing else is
 *  chosen for the person: the company above all starts empty. */
export function startDraft(from: { name?: string | null } = {}): ProjectDraft {
	const name = from.name?.slice(0, 120) ?? '';
	return name ? { name } : {};
}

const blank = (s: string | null | undefined) => !s || s.trim() === '';
export const isBlankPerson = (p: DraftClientPerson) => blank(p.name) && blank(p.contact) && blank(p.phone);

/**
 * What is sent for a draft: the client rows left empty are not sent, and `clientRows[k]` is the
 * screen's row of the k-th one sent (the server's issues name rows by what it was sent).
 */
export function requestOf(d: ProjectDraft): { body: ProjectDraft; clientRows: number[] } {
	const clientRows: number[] = [];
	const people: DraftClientPerson[] = [];
	(d.client_people ?? []).forEach((p, i) => {
		if (isBlankPerson(p)) return;
		clientRows.push(i);
		people.push({
			name: p.name.trim(),
			contact: p.contact.trim(),
			...(p.phone?.trim() ? { phone: p.phone.trim() } : {}),
			...(p.role_id ? { role_id: p.role_id } : {})
		});
	});
	const body: ProjectDraft = { ...d, client_people: people };
	const company = d.company;
	if (!company || (!company.id && blank(company.name))) delete body.company;
	if (body.job_type !== undefined && blank(body.job_type)) delete body.job_type;
	if (body.brief_note !== undefined && blank(body.brief_note)) delete body.brief_note;
	return { body, clientRows };
}

/** Issues or suggestions with their client rows numbered as the screen shows them. */
export function onScreen<T extends { field: string }>(list: T[], clientRows: number[]): T[] {
	return list.map((x) => {
		const m = /^client_people\[(\d+)\](.*)$/.exec(x.field);
		if (!m) return x;
		const row = clientRows[Number(m[1])];
		return row === undefined ? x : { ...x, field: `client_people[${row}]${m[2]}` };
	});
}

/** The same with the plan's rows: `place(k)` is the screen's row of the preview's k-th one. Those about
 *  a row that is not there any more are left out. */
export function onRows<T extends { field: string }>(list: T[], place: (row: number) => number | null): T[] {
	return list.flatMap((x) => {
		const m = /^milestones\[(\d+)\](.*)$/.exec(x.field);
		if (!m) return [x];
		const row = place(Number(m[1]));
		return row === null ? [] : [{ ...x, field: `milestones[${row}]${m[2]}` }];
	});
}

/** Those about `field` itself or a part of it (`milestones[2]` holds `milestones[2].people[0]`). */
export function about<T extends { field: string }>(list: readonly T[], field: string): T[] {
	return list.filter((x) => x.field === field || x.field.startsWith(`${field}.`) || x.field.startsWith(`${field}[`));
}

/** The row an issue or suggestion is about (`milestones[2].people` is 2), if any. */
export function rowOf(field: string): number | null {
	const m = /^milestones\[(\d+)\]/.exec(field);
	return m ? Number(m[1]) : null;
}

// ---- edits -------------------------------------------------------------------------------------

/**
 * The final delivery's own dates, when it has any (a plan described with them), follow the delivery
 * date: one date, never two. One day stays one day.
 */
export function alignDelivery(d: ProjectDraft): ProjectDraft {
	const day = d.delivery_date;
	if (!day || !d.milestones?.some((m) => m.kind === 'delivery' && (m.start || m.end) && m.end !== day)) return d;
	return {
		...d,
		milestones: d.milestones.map((m) => {
			if (m.kind !== 'delivery' || !(m.start || m.end)) return m;
			const start = m.start === m.end ? day : m.start && m.start <= day ? m.start : null;
			return { ...m, start, end: day };
		})
	};
}

/** Another plan template (`null`: none): the plan is the template's again, its people too. */
export function setTemplate(d: ProjectDraft, id: string | null): ProjectDraft {
	const next: ProjectDraft = { ...d, template_id: id };
	delete next.milestones;
	delete next.assignments;
	return next;
}

/**
 * The plan written into the draft, as the preview shows it, so one row's dates can be set and the
 * others still follow the delivery date. The template stays the one chosen.
 */
export function pinPlan(d: ProjectDraft, preview: DraftPreview): ProjectDraft {
	if (d.milestones) return d;
	return {
		...d,
		template_id: d.template_id === undefined ? (preview.template?.id ?? null) : d.template_id,
		milestones: preview.plan.map((r) => ({
			name: r.name,
			kind: r.kind,
			...(r.length_days != null ? { length_days: r.length_days } : {})
		}))
	};
}

/**
 * A row's dates, as the person chose them. The final delivery's day is the delivery date itself
 * (one date, never two).
 */
export function setRowDates(d: ProjectDraft, preview: DraftPreview, row: number, range: { start: string; end: string }): ProjectDraft {
	// The draft's own rows by their place in it: the preview may be a moment behind.
	const r = d.milestones?.[row] ?? preview.plan[row];
	if (!r) return d;
	if (r.kind === 'delivery') return range.end ? { ...d, delivery_date: range.end } : d;
	const next = pinPlan(d, preview);
	const milestones = (next.milestones ?? []).map((m, i) => {
		if (i !== row) return m;
		const out: DraftMilestone = { ...m };
		delete out.start;
		delete out.end;
		if (range.start) out.start = range.start;
		if (range.end) out.end = range.end;
		return out;
	});
	return { ...next, milestones };
}

/**
 * The preview shows the plan the draft now holds: its rows can be edited by their place. Not so
 * for a moment after another template was picked, until its preview arrives.
 */
export function planMatches(d: ProjectDraft, preview: DraftPreview | null): boolean {
	if (!preview) return false;
	if (d.milestones) {
		const shown = preview.plan.filter((r, i) => i < d.milestones!.length || !r.added);
		return shown.length === d.milestones.length && d.milestones.every((m, i) => m.name.trim() === shown[i].name && m.kind === shown[i].kind);
	}
	if (d.template_id === undefined) return true;
	return (d.template_id ?? null) === (preview.template?.id ?? null);
}

/** The row's dates were set by the person (not worked out from the delivery). */
export function rowPinned(d: ProjectDraft, row: number): boolean {
	const m = d.milestones?.[row];
	return !!m && (!!m.start || !!m.end);
}

/** Back to the dates worked out from the delivery. */
export function unpinRow(d: ProjectDraft, row: number): ProjectDraft {
	if (!d.milestones?.[row]) return d;
	return {
		...d,
		milestones: d.milestones.map((m, i) => {
			if (i !== row) return m;
			const out: DraftMilestone = { ...m };
			delete out.start;
			delete out.end;
			return out;
		})
	};
}

/** The studio people the draft puts on a row (the creator, added by the server, is not here). */
export function peopleOn(d: ProjectDraft, row: number): string[] {
	const own = d.milestones?.[row]?.people ?? [];
	const given = (d.assignments ?? []).filter((a) => a.row === row).flatMap((a) => a.people);
	return [...new Set([...own, ...given])];
}

/**
 * The people on a row, replaced. People on a template's plan are kept by their row's place, so the
 * template is named with them (`preview` says which one): the studio's usual template may be
 * another one tomorrow, and their places other milestones.
 */
export function setPeople(d: ProjectDraft, row: number, ids: string[], preview: DraftPreview | null = null): ProjectDraft {
	const assignments = (d.assignments ?? []).filter((a) => a.row !== row);
	const people = [...new Set(ids)];
	if (people.length > 0) assignments.push({ row, people });
	assignments.sort((a, b) => a.row - b.row);
	const next: ProjectDraft = { ...d, assignments };
	if (!d.milestones && d.template_id === undefined && assignments.length > 0 && preview?.template) next.template_id = preview.template.id;
	if (d.milestones?.[row]?.people?.length) {
		next.milestones = d.milestones.map((m, i) => (i === row ? { ...m, people: [] } : m));
	}
	return next;
}

// ---- the person's own plan: rows renamed, added, removed and moved

/** The kinds a milestone may be made; the final delivery is there already, once. */
export const ROW_KINDS = ['review', 'internal'] as const;
/** The most milestones a plan holds (the server's limit). */
export const MAX_ROWS = 60;

/**
 * What changing the plan's rows makes: the draft, and for each row of it the row it was before
 * (`null`: a new one), so what the screen keeps beside the rows goes where they go.
 */
export interface PlanEdit {
	draft: ProjectDraft;
	order: (number | null)[];
}

/**
 * The plan as the draft's own rows, each holding its people, so nobody is left on another row when
 * one is added, removed or moved. The final delivery the server adds becomes a row too.
 */
export function ownPlan(d: ProjectDraft, preview: DraftPreview | null): ProjectDraft {
	const pinned = d.milestones ? d : preview ? pinPlan(d, preview) : { ...d, milestones: [] };
	const rows = [...(pinned.milestones ?? [])];
	if (!rows.some((m) => m.kind === 'delivery')) {
		const last = preview?.plan.find((r) => r.added);
		if (last || (pinned.assignments ?? []).some((a) => a.row === rows.length)) rows.push({ name: last?.name ?? 'Final delivery', kind: 'delivery' });
	}
	const next: ProjectDraft = {
		...pinned,
		milestones: rows.map((m, i) => {
			const { people: _, ...rest } = m;
			const people = peopleOn(pinned, i);
			return people.length > 0 ? { ...rest, people } : rest;
		})
	};
	delete next.assignments;
	return next;
}

const inOrder = (d: ProjectDraft): (number | null)[] => (d.milestones ?? []).map((_, i) => i);

/** A row of the plan renamed, or its kind changed (never to or from the final delivery). */
export function changeRow(d: ProjectDraft, preview: DraftPreview | null, row: number, part: { name?: string; kind?: DraftMilestone['kind'] }): PlanEdit {
	const own = ownPlan(d, preview);
	const milestones = (own.milestones ?? []).map((m, i) => {
		if (i !== row) return m;
		const kind = part.kind === undefined || m.kind === 'delivery' || part.kind === 'delivery' ? m.kind : part.kind;
		return { ...m, name: part.name ?? m.name, kind };
	});
	return { draft: { ...own, milestones }, order: inOrder(own) };
}

/** Where the plan ends for other milestones: the final delivery's place. */
const lastPlace = (rows: DraftMilestone[]) => {
	const at = rows.findIndex((m) => m.kind === 'delivery');
	return at < 0 ? rows.length : at;
};

/** A new milestone at `at` (the end, before the final delivery, when left out). Its dates are worked out like the others. */
export function addRow(d: ProjectDraft, preview: DraftPreview | null, at?: number): PlanEdit & { row: number } {
	const own = ownPlan(d, preview);
	const milestones = [...(own.milestones ?? [])];
	const order = inOrder(own);
	const last = lastPlace(milestones);
	const row = Math.max(0, Math.min(at ?? last, last));
	milestones.splice(row, 0, { name: '', kind: 'internal' });
	order.splice(row, 0, null);
	return { draft: { ...own, milestones }, order, row };
}

/** A milestone taken out, with its people and dates. The final delivery stays. */
export function removeRow(d: ProjectDraft, preview: DraftPreview | null, row: number): PlanEdit {
	const own = ownPlan(d, preview);
	const stays = (_: unknown, i: number) => i !== row || own.milestones?.[row]?.kind === 'delivery';
	return { draft: { ...own, milestones: (own.milestones ?? []).filter(stays) }, order: inOrder(own).filter(stays) };
}

/** A milestone one place up or down, never past the final delivery. */
export function moveRow(d: ProjectDraft, preview: DraftPreview | null, row: number, by: -1 | 1): PlanEdit {
	const own = ownPlan(d, preview);
	const milestones = [...(own.milestones ?? [])];
	const order = inOrder(own);
	const to = row + by;
	if (row >= 0 && row < lastPlace(milestones) && to >= 0 && to < lastPlace(milestones)) {
		for (const list of [milestones, order] as unknown[][]) [list[row], list[to]] = [list[to], list[row]];
	}
	return { draft: { ...own, milestones }, order };
}

/** The plan came from a template and its milestones are not the template's any more: the template's id. */
export function changedFrom(d: ProjectDraft, preview: DraftPreview | null): string | null {
	return d.milestones && d.template_id && preview && !preview.template ? d.template_id : null;
}

/** The plan holds something picking a template would clear: milestones, dates or people of the person's own. */
export function planEdited(d: ProjectDraft, preview: DraftPreview | null): boolean {
	const ms = d.milestones ?? [];
	if ((d.assignments ?? []).some((a) => a.people.length > 0) || ms.some((m) => m.start || m.end || (m.people?.length ?? 0) > 0)) return true;
	// A row just renamed or added counts before the preview says so.
	if (!d.milestones || (preview?.template && planMatches(d, preview))) return false;
	// Not a template's rows: their own, unless all there is is the final delivery every plan ends with.
	return !!d.template_id || ms.some((m) => m.kind !== 'delivery' || m.name.trim() !== 'Final delivery');
}

/** A suggestion taken: the draft it makes. */
export function accept(d: ProjectDraft, s: DraftSuggestion, preview: DraftPreview | null = null): ProjectDraft {
	switch (s.code) {
		case 'use_template':
			return s.template_id ? setTemplate(d, s.template_id) : d;
		case 'assign': {
			const row = rowOf(s.field);
			return row === null || !s.user_id ? d : setPeople(d, row, [...peopleOn(d, row), s.user_id], preview);
		}
		case 'later_delivery':
		case 'working_delivery':
			return s.date ? { ...d, delivery_date: s.date } : d;
		case 'use_company':
			return s.company_id ? { ...d, company: { id: s.company_id } } : d;
		default:
			return d;
	}
}

// ---- words ------------------------------------------------------------------------------------

const firstName = (name: string | null | undefined) => (name ?? '').trim().split(/\s+/)[0] || 'them';
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** The button that takes a suggestion. */
export function suggestionLabel(s: DraftSuggestion, today?: string): string {
	switch (s.code) {
		case 'use_template':
			return `Use ${s.name ?? 'the usual plan template'}`;
		case 'assign':
			return `Put ${firstName(s.name)} on it`;
		case 'later_delivery':
		case 'working_delivery':
			return s.date ? `Deliver on ${rowDay(s.date, today)}` : 'Choose another day';
		case 'use_company': {
			// Same-named prospects are told apart by where they are, or their website.
			const where = s.location || s.website;
			return `Use ${s.name ?? 'that company'}${where ? ` (${where})` : ''}`;
		}
		default:
			return 'Use this';
	}
}

/** What a person's free days look like inside a suggestion ("free", "busy 2 days"). */
export function suggestionNote(s: DraftSuggestion): string {
	if (s.code !== 'assign' || s.days == null) return '';
	return s.days === 0 ? 'free' : `busy ${plural(s.days, 'day')}`;
}

const NOT_ALLOWED: Record<string, string> = {
	share_by: 'You may not change who shares with the client.',
	qc_required: 'You may not change QC.',
	milestones: 'You may not change the plan.',
	client_people: 'You may not invite people at the client.'
};

/** One sentence for a problem the preview or Create found. */
export function issueText(i: DraftIssue, today?: string): string {
	const who = i.name ?? 'Someone';
	switch (i.code) {
		case 'required':
			return i.field === 'company' ? 'Type the client’s name.' : i.field === 'name' ? 'Enter a project name.' : 'Choose the delivery date.';
		case 'unknown_company':
			return 'That company is not in your list any more. Pick it again or type a new name.';
		case 'company_needed':
			return 'Pick a company from the list, or type a new name.';
		case 'company_ambiguous':
			return `${plural(i.days ?? 2, 'company', 'companies')} in sales are called ${i.name ?? 'that'}: pick the one this is for.`;
		case 'unknown_helper_draft':
			return 'The helper’s draft this came from is not yours to use. Create it as your own instead.';
		case 'draft_used':
			return 'The helper’s draft this came from has already made a project. Create this as a new one of your own, or open that project.';
		case 'draft_expired':
			return 'The helper’s draft this came from has expired. Create it as your own instead.';
		case 'invalid_name':
			return 'Keep the name under 120 characters, on one line.';
		case 'invalid_code':
		case 'code_taken':
			return 'That project code is taken.';
		case 'invalid_round_limit':
			return 'Enter a whole number from 0 to 20.';
		case 'invalid_round_mode':
			return 'Choose how the rounds are counted.';
		case 'invalid_send_mode':
		case 'invalid_share_by':
			return 'Choose one of the options.';
		case 'invalid_job_type':
			return 'Keep the kind of project under 60 characters.';
		case 'invalid_website':
		case 'invalid_location':
		case 'invalid_country':
			return 'The company’s details could not be used.';
		case 'unknown_template':
			return 'That plan template is gone. Pick another one.';
		case 'too_many_milestones':
			return 'A plan holds at most 60 milestones.';
		case 'invalid_length':
		case 'invalid_date':
			return 'Choose a day within the next few years.';
		case 'bad_dates':
			return 'It ends before it starts.';
		case 'delivery_exists':
			return 'The plan has its final delivery already.';
		case 'delivery_mismatch':
			return 'The final delivery is on the delivery date.';
		case 'invalid_assignee':
			return 'Someone chosen can no longer be given work. Choose again.';
		case 'too_many_assignees':
			return 'Too many people on one milestone.';
		case 'not_allowed':
			return NOT_ALLOWED[i.field] ?? (i.field.includes('people') ? 'You may not give work to others.' : 'You may not change this.');
		case 'invalid_display_name':
			return "Enter the person's name.";
		case 'invalid_identifier':
			return 'Enter a real email address, like name@company.com.';
		case 'invalid_phone':
			return 'Enter a real WhatsApp number with the country code, or leave it empty.';
		case 'workspace_address':
			return 'That is a studio address. Use their own.';
		case 'unknown_role':
		case 'role_side_mismatch':
			return 'Choose a role at the client.';
		case 'duplicate_client_person':
			return 'This person is on the list twice.';
		case 'too_many_client_people':
			return 'Invite at most 10 people here. Add more under Team later.';
		case 'invalid_brief_note':
			return 'Keep the note under 2,000 characters.';
		case 'is_staff':
			return 'This person works at the studio.';
		case 'belongs_to_other_company':
			return 'This person belongs to another company.';
		case 'company_prospect':
			return `${i.name ?? 'This company'} is a prospect in sales. It becomes a client when you create the project.`;
		case 'company_similar':
			return `${i.name ?? 'Another company'} looks like the same company.`;
		case 'delivery_in_past':
			return 'This day has passed.';
		case 'delivery_too_soon':
			return `Only ${plural(i.days ?? 0, 'working day')} until then: too few for this plan.`;
		case 'delivery_not_working_day':
			return 'This is not a working day.';
		case 'starts_in_past':
			return 'It starts before today.';
		case 'after_delivery':
			return 'It ends after the delivery.';
		case 'nobody_on_milestone':
			return 'Nobody is on it yet.';
		case 'person_busy':
			return `${who} is busy elsewhere on ${plural(i.days ?? 0, 'day')} of it.`;
		case 'access_ends_first':
			return `${who}’s access ends ${i.date ? rowDay(i.date, today) : 'before it'}, before this ends.`;
		case 'no_client_person':
			return 'Nobody at the client yet. You can invite them later under Team.';
		default:
			return i.blocking ? 'This part needs a change.' : '';
	}
}

/** A person's line in the people picker for one milestone: role, a freelancer's last day, how busy. */
export function candidateHint(c: DraftCandidate, row: number, rowStart: string | null | undefined, today?: string): string {
	const parts: string[] = [];
	if (c.role_name) parts.push(c.role_name);
	if (c.freelancer) parts.push(c.access_ends_on ? `freelancer until ${rowDay(c.access_ends_on, today)}` : 'freelancer');
	const busy = c.busy_days[row] ?? 0;
	const free = c.free_from[row];
	// How busy is said only when the server read it (a plan of years is not looked over).
	if (rowStart && c.busy_days.length > 0) {
		if (busy === 0) parts.push('free');
		else if (!free) parts.push('busy throughout');
		else if (free !== rowStart) parts.push(`free from ${rowDay(free, today)}`);
		else parts.push(`busy ${plural(busy, 'day')}`);
	}
	return parts.join(' · ');
}

/** The settings as one short line each, in the order the screen lists them. */
/** "3 review rounds included" (shared across the project) or "2 review rounds on each review milestone". */
export function roundsSetting(limit: number, mode?: string | null): string {
	if (mode === 'milestone') return limit === 0 ? 'No review rounds on any review milestone' : `${plural(limit, 'review round')} on each review milestone`;
	return limit === 0 ? 'No review rounds included' : `${plural(limit, 'review round')} included`;
}

export function settingsLines(s: DraftPreview['settings']): { key: string; text: string }[] {
	return [
		{ key: 'round_limit', text: roundsSetting(s.round_limit, s.round_mode) },
		{ key: 'feedback_send_mode', text: s.feedback_send_mode === 'client_lead_only' ? 'Only client leads send feedback' : 'Anyone at the client sends feedback' },
		{ key: 'share_by', text: s.share_by === 'lead' ? 'The Lead Artist shares versions' : 'Artists share their own versions' },
		{ key: 'qc_required', text: s.qc_required ? 'QC by a colleague first' : 'QC optional' },
		...(s.job_type ? [{ key: 'job_type', text: s.job_type }] : [])
	];
}

/** "3 Feb" or "Mon 1 Feb to Fri 12 Feb" for a row. */
export function rowDates(r: Pick<DraftPlanRow, 'start' | 'end'>, today?: string): string {
	if (!r.start || !r.end) return '';
	return r.start === r.end ? rowDay(r.start, today) : `${rowDay(r.start, today)} to ${rowDay(r.end, today)}`;
}

/** The essentials still missing, said beside Create before it is pressed. */
export function stillNeeded(d: ProjectDraft): string[] {
	return [
		!d.company || (!d.company.id && blank(d.company.name)) ? 'a client' : '',
		blank(d.name) ? 'a project name' : '',
		d.delivery_date ? '' : 'a delivery date',
		d.milestones?.some((m) => blank(m.name)) ? 'a name for each milestone' : ''
	].filter(Boolean);
}
