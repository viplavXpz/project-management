/**
 * Two writers of one draft: the person on the Create screen, and the helper or another tab. Both
 * started from the same stored draft (`base`); this puts both sides' changes together, part by
 * part. Where both changed the same part, what is on the screen stays and the part is named, so
 * the page can say so: nothing goes in silence. Pure, so the unit tests run it in Node.
 */
import { alignDelivery, isBlankPerson, peopleOn, requestOf, type DraftClientPerson, type DraftMilestone, type DraftPlanRow, type ProjectDraft } from './draft';

/** A draft as it is stored: what Create would send, without the stored draft's own id. */
export function storable(d: ProjectDraft): ProjectDraft {
	const { helper_draft_id: _, ...body } = requestOf(d).body;
	return body;
}

/** A value with what means nothing left out (missing, null, empty), and keys in one order. */
function plain(v: unknown, key = ''): unknown {
	// No template is a choice; a template left out is the usual one.
	if (v === null) return key === 'template_id' ? null : undefined;
	if (typeof v === 'string') return v.trim() === '' ? undefined : v.trim();
	if (Array.isArray(v)) return v.length === 0 ? undefined : v.map((x) => plain(x) ?? null);
	if (typeof v !== 'object') return v;
	const entries = Object.entries(v as Record<string, unknown>)
		.map(([k, x]) => [k, plain(x, k)] as const)
		.filter(([, x]) => x !== undefined)
		.sort(([a], [b]) => (a < b ? -1 : 1));
	return entries.length === 0 ? undefined : Object.fromEntries(entries);
}

/** The same in what they hold. `key`: the draft's field the two are, when they are one. */
export function same(a: unknown, b: unknown, key = ''): boolean {
	return JSON.stringify(plain(a, key)) === JSON.stringify(plain(b, key));
}

export interface Merged {
	draft: ProjectDraft;
	/** The parts both sides changed: the screen's stayed. */
	kept: string[];
}

const PLAN = ['template_id', 'milestones', 'assignments'] as const;
const LISTS = new Set<string>([...PLAN, 'client_people', 'helper_draft_id']);

/** The plan of a draft that is still its template's: the draft holds no rows, only people by their place. */
export interface TemplateRows {
	/** The template (null: none, only the final delivery). */
	id: string | null;
	rows: Pick<DraftPlanRow, 'name' | 'kind' | 'length_days'>[];
}

/**
 * `mine` (the screen) and `theirs` (what is stored now), both made from `base`. `templateRows`
 * gives the milestones of a side whose plan is its template's (null: not known).
 */
export function mergeDrafts(base: ProjectDraft, mine: ProjectDraft, theirs: ProjectDraft, templateRows: (d: ProjectDraft) => TemplateRows | null = () => null): Merged {
	const [b, m, t] = [base, mine, theirs] as Record<string, unknown>[];
	const out: Record<string, unknown> = {};
	const kept: string[] = [];
	for (const key of new Set([...Object.keys(b), ...Object.keys(m), ...Object.keys(t)])) {
		if (LISTS.has(key)) continue;
		// The same on both sides is the screen's as it is typed, its spaces too.
		const alike = same(m[key], t[key], key);
		const side = !alike && same(m[key], b[key], key) ? t : m;
		if (side === m && !alike && !same(t[key], b[key], key)) kept.push(key);
		if (side[key] !== undefined) out[key] = side[key];
	}
	const people = mergePeople(base.client_people ?? [], mine.client_people ?? [], theirs.client_people ?? []);
	if (people.list.length > 0) out.client_people = people.list;
	if (people.clash) kept.push('client_people');
	const plan = mergePlan(base, mine, theirs, templateRows);
	Object.assign(out, plan.draft);
	return { draft: alignDelivery(out as ProjectDraft), kept: [...kept, ...plan.kept] };
}

/** Both sides' people at the client: the screen's, and those the other side added. */
function mergePeople(base: DraftClientPerson[], mine: DraftClientPerson[], theirs: DraftClientPerson[]): { list: DraftClientPerson[]; clash: boolean } {
	if (same(mine, theirs)) return { list: mine, clash: false };
	if (same(mine, base)) return { list: theirs, clash: false };
	if (same(theirs, base)) return { list: mine, clash: false };
	const who = (p: DraftClientPerson) => p.name.trim().toLowerCase();
	const find = (list: DraftClientPerson[], p: DraftClientPerson) => list.find((x) => who(x) === who(p));
	let clash = false;
	// Each of mine, with the other side's change to them when I made none; one they removed goes.
	const list = mine.flatMap((p) => {
		const before = find(base, p);
		const there = find(theirs, p);
		if (before && same(p, before)) return there ? [there] : [];
		// Mine is new or changed: it stays, over another change to the same person.
		if (before ? !same(there, before) && !same(there, p) : there && !same(there, p)) clash = true;
		return [p];
	});
	for (const p of theirs) {
		if (isBlankPerson(p) || find(list, p)) continue;
		const before = find(base, p);
		if (!before) list.push(p);
		// Taken out (or renamed) here, changed there.
		else if (!same(p, before) && !find(mine, p)) clash = true;
	}
	return { list, clash };
}

const planOf = (d: ProjectDraft): ProjectDraft => {
	const out: ProjectDraft = {};
	if (d.template_id !== undefined) out.template_id = d.template_id;
	if (d.milestones) out.milestones = d.milestones;
	if (d.assignments?.length) out.assignments = d.assignments;
	return out;
};

