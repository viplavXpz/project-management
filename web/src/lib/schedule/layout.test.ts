import { describe, expect, it } from 'vitest';
import {
	agreedSentence,
	buildLayout,
	freePeople,
	orderRows,
	takers,
	pendingSentence,
	stackLanes,
	DOUBLE_STRIP,
	LANE_HEIGHT,
	PROJECT_ROW_MIN,
	ROW_PADDING
} from './layout';
import type { ScheduleView } from './types';

const P1 = '00000000-0000-7000-8000-0000000000a1';
const P2 = '00000000-0000-7000-8000-0000000000b2';
const ASHA = '00000000-0000-7000-8000-00000000a5a1';
const RAVI = '00000000-0000-7000-8000-00000000ab01';

function ms(id: string, project: string, name: string, start: string, end: string, assignees: string[]) {
	return {
		id,
		project_id: project,
		name,
		kind: 'internal' as const,
		status: 'in_progress' as const,
		start,
		end,
		dates_placeholder: false,
		assignees,
		task_count: 0,
		editable: true
	};
}

function task(
	id: string,
	milestone: string,
	project: string,
	name: string,
	start: string,
	end: string,
	assignee: string | null
) {
	return {
		id,
		milestone_id: milestone,
		project_id: project,
		name,
		status: 'not_started' as const,
		start,
		end,
		...(assignee ? { assignee } : {}),
		editable: true
	};
}

function view(over: Partial<ScheduleView> = {}): ScheduleView {
	return {
		from: '2026-12-01',
		to: '2026-12-31',
		today: '2026-12-02',
		weekdays: [1, 2, 3, 4, 5, 6],
		holidays: [],
		can_edit: true,
		names_visible: true,
		people: [
			{ id: ASHA, name: 'Asha', is_freelancer: false },
			{ id: RAVI, name: 'Ravi', is_freelancer: true, access_ends_on: '2026-12-20' }
		],
		projects: [
			{ id: P1, code: 'LUM', name: 'Lumen film', plan_status: 'confirmed' },
			{ id: P2, code: 'ORB', name: 'Orbit spot', plan_status: 'draft' }
		],
		milestones: [
			// Whole, two assignees.
			ms('m1', P1, 'Modelling', '2026-12-01', '2026-12-05', [ASHA, RAVI]),
			// Split into tasks.
			{ ...ms('m2', P1, 'Lighting', '2026-12-06', '2026-12-14', []), task_count: 2 },
			// Unassigned, no tasks: the tray.
			ms('m3', P2, 'Storyboard', '2026-12-03', '2026-12-09', []),
			// Done and unassigned: never in the tray.
			{ ...ms('m4', P2, 'Kickoff', '2026-12-01', '2026-12-02', []), status: 'done' as const, editable: false }
		],
		tasks: [
			task('t1', 'm2', P1, 'Key light', '2026-12-06', '2026-12-09', ASHA),
			task('t2', 'm2', P1, 'Fill light', '2026-12-08', '2026-12-14', null)
		],
		overbooked: [
			{
				person: ASHA,
				start: '2026-12-06',
				end: '2026-12-09',
				items: [{ kind: 'task', id: 't1' }]
			}
		],
		...over
	} as ScheduleView;
}

describe('lane stacking', () => {
	it('puts overlapping bars on separate lanes and reuses free lanes', () => {
		const bars = [
			{ startN: 0, endN: 4, lane: 0 },
			{ startN: 2, endN: 3, lane: 0 },
			{ startN: 5, endN: 6, lane: 0 },
			{ startN: 4, endN: 8, lane: 0 }
		];
		expect(stackLanes(bars)).toBe(2);
		// By start: [0-4] lane 0, [2-3] lane 1, [4-8] lane 1 (free after 3), [5-6] lane 0.
		expect(bars.map((b) => b.lane)).toEqual([0, 1, 0, 1]);
	});
});

