/** The plan table's rows and what one save sends (`PUT …/plan/table`): only what changed. */
import type { components } from '$lib/api/schema';
import type { MilestoneKind, StudioMilestone } from '$lib/project/types';

export interface TableRow {
	/** Stable while the table is open. */
	key: string;
	/** Absent: a new milestone. */
	id?: string;
	name: string;
	kind: MilestoneKind;
	start: string;
	end: string;
	people: string[];
	/** A date field was used: template dates then count as set. */
	touched: boolean;
}
type Body = components['schemas']['PlanTableBody'];

const same = (a: string[], b: string[]) => a.length === b.length && [...a].sort().join() === [...b].sort().join();
const peopleOf = (m: StudioMilestone) => (m.assignees ?? []).map((a) => a.user_id);

export const fromMilestones = (list: StudioMilestone[]): TableRow[] =>
	list.map((m) => ({
		key: m.id,
		id: m.id,
		name: m.name,
		kind: m.kind as MilestoneKind,
		start: m.planned_start,
		end: m.planned_end,
		people: peopleOf(m),
		touched: false
	}));

let added = 0;
/** A new row goes before the final delivery, starting where the row above it ends. */
export function addRow(rows: TableRow[]): TableRow[] {
	const at = rows.findIndex((r) => r.kind === 'delivery');
	const where = at < 0 ? rows.length : at;
	const day = rows[where - 1]?.end ?? rows[where]?.start ?? '';
	const row: TableRow = { key: `new-${++added}`, name: '', kind: at < 0 && rows.length > 0 ? 'delivery' : 'review', start: day, end: day, people: [], touched: true };
	return [...rows.slice(0, where), row, ...rows.slice(where)];
}

function changeOf(r: TableRow, m: StudioMilestone) {
	const dates = r.start !== m.planned_start || r.end !== m.planned_end || (m.dates_placeholder && r.touched);
	return { name: r.name.trim() !== m.name, kind: r.kind !== m.kind, dates, people: !same(r.people, peopleOf(m)) };
}

export function payloadOf(rows: TableRow[], removed: string[], before: StudioMilestone[]): Pick<Body, 'rows' | 'remove'> {
	return {
		rows: rows.map((r) => {
			const m = before.find((x) => x.id === r.id);
			if (!m) {
				return {
					name: r.name.trim(),
					kind: r.kind,
					planned_start: r.start,
					planned_end: r.end,
					...(r.people.length > 0 ? { user_ids: r.people } : {})
				};
			}
			const c = changeOf(r, m);
			return {
				id: m.id,
				...(c.name ? { name: r.name.trim() } : {}),
				...(c.kind ? { kind: r.kind } : {}),
				...(c.dates
					? {
							planned_start: r.start,
							planned_end: r.end,
							expected: { planned_start: m.planned_start, planned_end: m.planned_end }
						}
					: {}),
				...(c.people ? { user_ids: r.people } : {})
			};
		}),
		remove: removed
	};
}

/**
 * An end date after the one agreed with the client never moves by itself: it is a question to the
 * client, here as in the milestone's row and its side panel.
 */
export function pastAgreed(end: string, agreed: string | null | undefined): boolean {
	return !!agreed && end > agreed;
}

export function isDirty(rows: TableRow[], removed: string[], before: StudioMilestone[]): boolean {
	if (removed.length > 0 || rows.length !== before.length) return true;
	return rows.some((r, i) => {
		const m = before[i];
		if (r.id !== m.id) return true;
		const c = changeOf(r, m);
		return c.name || c.kind || c.dates || c.people;
	});
}

/** Whether the client sees any of it, and whether a milestone joins or leaves their plan. */
export function shownToClient(rows: TableRow[], removed: string[], before: StudioMilestone[]): { shown: boolean; joins: boolean } {
	const facing = (kind: string) => kind !== 'internal';
	const was = before.filter((m) => facing(m.kind));
	const is = rows.filter((r) => facing(r.kind));
	const joins = was.some((m) => removed.includes(m.id)) || is.some((r) => !was.some((m) => m.id === r.id)) || was.some((m) => !is.some((r) => r.id === m.id));
	const order = was.map((m) => m.id).join() !== is.map((r) => r.id ?? r.key).join();
	const edited = is.some((r) => {
		const m = was.find((x) => x.id === r.id);
		if (!m) return true;
		const c = changeOf(r, m);
		return c.name || c.kind || c.dates;
	});
	return { shown: joins || order || edited, joins };
}
