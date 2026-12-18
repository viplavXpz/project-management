/**
 * Two writers of one draft: the person on the Create screen, and the helper or another tab. Both
 * started from the same stored draft (`base`); this puts both sides' changes together, part by
 * part. Where both changed the same part, what is on the screen stays and the part is named, so
 * the page can say so: nothing goes in silence. Pure, so the unit tests run it in Node.
 */
import { isBlankPerson, peopleOn, requestOf, type DraftClientPerson, type DraftMilestone, type ProjectDraft } from './draft';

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

/** `mine` (the screen) and `theirs` (what is stored now), both made from `base`. */
export function mergeDrafts(base: ProjectDraft, mine: ProjectDraft, theirs: ProjectDraft): Merged {
	const [b, m, t] = [base, mine, theirs] as Record<string, unknown>[];
	const out: Record<string, unknown> = {};
	const kept: string[] = [];
	for (const key of new Set([...Object.keys(b), ...Object.keys(m), ...Object.keys(t)])) {
		if (LISTS.has(key)) continue;
		const side = same(m[key], b[key], key) ? t : m;
		if (side === m && !same(t[key], b[key], key) && !same(m[key], t[key], key)) kept.push(key);
		if (side[key] !== undefined) out[key] = side[key];
	}
	const people = mergePeople(base.client_people ?? [], mine.client_people ?? [], theirs.client_people ?? []);
	if (people.length > 0) out.client_people = people;
	const plan = mergePlan(base, mine, theirs);
	Object.assign(out, plan.draft);
	return { draft: out as ProjectDraft, kept: [...kept, ...plan.kept] };
}

/** Both sides' people at the client: the screen's, and those the other side added. */
function mergePeople(base: DraftClientPerson[], mine: DraftClientPerson[], theirs: DraftClientPerson[]): DraftClientPerson[] {
	if (same(mine, base)) return theirs;
	if (same(theirs, base) || same(mine, theirs)) return mine;
	const who = (p: DraftClientPerson) => p.name.trim().toLowerCase();
	const find = (list: DraftClientPerson[], p: DraftClientPerson) => list.find((x) => who(x) === who(p));
	// Each of mine, with the other side's change to them when I made none; one they removed goes.
	const out = mine.flatMap((p) => {
		const before = find(base, p);
		const there = find(theirs, p);
		if (!before || !same(p, before)) return [p];
		return there ? [there] : [];
	});
	for (const p of theirs) if (!isBlankPerson(p) && !find(base, p) && !find(out, p)) out.push(p);
	return out;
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

function mergePlan(base: ProjectDraft, mine: ProjectDraft, theirs: ProjectDraft): Merged {
	if (samePlan(mine, base)) return { draft: planOf(theirs), kept: [] };
	if (samePlan(theirs, base) || samePlan(mine, theirs)) return { draft: planOf(mine), kept: [] };
	const conflict: Merged = { draft: planOf(mine), kept: ['milestones'] };
	// The same milestones on both sides (a plan still the template's has no rows of its own): each
	// row's dates and people are put together.
	const shape = (d: ProjectDraft) => d.milestones && JSON.stringify(d.milestones.map((m) => [m.name.trim(), m.kind]));
	const shapes = new Set([base, mine, theirs].map(shape).filter(Boolean));
	const templates = new Set([base, mine, theirs].map((d) => d.template_id).filter((x) => x !== undefined));
	if (shapes.size > 1 || templates.size > 1) return conflict;
	let clash = false;
	const pick = <T>(b: T, m: T, t: T): T => {
		if (same(m, b)) return t;
		if (!same(t, b) && !same(m, t)) clash = true;
		return m;
	};
	const sides = [base, mine, theirs] as const;
	const rows = (mine.milestones ?? theirs.milestones ?? base.milestones)?.map((row, i): DraftMilestone => {
		const dates = sides.map((d) => ({ start: d.milestones?.[i]?.start, end: d.milestones?.[i]?.end }));
		const { start, end } = pick(dates[0], dates[1], dates[2]);
		return { name: row.name, kind: row.kind, ...(row.length_days != null ? { length_days: row.length_days } : {}), ...(start ? { start } : {}), ...(end ? { end } : {}) };
	});
	const count = Math.max(rows?.length ?? 0, ...sides.map((d) => peopleByRow(d).length));
	const assignments = Array.from({ length: count }, (_, i) => {
		const [b, m, t] = sides.map((d) => [...peopleOn(d, i)].sort());
		return { row: i, people: pick(b, m, t) };
	}).filter((a) => a.people.length > 0);
	const template = [mine, theirs, base].map((d) => d.template_id).find((x) => x !== undefined);
	return {
		draft: {
			...(template !== undefined ? { template_id: template } : {}),
			...(rows ? { milestones: rows } : {}),
			...(assignments.length > 0 ? { assignments } : {})
		},
		kept: clash ? ['milestones'] : []
	};
}