describe('by person', () => {
	it('one row per person; tasks and whole milestones; never a split milestone itself', () => {
		const { rows } = buildLayout(view(), 'person', { hideFinished: false });
		expect(rows.map((r) => r.label)).toEqual(['Asha', 'Ravi']);
		const asha = rows[0];
		expect(asha.bars.map((b) => b.id).sort()).toEqual(['m1', 't1']);
		expect(rows[1].bars.map((b) => b.id)).toEqual(['m1']);
		expect(asha.bars.find((b) => b.id === 't1')?.doubleBooked).toBe(true);
		expect(asha.bars.find((b) => b.id === 'm1')?.doubleBooked).toBe(false);
		// Only for the person it is about.
		expect(rows[1].bars[0].doubleBooked).toBe(false);
		expect(asha.overbooked).toHaveLength(1);
		// A strip under the bars carries the "Double-booked" text, so it never overprints a bar (QA-7).
		expect(asha.height).toBe(asha.lanes * LANE_HEIGHT + ROW_PADDING + DOUBLE_STRIP);
		// A freelancer's note needs a second line in the name column.
		expect(rows[1].height).toBeGreaterThanOrEqual(rows[1].lanes * LANE_HEIGHT + ROW_PADDING);
	});

	it('the tray holds unassigned open work by project', () => {
		const { tray } = buildLayout(view(), 'person', { hideFinished: false });
		expect(tray.map((g) => g.projectId)).toHaveLength(2);
		expect(tray[0].items.map((b) => b.id)).toEqual(['t2']);
		expect(tray[1].items.map((b) => b.id)).toEqual(['m3']);
	});
});

describe('a freelancer\'s access end', () => {
	it('flags open jobs that run past it, on the bar, its label and the row', () => {
		// Ravi\'s access ends 20 Dec: Modelling (to 5 Dec) is fine, a delivery to 28 Dec is not.
		const v = view({
			milestones: [
				ms('m1', P1, 'Modelling', '2026-12-01', '2026-12-05', [RAVI]),
				ms('m5', P1, 'Delivery', '2026-12-25', '2026-12-28', [RAVI])
			] as unknown as ScheduleView['milestones'],
			tasks: [],
			overbooked: []
		});
		const { rows } = buildLayout(v, 'person', { hideFinished: false });
		const ravi = rows.find((r) => r.label === 'Ravi')!;
		expect(ravi.pastAccess).toBe(1);
		expect(ravi.bars.find((b) => b.id === 'm5')?.pastAccess).toBe(true);
		expect(ravi.bars.find((b) => b.id === 'm5')?.label).toContain("runs past the day this freelancer's access ends");
		expect(ravi.bars.find((b) => b.id === 'm1')?.pastAccess).toBeUndefined();
		// The name column needs its extra line.
		expect(ravi.height).toBeGreaterThanOrEqual(12 + 18 * 3);
		// A person who is not a freelancer is never flagged.
		expect(rows.find((r) => r.label === 'Asha')?.pastAccess).toBe(0);
	});
});

describe('by project', () => {
	it('a split milestone is a band with its tasks beneath; a whole one is a bar', () => {
		const { rows } = buildLayout(view(), 'project', { hideFinished: false });
		expect(rows.map((r) => r.label)).toEqual(['Lumen film', 'Orbit spot']);
		const lum = rows[0];
		const band = lum.bars.find((b) => b.id === 'm2');
		expect(band?.kind).toBe('band');
		const t1 = lum.bars.find((b) => b.id === 't1')!;
		const t2 = lum.bars.find((b) => b.id === 't2')!;
		expect(t1.lane).toBeGreaterThan(band!.lane);
		expect(t1.lane).not.toBe(t2.lane);
		expect(lum.bars.find((b) => b.id === 'm1')?.kind).toBe('milestone');
		expect(t1.doubleBooked).toBe(true);
	});

	it('hides finished work when asked; finished work is never editable', () => {
		const shown = buildLayout(view(), 'project', { hideFinished: false }).rows[1];
		const hidden = buildLayout(view(), 'project', { hideFinished: true }).rows[1];
		expect(shown.bars.map((b) => b.id).sort()).toEqual(['m3', 'm4']);
		expect(hidden.bars.map((b) => b.id)).toEqual(['m3']);
		expect(shown.bars.find((b) => b.id === 'm4')?.editable).toBe(false);
		expect(shown.bars.find((b) => b.id === 'm4')?.done).toBe(true);
	});
});