/** What a plan says, wherever its people are kept. */
const planSays = (d: ProjectDraft) => ({
	template_id: d.template_id,
	rows: d.milestones?.map(({ people: _, ...m }) => m),
	people: peopleByRow(d)
});
const samePlan = (a: ProjectDraft, b: ProjectDraft) =>
	same(a.template_id, b.template_id, 'template_id') && same(planSays(a).rows, planSays(b).rows) && same(planSays(a).people, planSays(b).people);

function peopleByRow(d: ProjectDraft): string[][] {
	const count = Math.max(d.milestones?.length ?? 0, ...(d.assignments ?? []).map((a) => a.row + 1));
	const rows = Array.from({ length: count }, (_, i) => [...peopleOn(d, i)].sort());
	while (rows.length > 0 && rows[rows.length - 1].length === 0) rows.pop();
	return rows;
}

/** A milestone with everything that is its own. */
interface Row {
	name: string;
	kind: DraftMilestone['kind'];
	length_days?: number | null;
	dates: { start?: string | null; end?: string | null };
	people: string[];
}
const keyOf = (r: { name: string; kind: string }) => JSON.stringify([r.name.trim().toLowerCase(), r.kind]);

/** A plan as milestones that hold their own people; null when its rows are a template's we do not know. */
function rowsOf(d: ProjectDraft, templateRows: (d: ProjectDraft) => TemplateRows | null): Row[] | null {
	const rows: (DraftMilestone | TemplateRows['rows'][number])[] | undefined = d.milestones ?? templateRows(d)?.rows;
	if (!rows) return null;
	const own = rows.map((r, i): Row => {
		const m = d.milestones ? (r as DraftMilestone) : null;
		return { name: r.name, kind: r.kind, length_days: r.length_days, dates: { start: m?.start, end: m?.end }, people: [...peopleOn(d, i)].sort() };
	});
	// The final delivery the server adds has a place after the draft's own rows.
	const last = peopleOn(d, rows.length);
	if (d.milestones && last.length > 0 && !rows.some((r) => r.kind === 'delivery')) own.push({ name: 'Final delivery', kind: 'delivery', dates: {}, people: [...last].sort() });
	return own;
}

/**
 * Both plans changed. When at most one side changed which milestones there are (or their order),
 * the other side's dates and people go to the same milestones there, found by name and never by
 * place. Otherwise the screen's plan stays, and it is said.
 */
function mergePlan(base: ProjectDraft, mine: ProjectDraft, theirs: ProjectDraft, templateRows: (d: ProjectDraft) => TemplateRows | null): Merged {
	if (samePlan(mine, base)) return { draft: planOf(theirs), kept: [] };
	if (samePlan(theirs, base) || samePlan(mine, theirs)) return { draft: planOf(mine), kept: [] };
	const conflict: Merged = { draft: planOf(mine), kept: ['milestones'] };
	const [b, m, t] = [base, mine, theirs].map((d) => rowsOf(d, templateRows));
	if (!b || !m || !t) return conflict;
	const shape = (rows: Row[]) => rows.map(keyOf).join();
	const restructured = shape(t) !== shape(b);
	if (restructured && shape(m) !== shape(b) && shape(m) !== shape(t)) return conflict;
	// The side whose milestones stand, and the one whose dates and people go onto them.
	const [stands, other] = shape(m) === shape(b) ? [t, m] : [m, t];
	const sideOf = stands === t ? theirs : mine;
	const one = (rows: Row[], key: string) => {
		const found = rows.filter((r) => keyOf(r) === key);
		return found.length === 1 ? found[0] : null;
	};
	let clash = false;
	const rows = stands.map((r) => ({ ...r }));
	for (const [i, o] of other.entries()) {
		// The same milestones on every side are told apart by their place; else by a name only one has.
		const aligned = shape(stands) === shape(other) && shape(b) === shape(other);
		const before = aligned ? b[i] : one(b, keyOf(o));
		const here = aligned ? rows[i] : one(other, keyOf(o)) && one(rows, keyOf(o));
		for (const part of ['dates', 'people'] as const) {
			const was = before ? before[part] : part === 'dates' ? {} : [];
			if (same(o[part], was)) continue;
			// Changed on a milestone the other side does not have: the screen's plan is kept whole.
			if (!here) {
				if (other === m) return conflict;
				clash = true;
			} else if (!same(here[part], was) && !same(here[part], o[part])) {
				clash = true;
				if (other === m) Object.assign(here, { [part]: o[part] });
			} else Object.assign(here, { [part]: o[part] });
		}
	}
	// The template the rows came from, never the other side's: people are kept by their place in it.
	const template = sideOf.template_id !== undefined || sideOf.milestones ? sideOf.template_id : templateRows(sideOf)?.id;
	const kept = clash ? ['milestones'] : [];
	const named = template !== undefined ? { template_id: template } : {};
	if (!sideOf.milestones && !rows.some((r) => r.dates.start || r.dates.end)) {
		const assignments = rows.flatMap((r, row) => (r.people.length > 0 ? [{ row, people: r.people }] : []));
		return { draft: { ...named, ...(assignments.length > 0 ? { assignments } : {}) }, kept };
	}
	const milestones = rows.map(
		(r): DraftMilestone => ({
			name: r.name,
			kind: r.kind,
			...(r.length_days != null ? { length_days: r.length_days } : {}),
			...(r.dates.start ? { start: r.dates.start } : {}),
			...(r.dates.end ? { end: r.dates.end } : {}),
			...(r.people.length > 0 ? { people: r.people } : {})
		})
	);
	return { draft: { ...named, milestones }, kept };
}
