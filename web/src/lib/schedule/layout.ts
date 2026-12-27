/**
 * What the timeline draws (Plan 5 D2), from one window of the schedule API: rows by person or
 * by project, the bars in each row stacked into lanes, and the Unassigned tray. Pure: the
 * components only position what this returns.
 *
 * - By person: a person's open and finished tasks, and the milestones without tasks assigned to
 *   them whole. A milestone with tasks is never someone's work itself: only its tasks show.
 * - By project: a milestone with tasks is a thin band with its tasks beneath it; one without
 *   tasks is a bar.
 * - The tray: open milestones without tasks and without assignees, and open unassigned tasks,
 *   grouped by project.
 * - Finished work is drawn muted and is never editable here; "Hide finished" leaves it out.
 */
import { viaPhrase } from '$lib/project/history';
import { dayFromNumber, dayNumber, formatDay, isWorking, longDay, rangeLabel } from './dates';
import type {
	ScheduleAgreedHow,
	ScheduleMilestone,
	SchedulePendingChange,
	ScheduleTask,
	ScheduleView,
	ViewMode
} from './types';

/** Height of one lane of bars, and the padding of a row (pixels). */
export const LANE_HEIGHT = 30;
export const ROW_PADDING = 12;
/** A strip under the bars of a row with double-booked stretches: their text sits there, not on the bars. */
export const DOUBLE_STRIP = 12;
/** A project row's name column holds its name, a health pill and who has the turn. */
export const PROJECT_ROW_MIN = 68;
/** One line of a person's name column (name, freelancer note, double-booked note) and its padding. */
const NAME_LINE = 18;
// The name cell's padding (4 px above and below) plus 4 px of air, so a second line never touches the rule.
const NAME_PAD = 12;

export type BarKind = 'milestone' | 'task' | 'band';

export interface BarModel {
	/** Unique within its row. */
	key: string;
	kind: BarKind;
	id: string;
	projectId: string;
	projectName: string;
	milestoneId: string;
	/** The milestone's name, for a task. */
	milestoneName?: string;
	milestoneKind: ScheduleMilestone['kind'];
	name: string;
	start: string;
	end: string;
	startN: number;
	endN: number;
	status: ScheduleMilestone['status'];
	done: boolean;
	editable: boolean;
	/** May also be given to someone else (the server says: `task.assign`, no tasks). */
	canAssign: boolean;
	/** A task may also grow its milestone (`milestone.edit`); else a drag stays inside `within`. */
	canStretch?: boolean;
	within?: { start: string; end: string };
	/** Whole-milestone assignees, or the task's one assignee (ids). */
	people: string[];
	agreedDate?: string;
	agreedHow?: ScheduleAgreedHow;
	pendingChange?: SchedulePendingChange;
	datesPlaceholder: boolean;
	doubleBooked: boolean;
	/** By person: a freelancer's job that runs past the day their access ends (the studio must act). */
	pastAccess?: boolean;
	lane: number;
	/** The full accessible name. */
	label: string;
}

export interface RowModel {
	key: string;
	kind: ViewMode;
	id: string;
	label: string;
	bars: BarModel[];
	lanes: number;
	height: number;
	/** By person: this person's double-booked intervals. */
	overbooked: { start: string; end: string }[];
	/** By person: when they are busy on projects the viewer cannot see (days only). */
	busy?: { start: string; end: string }[];
	isFreelancer?: boolean;
	accessEndsOn?: string;
	/** By person: how many open jobs run past the freelancer's access end. */
	pastAccess?: number;
}

export interface TrayGroup {
	projectId: string;
	name: string;
	items: BarModel[];
}

export interface Layout {
	rows: RowModel[];
	tray: TrayGroup[];
}

interface Laned {
	startN: number;
	endN: number;
	lane: number;
}

/** Give each bar the first lane free on its days (by start, then end); answers the lane count. */
export function stackLanes(bars: Laned[], firstLane = 0): number {
	const order = bars.map((_, i) => i).sort((a, b) => bars[a].startN - bars[b].startN || bars[a].endN - bars[b].endN);
	const laneEnds: number[] = [];
	for (const i of order) {
		const b = bars[i];
		let lane = laneEnds.findIndex((end) => end < b.startN);
		if (lane === -1) {
			lane = laneEnds.length;
			laneEnds.push(b.endN);
		} else {
			laneEnds[lane] = b.endN;
		}
		b.lane = firstLane + lane;
	}
	return laneEnds.length;
}

const KIND_WORD: Record<ScheduleMilestone['kind'], string> = {
	internal: 'milestone',
	review: 'review',
	delivery: 'delivery'
};