describe('names hidden', () => {
	it('people rows are numbered, never named', () => {
		const v = view({
			names_visible: false,
			people: [
				{ id: ASHA, name: null, is_freelancer: false },
				{ id: RAVI, name: null, is_freelancer: false }
			]
		} as Partial<ScheduleView>);
		expect(buildLayout(v, 'person', { hideFinished: false }).rows.map((r) => r.label)).toEqual([
			'Person 1',
			'Person 2'
		]);
	});
});

describe('accessible names', () => {
	it('say what, whose, when, who, double-booked and the client date', () => {
		const v = view();
		v.milestones[0] = { ...v.milestones[0], kind: 'review', agreed_date: '2026-12-12' };
		const { rows } = buildLayout(v, 'person', { hideFinished: false });
		const t1 = rows[0].bars.find((b) => b.id === 't1')!;
		expect(t1.label).toBe('Key light, task of Lumen film, 6 to 9 December, Asha, double-booked');
		const m1 = rows[0].bars.find((b) => b.id === 'm1')!;
		expect(m1.label).toBe(
			'Modelling, review of Lumen film, 1 to 5 December, Asha and Ravi, client date 12 December'
		);
	});
});

describe('agreed and pending sentences', () => {
	it('say how the client date was agreed', () => {
		expect(agreedSentence({ recorded: true, via: 'call', on: '2026-12-02' })).toBe(
			'Agreed for the client on a call, 2 Dec'
		);
		expect(agreedSentence({ recorded: false, on: '2026-12-02' })).toBe('Agreed by the client, 2 Dec');
		expect(agreedSentence(undefined)).toBe('Agreed with the client');
	});

	it('say what waits for the client', () => {
		expect(pendingSentence({ kind: 'move', to_date: '2026-12-14', requested_at: '' })).toBe(
			'Change waiting for the client: → 14 Dec'
		);
	});
});

describe('who is free', () => {
	it('lists people with no open booking on a working day of the span', () => {
		const v = view();
		// Asha holds m1 (1-5 Dec) and t1 (6-9 Dec); Ravi holds m1 only, and his access ends 20 Dec.
		expect(freePeople(v, { start: '2026-12-08', end: '2026-12-09' })).toEqual([RAVI]);
		expect(freePeople(v, { start: '2026-12-02', end: '2026-12-03' })).toEqual([]);
		expect(freePeople(v, { start: '2026-12-10', end: '2026-12-12' })).toEqual([ASHA, RAVI]);
	});

	it('ignores finished work, review windows and Sundays', () => {
		const v = view();
		v.milestones[0] = { ...v.milestones[0], status: 'done' };
		expect(freePeople(v, { start: '2026-12-02', end: '2026-12-03' })).toEqual([ASHA, RAVI]);
		v.milestones[0] = { ...v.milestones[0], status: 'in_progress', kind: 'review' };
		expect(freePeople(v, { start: '2026-12-02', end: '2026-12-03' })).toEqual([ASHA, RAVI]);
		// A Sunday (6 Dec) alone is not a working day: nobody is busy on it.
		expect(freePeople(view(), { start: '2026-12-06', end: '2026-12-06' })).toEqual([ASHA, RAVI]);
	});

	it('leaves out a freelancer whose access ends before the span ends', () => {
		expect(freePeople(view(), { start: '2026-12-21', end: '2026-12-22' })).toEqual([ASHA]);
	});
});

