/**
 * What the project page's "Now" lists: the server's own rows (`needs_you`, `waiting`), and two kinds
 * made from the milestones on the page: work that is late, and work with nobody on it. Nothing is
 * said twice on one page, and while a project is on hold nothing is late.
 */
import type { StudioMilestone } from '$lib/project/types';
import { bannerPowers, type DelaysView } from './delays';
import { unassigned } from './left-to-do';
import type { Row } from './milestones';
import type { Thing } from './things';

export interface NowInput {
	project: { id: string; name: string };
	needsYou: Thing[];
	/** What waits on the client, as far as this person may do something about it. */
	waiting: Thing[];
	/** A waiting row that puts the delivery at risk: it comes first. */
	risky?: Thing;
	milestones: StudioMilestone[];
	rows: Row[];
	delays: DelaysView | null;
	/** The banner shows no buttons (an archived project, a preview). */
	readOnly?: boolean;
	onHold: boolean;
	/** "Before the client sees it" is on the page: it lists who is missing. */
	before: boolean;
	delivered: boolean;
	can: { edit: boolean; assign: boolean };
}

/** More empty milestones than this are one line. */
const ONE_BY_ONE = 2;

/** On hold: the same thing, without a day it should have been done by. */
const unhurried = (t: Thing): Thing => ({ ...t, overdue_days: null, urgency: null, due_on: t.kind === 'nobody_on_it' ? t.due_on : null });

export function nowThings(p: NowInput): { rows: Thing[]; toDo: number } {
	// The banner says it instead only when the reader can do something there (round 7, 5.1): a
	// reader with no button on it keeps the row.
	const said = bannerPowers(p.delays, p.readOnly).any ? (p.delays?.suggestions ?? []) : [];
	const aboutVersion = (t: Thing) => !!t.version_id && said.some((s) => s.cause === 'client_late' && s.subject === t.version_id);
	const studioLate = (id: string) => said.some((s) => s.cause === 'studio_late' && s.milestone_id === id);
	const listed = p.needsYou.filter(
		(t) =>
			// Sending has its own place; a delivered project says so itself, with Archive beside it.
			t.kind !== 'plan_not_sent' &&
			t.kind !== 'delivered_archive' &&
			!(t.kind === 'client_late' && aboutVersion(t)) &&
			!(t.kind === 'late_work' && !!t.milestone_id && studioLate(t.milestone_id)) &&
			!(t.kind === 'nobody_on_it' && p.before) &&
			!(p.onHold && (t.kind === 'late_work' || t.kind === 'client_late'))
	);
	const has = (kind: Thing['kind'], id: string) => p.needsYou.some((t) => t.kind === kind && t.milestone_id === id);
	const own = (m: { id: string; name: string }, over: Partial<Thing> & Pick<Thing, 'kind' | 'key'>): Thing =>
		({ actions: [], project_id: p.project.id, project_name: p.project.name, milestone_id: m.id, milestone_name: m.name, ...over }) as Thing;

	const late: Thing[] =
		p.onHold || !p.can.edit || (p.delivered && !p.before)
			? []
			: p.milestones.flatMap((m) => {
					const days = p.rows.find((r) => r.id === m.id)?.overdue_days;
					if (!days || m.status === 'done' || has('late_work', m.id) || studioLate(m.id)) return [];
					const who = [...new Set([...(m.assignees ?? []).map((a) => a.name), ...(m.tasks ?? []).flatMap((t) => (t.assignee ? [t.assignee.name] : []))])];
					return [own(m, { kind: 'late_work', key: `own_late:${m.id}`, overdue_days: days, due_on: m.agreed_date ?? m.planned_end, own: { who }, actions: ['set_date'] })];
				});

	const empty = p.before || p.delivered || !p.can.assign ? [] : unassigned(p.milestones).filter((m) => !has('nobody_on_it', m.id));
	const nobody: Thing[] =
		empty.length > ONE_BY_ONE
			? [own(empty[0], { kind: 'nobody_on_it', key: 'own_nobody', own: { names: empty.map((m) => m.name) }, actions: ['assign_people'] })]
			: empty.map((m) => own(m, { kind: 'nobody_on_it', key: `own_nobody:${m.id}`, due_on: m.planned_start, actions: ['assign_people'] }));

	const waiting = p.waiting.filter((t) => t !== p.risky && !(t.kind === 'review' && aboutVersion(t)));
	const rows = [...(p.risky ? [p.risky] : []), ...late, ...listed, ...nobody, ...waiting];
	return { rows: p.onHold ? rows.map(unhurried) : rows, toDo: rows.length - waiting.length };
}

export interface NextWork {
	milestoneId: string;
	milestone: string;
	/** null: the whole milestone is theirs. */
	task: string | null;
	start: string;
	end: string;
}

/** A person's own next piece of work here: a task of theirs, or a whole milestone, the earliest first. */
export function nextWork(milestones: StudioMilestone[], me: string): NextWork | null {
	const mine: NextWork[] = [];
	for (const m of milestones) {
		if (m.status === 'done') continue;
		const tasks = m.tasks ?? [];
		for (const t of tasks)
			if (t.assignee?.user_id === me && t.status !== 'done') mine.push({ milestoneId: m.id, milestone: m.name, task: t.name, start: t.planned_start, end: t.planned_end });
		if (tasks.length === 0 && (m.assignees ?? []).some((a) => a.user_id === me))
			mine.push({ milestoneId: m.id, milestone: m.name, task: null, start: m.planned_start, end: m.planned_end });
	}
	return mine.sort((a, b) => a.start.localeCompare(b.start) || a.end.localeCompare(b.end))[0] ?? null;
}