function joinNames(names: string[]): string {
	if (names.length <= 1) return names.join('');
	return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

interface Context {
	view: ScheduleView;
	names: Map<string, string>;
	projects: Map<string, { name: string }>;
	milestones: Map<string, ScheduleMilestone>;
	/** item id → people double-booked on it. */
	overbookedItems: Map<string, Set<string>>;
}

function context(view: ScheduleView): Context {
	const names = new Map<string, string>();
	if (view.names_visible) for (const p of view.people) if (p.name) names.set(p.id, p.name);
	const overbookedItems = new Map<string, Set<string>>();
	for (const o of view.overbooked) {
		for (const item of o.items) {
			const set = overbookedItems.get(item.id) ?? new Set<string>();
			set.add(o.person);
			overbookedItems.set(item.id, set);
		}
	}
	return {
		view,
		names,
		projects: new Map(view.projects.map((p) => [p.id, { name: p.name }])),
		milestones: new Map(view.milestones.map((m) => [m.id, m])),
		overbookedItems
	};
}

function label(
	ctx: Context,
	b: Omit<BarModel, 'label' | 'key' | 'lane'>,
	kindWord: string
): string {
	const parts = [`${b.name}, ${kindWord} of ${b.projectName}`, rangeLabel(b.start, b.end)];
	if (ctx.view.names_visible) {
		const who = b.people.map((id) => ctx.names.get(id)).filter((n): n is string => !!n);
		parts.push(who.length ? joinNames(who) : 'unassigned');
	} else if (!b.people.length) {
		parts.push('unassigned');
	}
	if (b.doubleBooked) parts.push('double-booked');
	if (b.pastAccess) parts.push('runs past the day this freelancer\'s access ends');
	if (b.agreedDate) parts.push(`client date ${longDay(b.agreedDate)}`);
	if (b.pendingChange) parts.push('change waiting for the client');
	if (b.done) parts.push('done');
	return parts.join(', ');
}

/**
 * The bar with its accessible name worked out on first use: only the bars in view are ever read
 * (a big window has thousands, and building every sentence was a visible share of the layout).
 */
function withLabel(ctx: Context, bar: Omit<BarModel, 'label'>, kindWord: string): BarModel {
	let memo: string | undefined;
	return Object.defineProperty(bar, 'label', {
		enumerable: true,
		get: () => (memo ??= label(ctx, bar, kindWord))
	}) as BarModel;
}

function milestoneBar(
	ctx: Context,
	m: ScheduleMilestone,
	kind: BarKind,
	doubleBooked: boolean,
	key: string
): BarModel {
	const project = ctx.projects.get(m.project_id) ?? { name: '' };
	const done = m.status === 'done';
	const base = {
		kind,
		id: m.id,
		projectId: m.project_id,
		projectName: project.name,
		milestoneId: m.id,
		milestoneKind: m.kind,
		name: m.name,
		start: m.start,
		end: m.end,
		startN: dayNumber(m.start),
		endN: dayNumber(m.end),
		status: m.status,
		done,
		editable: m.editable && !done,
		canAssign: m.can_assign && !done,
		people: m.assignees,
		agreedDate: m.agreed_date ?? undefined,
		agreedHow: m.agreed_how ?? undefined,
		pendingChange: m.pending_change ?? undefined,
		datesPlaceholder: m.dates_placeholder,
		doubleBooked
	};
	return withLabel(ctx, { ...base, key, lane: 0 }, KIND_WORD[m.kind]);
}

function taskBar(ctx: Context, t: ScheduleTask, doubleBooked: boolean, key: string): BarModel {
	const project = ctx.projects.get(t.project_id) ?? { name: '' };
	const m = ctx.milestones.get(t.milestone_id);
	const done = t.status === 'done';
	const base = {
		kind: 'task' as const,
		id: t.id,
		projectId: t.project_id,
		projectName: project.name,
		milestoneId: t.milestone_id,
		milestoneName: m?.name,
		milestoneKind: m?.kind ?? ('internal' as const),
		name: t.name,
		start: t.start,
		end: t.end,
		startN: dayNumber(t.start),
		endN: dayNumber(t.end),
		status: t.status,
		done,
		editable: t.editable && !done,
		canAssign: t.can_assign && !done,
		canStretch: t.can_stretch,
		within: m ? { start: m.start, end: m.end } : undefined,
		people: t.assignee ? [t.assignee] : [],
		datesPlaceholder: m?.dates_placeholder ?? false,
		doubleBooked
	};
	return withLabel(ctx, { ...base, key, lane: 0 }, 'task');
}

/** The bars' lanes, plus what the name column needs at least (so its text is never clipped). */
function rowHeight(lanes: number, extra = 0, minimum = 0): number {
	return Math.max(Math.max(1, lanes) * LANE_HEIGHT + ROW_PADDING + extra, minimum);
}

function byPerson(ctx: Context, hideFinished: boolean): RowModel[] {
	const { view } = ctx;
	const bars = new Map<string, BarModel[]>(view.people.map((p) => [p.id, []]));
	const booked = (item: string, person: string) => ctx.overbookedItems.get(item)?.has(person) ?? false;
	for (const t of view.tasks) {
		if (!t.assignee || (hideFinished && t.status === 'done')) continue;
		bars.get(t.assignee)?.push(taskBar(ctx, t, booked(t.id, t.assignee), `t:${t.id}`));
	}
	for (const m of view.milestones) {
		if (m.task_count > 0 || (hideFinished && m.status === 'done')) continue;
		for (const person of m.assignees) {
			bars.get(person)?.push(milestoneBar(ctx, m, 'milestone', booked(m.id, person), `m:${m.id}`));
		}
	}
	const overbookedOf = groupBy(view.overbooked, (o) => o.person);
	const busyOf = groupBy(view.busy ?? [], (b) => b.person);
	return view.people.map((p, i) => {
		const row = bars.get(p.id) ?? [];
		const mine = mergePeriods(overbookedOf.get(p.id) ?? []);
		const lanes = stackLanes(row);
		// A freelancer's access ends on a day; a job that runs past it cannot be finished by them. The
		// row says so on two lines of its name column (UI audit 23 Dec, 46: one line cut it).
		const ends = p.is_freelancer ? (p.access_ends_on ?? undefined) : undefined;
		let past = 0;
		if (ends) {
			for (const b of row) {
				if (!b.done && b.end > ends) {
					b.pastAccess = true;
					past++;
				}
			}
		}
		return {
			key: `person:${p.id}`,
			kind: 'person' as const,
			id: p.id,
			label: view.names_visible && p.name ? p.name : `Person ${i + 1}`,
			bars: row,
			lanes,
			height: rowHeight(lanes, mine.length ? DOUBLE_STRIP : 0, NAME_PAD + NAME_LINE * (1 + (p.is_freelancer ? 1 : 0) + (mine.length ? 1 : 0) + (past ? 2 : 0))),
			overbooked: mine.map((o) => ({ start: o.start, end: o.end })),
			busy: mergePeriods(busyOf.get(p.id) ?? []),
			isFreelancer: p.is_freelancer,
			accessEndsOn: p.access_ends_on ?? undefined,
			pastAccess: past
		};
	});
}

/**
 * One period per stretch: overlapping or touching intervals of one person join, so a person with
 * forty overlapping jobs has one clash, never one per pair.
 */
export function mergePeriods<T extends { start: string; end: string }>(items: readonly T[]): { start: string; end: string }[] {
	const sorted = items.map((o) => ({ start: o.start, end: o.end })).sort((a, b) => a.start.localeCompare(b.start) || a.end.localeCompare(b.end));
	const out: { start: string; end: string }[] = [];
	for (const o of sorted) {
		const last = out[out.length - 1];
		if (last && dayNumber(o.start) <= dayNumber(last.end) + 1) {
			if (o.end > last.end) last.end = o.end;
		} else out.push({ ...o });
	}
	return out;
}

/** The clashes of a window, one per person and period: who, when, and the jobs (bars) in it. */
export interface Clash {
	key: string;
	personId: string;
	person: string;
	start: string;
	end: string;
	jobs: BarModel[];
}

export function clashesOf(rows: readonly RowModel[]): Clash[] {
	const out: Clash[] = [];
	for (const row of rows) {
		if (row.kind !== 'person') continue;
		for (const p of row.overbooked) {
			const a = dayNumber(p.start);
			const b = dayNumber(p.end);
			const jobs = row.bars.filter((bar) => !bar.done && bar.startN <= b && bar.endN >= a);
			out.push({ key: `${row.id}:${p.start}`, personId: row.id, person: row.label, start: p.start, end: p.end, jobs });
		}
	}
	return out.sort((x, y) => x.start.localeCompare(y.start) || x.person.localeCompare(y.person));
}

function groupBy<T>(items: readonly T[], key: (item: T) => string): Map<string, T[]> {
	const out = new Map<string, T[]>();
	for (const item of items) {
		const k = key(item);
		const list = out.get(k);
		if (list) list.push(item);
		else out.set(k, [item]);
	}
	return out;
}

function byProject(ctx: Context, hideFinished: boolean): RowModel[] {
	const { view } = ctx;
	const anyone = (item: string) => (ctx.overbookedItems.get(item)?.size ?? 0) > 0;
	// One pass over the milestones and the tasks (not one per project: 250 projects x 5,000 items
	// was the year zoom's 1.1 s long task).
	const milestonesOf = groupBy(view.milestones, (m) => m.project_id);
	const tasksOf = groupBy(view.tasks, (t) => t.project_id);
	return view.projects.map((p) => {
		const top: BarModel[] = [];
		for (const m of milestonesOf.get(p.id) ?? []) {
			if (hideFinished && m.status === 'done') continue;
			top.push(milestoneBar(ctx, m, m.task_count > 0 ? 'band' : 'milestone', anyone(m.id), `m:${m.id}`));
		}
		const tasks: BarModel[] = [];
		for (const t of tasksOf.get(p.id) ?? []) {
			if (hideFinished && t.status === 'done') continue;
			tasks.push(taskBar(ctx, t, anyone(t.id), `t:${t.id}`));
		}
		const topLanes = stackLanes(top);
		const taskLanes = stackLanes(tasks, topLanes);
		const lanes = topLanes + taskLanes;
		return {
			key: `project:${p.id}`,
			kind: 'project' as const,
			id: p.id,
			label: p.name,
			bars: [...top, ...tasks],
			lanes,
			height: rowHeight(lanes, 0, PROJECT_ROW_MIN),
			overbooked: []
		};
	});
}

function tray(ctx: Context): TrayGroup[] {
	const { view } = ctx;
	const groups = new Map<string, BarModel[]>();
	const add = (project: string, bar: BarModel) => {
		const list = groups.get(project) ?? [];
		list.push(bar);
		groups.set(project, list);
	};
	for (const m of view.milestones) {
		if (m.task_count === 0 && m.assignees.length === 0 && m.status !== 'done') {
			add(m.project_id, milestoneBar(ctx, m, 'milestone', false, `m:${m.id}`));
		}
	}
	for (const t of view.tasks) {
		if (!t.assignee && t.status !== 'done') add(t.project_id, taskBar(ctx, t, false, `t:${t.id}`));
	}
	return view.projects
		.filter((p) => groups.has(p.id))
		.map((p) => ({
			projectId: p.id,
			name: p.name,
			items: (groups.get(p.id) ?? []).sort((a, b) => a.startN - b.startN || a.name.localeCompare(b.name))
		}));
}

export function buildLayout(view: ScheduleView, mode: ViewMode, opts: { hideFinished: boolean }): Layout {
	const ctx = context(view);
	return {
		rows: mode === 'person' ? byPerson(ctx, opts.hideFinished) : byProject(ctx, opts.hideFinished),
		tray: tray(ctx)
	};
}

/**
 * How a client date was agreed, for the ◆ tooltip and the details (D7): "Agreed by the client,
 * 2 Dec", "Agreed for the client on a call, 2 Dec", or "Agreed with the client" for old data.
 */
export function agreedSentence(how: ScheduleAgreedHow | undefined): string {
	if (!how) return 'Agreed with the client';
	if (how.recorded) {
		return `Agreed for the client ${how.via ? viaPhrase(how.via) : 'outside the portal'}, ${formatDay(how.on)}`;
	}
	return `Agreed by the client, ${formatDay(how.on)}`;
}

/** The change waiting for the client, in words: "Change waiting for the client: → 14 Dec". */
export function pendingSentence(p: SchedulePendingChange): string {
	switch (p.kind) {
		case 'move':
			return `Change waiting for the client: → ${p.to_date ? formatDay(p.to_date) : 'a new date'}`;
		case 'remove':
			return 'Change waiting for the client: remove this milestone';
		default:
			return 'Change waiting for the client: make this milestone internal';
	}
}

/**
 * Who has nothing booked on any working day of `span` (D5, the "give it to someone free" help
 * and the double-booking toast), from the loaded window. A booking is the server's rule
 * (`counts_as_booking`): open work, not from template dates, and not a client review assigned
 * whole. Freelancers whose access ends before the span ends are left out. In people order.
 */
export function freePeople(view: ScheduleView, span: { start: string; end: string }): string[] {
	const busy = busyDays(view, span);
	return staying(view, span)
		.filter((p) => !busy.has(p.id))
		.map((p) => p.id);
}

/** Everyone whose access lasts until the span's end. */
const staying = (view: ScheduleView, span: { end: string }) =>
	view.people.filter((p) => !(p.access_ends_on && p.access_ends_on < span.end));

/** By person: the working days of the span on which they have a booking already. */
function busyDays(view: ScheduleView, span: { start: string; end: string }): Map<string, Set<number>> {
	const holidays = new Set(view.holidays.map((h) => h.date));
	const startN = dayNumber(span.start);
	const endN = dayNumber(span.end);
	const placeholder = new Map(view.milestones.map((m) => [m.id, m.dates_placeholder]));
	const busy = new Map<string, Set<number>>();
	const claims = (person: string, start: string, end: string) => {
		const a = Math.max(startN, dayNumber(start));
		const b = Math.min(endN, dayNumber(end));
		for (let n = a; n <= b; n++) {
			if (!isWorking(dayFromNumber(n), view.weekdays, holidays)) continue;
			const days = busy.get(person) ?? new Set<number>();
			busy.set(person, days.add(n));
		}
	};
	for (const t of view.tasks) {
		if (t.assignee && t.status !== 'done' && !placeholder.get(t.milestone_id)) claims(t.assignee, t.start, t.end);
	}
	for (const m of view.milestones) {
		if (m.task_count === 0 && m.status !== 'done' && !m.dates_placeholder && m.kind !== 'review') {
			for (const person of m.assignees) claims(person, m.start, m.end);
		}
	}
	// Busy on a project this viewer cannot see counts too: they are not free then.
	for (const b of view.busy ?? []) claims(b.person, b.start, b.end);
	return busy;
}

export interface Taker {
	id: string;
	/** Working days of the span they are booked on already. */
	busy: number;
	/** Working days of the span. */
	days: number;
}

/**
 * Who a double-booked job can go to: free artists, then artists free on at least one of its days
 * (the fewest clashes first), then free people who run projects. Artists are often booked for a
 * day of a long job; without them only the Admin and the Lead Artist were left to choose from.
 */
export function takers(view: ScheduleView, span: { start: string; end: string }): Taker[] {
	const holidays = new Set(view.holidays.map((h) => h.date));
	let days = 0;
	for (let n = dayNumber(span.start); n <= dayNumber(span.end); n++) {
		if (isWorking(dayFromNumber(n), view.weekdays, holidays)) days++;
	}
	const busy = busyDays(view, span);
	return staying(view, span)
		.map((p) => ({ id: p.id, manages: p.manages, busy: busy.get(p.id)?.size ?? 0 }))
		.filter((p) => p.busy === 0 || (!p.manages && p.busy < days))
		.sort((a, b) => Number(a.manages) - Number(b.manages) || a.busy - b.busy)
		.map(({ id, busy }) => ({ id, busy, days }));
}

/** By person: everyone, only people with open work, or only people with none (who can take a job). */
export type Who = 'all' | 'work' | 'free';

/** 0: a double-booking or work past their access (look first); 1: has work; 2: nothing planned. */
function rowRank(r: RowModel): 0 | 1 | 2 {
	if (r.overbooked.length > 0 || (r.pastAccess ?? 0) > 0 || r.bars.some((b) => b.doubleBooked)) return 0;
	return r.bars.length > 0 || (r.busy?.length ?? 0) > 0 ? 1 : 2;
}

/**
 * The by-person rows in the order they are shown (round 3, ui 10: the first screen was empty rows).
 * Everyone: people to look at first, then people with work, then the people with nothing planned,
 * each group in its own order; those last are folded (left out, and counted in `idle`) unless
 * `showIdle`. When nobody has anything planned they all stay: they are who can take a job.
 * "People with work" and "Free people" filter on open work, and fold nothing.
 */
export function orderRows(rows: RowModel[], { who, showIdle }: { who: Who; showIdle: boolean }): { rows: RowModel[]; idle: number } {
	if (who !== 'all') {
		const busy = (r: RowModel) => r.bars.some((b) => !b.done);
		return { rows: rows.filter((r) => (who === 'work' ? busy(r) : !busy(r))), idle: 0 };
	}
	const ranked = rows.map((r, i) => ({ r, i, rank: rowRank(r) })).sort((a, b) => a.rank - b.rank || a.i - b.i);
	const idle = ranked.filter((x) => x.rank === 2).length;
	if (idle === ranked.length) return { rows: ranked.map((x) => x.r), idle: 0 };
	return { rows: ranked.filter((x) => showIdle || x.rank < 2).map((x) => x.r), idle };
}