describe('who a double-booked job can go to', () => {
	it('offers artists before people who run projects, also those free on some of its days', () => {
		const LENA = '00000000-0000-7000-8000-00000000ab02';
		const v = view();
		v.people = [{ ...v.people[0], id: LENA, name: 'Lena', is_freelancer: false, manages: true }, ...v.people.map((p) => ({ ...p, manages: false }))];
		const ids = (span: { start: string; end: string }) => takers(v, span).map((t) => [t.id, t.busy, t.days]);
		// 8 to 10 Dec: Asha is booked on the first two days, Ravi on none, Lena runs projects.
		expect(ids({ start: '2026-12-08', end: '2026-12-10' })).toEqual([
			[RAVI, 0, 3],
			[ASHA, 2, 3],
			[LENA, 0, 3]
		]);
		// Booked on every day of it: not offered.
		expect(ids({ start: '2026-12-08', end: '2026-12-09' }).map((x) => x[0])).toEqual([RAVI, LENA]);
	});
});

describe('row heights (QA-6)', () => {
	it('a project row is tall enough for its name, health and turn, even with one lane of bars', () => {
		const { rows } = buildLayout(view(), 'project', { hideFinished: false });
		for (const r of rows) expect(r.height).toBeGreaterThanOrEqual(PROJECT_ROW_MIN);
		// An empty project row too.
		const empty = buildLayout({ ...view(), milestones: [], tasks: [] }, 'project', { hideFinished: false });
		for (const r of empty.rows) expect(r.height).toBe(PROJECT_ROW_MIN);
	});
	it('a freelancer row is tall enough for the name and the "Freelancer until" line, with room to spare', () => {
		const { rows } = buildLayout(view(), 'person', { hideFinished: false });
		const ravi = rows.find((r) => r.key === RAVI || r.label === 'Ravi');
		// 22 px name + 18 px note + the cell's 4 px padding above and below, and 4 px of air.
		expect(ravi!.height).toBeGreaterThanOrEqual(48);
	});
});

describe('layout cost (QA-10)', () => {
	it('grouping a big window by project is one pass: 250 projects x 5,000 items builds fast', () => {
		const projects = Array.from({ length: 250 }, (_, i) => ({ id: `p${i}`, code: `P${i}`, name: `Project ${i}` }));
		const milestones = Array.from({ length: 2000 }, (_, i) => ({
			...ms(`m${i}`, `p${i % 250}`, `M${i}`, '2026-12-01', '2026-12-10', []),
			task_count: 1
		}));
		const tasks = Array.from({ length: 3000 }, (_, i) =>
			task(`t${i}`, `m${i % 2000}`, `p${(i % 2000) % 250}`, `T${i}`, '2026-12-02', '2026-12-05', null)
		);
		const big = { ...view(), projects, milestones, tasks, overbooked: [] } as unknown as ScheduleView;
		const t0 = performance.now();
		const { rows } = buildLayout(big, 'project', { hideFinished: false });
		const ms_ = performance.now() - t0;
		expect(rows).toHaveLength(250);
		expect(rows.reduce((n, r) => n + r.bars.length, 0)).toBe(5000);
		// Generous bound (the old per-project scans of every item took far longer on any machine).
		expect(ms_).toBeLessThan(150);
	});
});

import { mergePeriods } from './layout';
describe('mergePeriods', () => {
	it('one period for overlapping and touching intervals, so no clash per pair', () => {
		const many = Array.from({ length: 40 }, (_, i) => ({ start: `2026-12-${String(1 + (i % 5)).padStart(2, '0')}`, end: '2026-12-09' }));
		expect(mergePeriods(many)).toEqual([{ start: '2026-12-01', end: '2026-12-09' }]);
		expect(
			mergePeriods([
				{ start: '2026-12-01', end: '2026-12-03' },
				{ start: '2026-12-04', end: '2026-12-05' },
				{ start: '2026-12-10', end: '2026-12-11' }
			])
		).toEqual([
			{ start: '2026-12-01', end: '2026-12-05' },
			{ start: '2026-12-10', end: '2026-12-11' }
		]);
	});
});

describe('busy elsewhere (an artist reading the studio schedule)', () => {
	it('draws a colleague busy on a project the viewer cannot see, and counts them as not free', async () => {
		const { buildLayout, freePeople } = await import('./layout');
		const view = {
			from: '2026-12-07',
			to: '2026-12-20',
			today: '2026-12-09',
			weekdays: [1, 2, 3, 4, 5, 6],
			holidays: [],
			can_edit: false,
			names_visible: true,
			people: [
				{ id: 'a', name: 'Asha', is_freelancer: false, access_ends_on: null, manages: false },
				{ id: 'b', name: 'Bela', is_freelancer: false, access_ends_on: null, manages: false }
			],
			projects: [],
			milestones: [],
			tasks: [],
			overbooked: [],
			busy: [
				{ person: 'b', start: '2026-12-08', end: '2026-12-10' },
				{ person: 'b', start: '2026-12-10', end: '2026-12-11' }
			]
		} as never;
		const rows = buildLayout(view, 'person', { hideFinished: false }).rows;
		expect(rows.find((r) => r.id === 'b')!.busy).toEqual([{ start: '2026-12-08', end: '2026-12-11' }]);
		expect(rows.find((r) => r.id === 'a')!.busy).toEqual([]);
		expect(freePeople(view, { start: '2026-12-09', end: '2026-12-09' })).toEqual(['a']);
	});
});

describe('orderRows (by person: who is listed first, and the idle fold)', () => {
	type Row = Parameters<typeof orderRows>[0][number];
	const row = (id: string, over: Partial<Row> = {}): Row =>
		({ key: id, kind: 'person', id, label: id, bars: [], lanes: 1, height: 40, overbooked: [], busy: [], ...over }) as Row;
	const job = (done = false, doubleBooked = false) => ({ done, doubleBooked }) as Row['bars'][number];
	const ids = (r: { rows: Row[] }) => r.rows.map((x) => x.id);

	const idle1 = row('idle1');
	const busy1 = row('busy1', { bars: [job()] });
	const clash = row('clash', { bars: [job(false, true)], overbooked: [{ start: '2026-12-01', end: '2026-12-02' }] });
	const idle2 = row('idle2');
	const elsewhere = row('elsewhere', { busy: [{ start: '2026-12-01', end: '2026-12-03' }] });
	const pastAccess = row('past', { bars: [job()], pastAccess: 1 });
	const rows = [idle1, busy1, clash, idle2, elsewhere, pastAccess];

	it('puts double-booked (and past-access) rows before busy ones, and busy before idle, keeping the order within each', () => {
		expect(ids(orderRows(rows, { who: 'all', showIdle: true }))).toEqual(['clash', 'past', 'busy1', 'elsewhere', 'idle1', 'idle2']);
	});
	it('folds the idle rows unless asked to show them, and counts them', () => {
		const folded = orderRows(rows, { who: 'all', showIdle: false });
		expect(ids(folded)).toEqual(['clash', 'past', 'busy1', 'elsewhere']);
		expect(folded.idle).toBe(2);
		expect(orderRows(rows, { who: 'all', showIdle: true }).idle).toBe(2);
	});
	it('shows every row, unfolded, when nobody has anything planned', () => {
		const out = orderRows([idle1, idle2], { who: 'all', showIdle: false });
		expect(ids(out)).toEqual(['idle1', 'idle2']);
		expect(out.idle).toBe(0);
	});
	it('filters on open work for "People with work" and "Free people", folding nothing', () => {
		const finished = row('finished', { bars: [job(true)] });
		const all = [idle1, busy1, finished, clash];
		expect(orderRows(all, { who: 'work', showIdle: false })).toEqual({ rows: [busy1, clash], idle: 0 });
		expect(orderRows(all, { who: 'free', showIdle: false })).toEqual({ rows: [idle1, finished], idle: 0 });
	});
});
