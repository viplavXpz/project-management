import { describe, expect, it } from 'vitest';
import {
	actionHref,
	countLine,
	finished,
	heldUntil,
	inCallingLayout,
	inQueue,
	mergeQueue,
	position,
	queueHref,
	queueLine,
	queueOf,
	savedDone,
	type QueueRow
} from './calling-queue';

const row = (n: number, done = false, section = 'Fresh'): QueueRow => ({
	id: `p${n}`,
	name: `Person ${n}`,
	company: `Company ${n}`,
	section,
	done
});

// Fourteen leads: the first three called already, the rest open.
const q14 = Array.from({ length: 14 }, (_, i) => row(i + 1, i < 3));
// Everyone called but the last.
const lastOpenOnly = Array.from({ length: 5 }, (_, i) => row(i + 1, i < 4));

describe('where the open lead is in the queue', () => {
	it('counts from 1 and offers the next one not done after it', () => {
		expect(position(q14, q14[3].id)).toMatchObject({ index: 4, total: 14, next: q14[4] });
	});
	it('has no next when every other lead is done', () => {
		expect(position(lastOpenOnly, lastOpenOnly.at(-1)!.id).next).toBeNull();
	});
	it('a lead no longer in the queue: index 0, the next is the first not done', () => {
		expect(position(q14, 'gone')).toMatchObject({ index: 0, total: 14, next: q14.find((r) => !r.done) });
	});
	it('skips the done ones after it', () => {
		const q = [row(1), row(2), row(3, true), row(4, true), row(5)];
		expect(position(q, 'p2').next?.id).toBe('p5');
	});
	it('goes back to the first not done before it when none is left after it', () => {
		const q = [row(1, true), row(2), row(3), row(4, true)];
		expect(position(q, 'p3')).toMatchObject({ index: 3, total: 4, next: q[1] });
	});
	it('never offers the open lead itself', () => {
		expect(position([row(1)], 'p1').next).toBeNull();
	});
	it('all done: no next, whether the lead is in it or not', () => {
		const all = [row(1, true), row(2, true)];
		expect(position(all, 'p2').next).toBeNull();
		expect(position(all, 'gone')).toMatchObject({ index: 0, total: 2, next: null });
	});
	it('an empty queue', () => {
		expect(position([], 'p1')).toEqual({ index: 0, total: 0, next: null });
	});
});

describe('the line under the header on a phone', () => {
	it('says where the rep is and who is next', () => {
		expect(queueLine({ index: 4, total: 14, next: { name: 'Pooja Reddy' } as QueueRow })).toBe('4 of 14 · Next: Pooja Reddy');
	});
	it('says when this is the last one', () => {
		expect(queueLine({ index: 14, total: 14, next: null })).toBe('14 of 14 · Last one');
	});
	it('a lead no longer in the list: only who is next', () => {
		expect(queueLine({ index: 0, total: 14, next: { name: 'Pooja Reddy' } as QueueRow })).toBe('Next: Pooja Reddy');
		expect(queueLine({ index: 0, total: 14, next: null })).toBe('');
	});
	it('the column count', () => {
		expect(countLine({ index: 4, total: 14, next: null })).toBe('4 of 14');
		expect(countLine({ index: 0, total: 14, next: null })).toBe('');
	});
});

describe('the last one for today', () => {
	it('is over when the open lead is done (or gone) and nobody else waits', () => {
		expect(finished([row(1, true), row(2, true)], 'p2')).toBe(true);
		expect(finished([row(1, true)], 'gone')).toBe(true);
		expect(finished([], 'gone')).toBe(true);
	});
	it('is not over while the open lead is still to be called, or another waits', () => {
		expect(finished(lastOpenOnly, 'p5')).toBe(false);
		expect(finished([row(1, true), row(2)], 'p1')).toBe(false);
	});
});

const item = (id: string, name = id) => ({ person_id: id, name, company_name: `${name} Co` });
const today = (
	sections: { key: string; items: ReturnType<typeof item>[] }[],
	done: ReturnType<typeof item>[] = []
) => ({
	sections: sections.map((s) => ({ ...s, label: s.key, total: s.items.length })),
	done_today: done
});

describe("Today's list as one queue", () => {
	it("keeps Today's order and its headings, leaving out an empty section", () => {
		const q = queueOf(today([
			{ key: 'due', items: [item('a')] },
			{ key: 'timed', items: [] },
			{ key: 'retry', items: [item('b')] },
			{ key: 'fresh', items: [item('c'), item('d')] }
		]));
		expect(q.map((r) => [r.id, r.section])).toEqual([
			['a', 'Priority'],
			['b', 'Try again'],
			['c', 'New leads'],
			['d', 'New leads']
		]);
		expect(q[0]).toEqual({ id: 'a', name: 'a', company: 'a Co', section: 'Priority', done: false });
	});
	it("ticks the people called today, and lists the ones no longer in a section under Done today, last, as Today does", () => {
		const q = queueOf(today([{ key: 'retry', items: [item('b')] }, { key: 'fresh', items: [item('c')] }], [item('b'), item('x')]));
		expect(q.map((r) => [r.id, r.section, r.done])).toEqual([
			['b', 'Try again', true],
			['c', 'New leads', false],
			['x', 'Done today', true]
		]);
	});
	it('says the status beside the name of a lead still to call: the studio name, "New lead" for FU (23 Dec 2026)', () => {
		const q = queueOf(today([
			{ key: 'due', items: [{ ...item('a'), status: 'CB', status_label: 'Call Back' } as never, { ...item('b'), status: 'MS', status_label: 'Meeting Scheduled' } as never] },
			{ key: 'fresh', items: [{ ...item('c'), status: 'FU', status_label: 'Fresh Unqualified Lead' } as never, { ...item('d'), status: 'UNKNOWN', status_label: 'Unknown' } as never] }
		], [item('b')]));
		expect(q.map((r) => [r.id, r.status ?? null])).toEqual([
			['a', 'Call Back'],
			// Called already: ticked, no status.
			['b', null],
			['c', 'New lead'],
			['d', 'New lead']
		]);
	});
	it('works without done_today', () => {
		expect(queueOf({ sections: [] })).toEqual([]);
	});
	it('a call-back promised this morning for later today is not ticked by the morning call (audit 23 Dec)', () => {
		// Called this morning (so in Done today's calls) but the server says it is still to work.
		const at16 = '2026-12-23T10:30:00Z';
		const q = queueOf(
			today(
				[
					{ key: 'timed', items: [{ ...item('cb'), worked: false, listed_since: at16 } as never] },
					{ key: 'fresh', items: [item('f')] }
				],
				[item('cb')]
			)
		);
		expect(q.map((r) => [r.id, r.done])).toEqual([
			['cb', false],
			['f', false]
		]);
		expect(q[0].since).toBe(at16);
		expect(position(q, 'f').next?.id).toBe('cb');
		// Worked: ticked, even when the calls the answer lists do not name it.
		expect(queueOf(today([{ key: 'due', items: [{ ...item('d'), worked: true } as never] }]))[0].done).toBe(true);
	});
});

describe('leads saved here (audit 23 Dec)', () => {
	const rows = (since?: string): QueueRow[] => [{ ...row(1), ...(since ? { since } : {}) }, row(2)];
	it('a save after the lead came into its section ticks it', () => {
		const saved = new Map([['p1', Date.parse('2026-12-23T05:00:00Z')]]);
		expect([...savedDone(saved, rows('2026-12-22T18:30:00Z'))]).toEqual(['p1']);
		// No moment known (an older server): ticked, as before.
		expect([...savedDone(saved, rows())]).toEqual(['p1']);
	});
	it('a save this morning does not tick a call-back for later today', () => {
		const saved = new Map([['p1', Date.parse('2026-12-23T05:00:00Z')]]);
		expect([...savedDone(saved, rows('2026-12-23T10:30:00Z'))]).toEqual([]);
	});
	it('a lead Today no longer lists stays ticked', () => {
		const saved = new Map([['p9', 0]]);
		expect([...savedDone(saved, rows('2026-12-23T10:30:00Z'))]).toEqual(['p9']);
	});
});

describe('the column follows the list without reshuffling under the rep', () => {
	const fresh = (...rows: QueueRow[]) => rows;
	it('the first read is the list as it is', () => {
		const f = fresh(row(1), row(2));
		expect(mergeQueue([], f)).toEqual(f);
	});
	it('a lead called now keeps its place, ticked, even when Today moves it to another section', () => {
		const prev = [row(1), row(2), row(3)];
		const next = mergeQueue(prev, fresh(row(1), row(3), row(2, true, 'Try again')));
		expect(next.map((r) => [r.id, r.done, r.section])).toEqual([
			['p1', false, 'Fresh'],
			['p2', true, 'Fresh'],
			['p3', false, 'Fresh']
		]);
	});
	it('drops a lead that left the list (moved to another rep, parked, called by a colleague covering)', () => {
		const next = mergeQueue([row(1), row(2), row(3), row(4)], fresh(row(1), row(2), row(3)));
		expect(next.map((r) => r.id)).toEqual(['p1', 'p2', 'p3']);
	});
	it('keeps a lead saved here even when Today no longer lists it', () => {
		const next = mergeQueue([row(1), row(2)], fresh(row(2)), new Set(['p1']));
		expect(next.map((r) => [r.id, r.done])).toEqual([
			['p1', true],
			['p2', false]
		]);
	});
	it('ticks a lead saved here before the server says so', () => {
		expect(mergeQueue([row(1)], fresh(row(1)), new Set(['p1']))[0].done).toBe(true);
	});
	it("puts a new lead where Today puts it", () => {
		const next = mergeQueue([row(1), row(3)], fresh(row(9), row(1), row(5), row(3), row(7)));
		expect(next.map((r) => r.id)).toEqual(['p9', 'p1', 'p5', 'p3', 'p7']);
	});
	it('keeps the leads asked for (`keep`) where they were, as they were, when Today no longer lists them', () => {
		const next = mergeQueue([row(1), row(2), row(3)], fresh(row(1), row(3)), new Set(), new Set(['p2']));
		expect(next.map((r) => [r.id, r.done])).toEqual([
			['p1', false],
			['p2', false],
			['p3', false]
		]);
	});
	it("takes a lead's new name and company", () => {
		const next = mergeQueue([row(1)], fresh({ ...row(1), name: 'Renamed', company: 'Other' }));
		expect(next[0]).toMatchObject({ name: 'Renamed', company: 'Other' });
	});
});

describe('the queue in the address', () => {
	it('a lead opened from Today carries ?queue=today', () => {
		expect(queueHref('p1')).toBe('/sales/people/p1?queue=today');
		expect(inQueue(new URLSearchParams('queue=today'))).toBe(true);
		expect(inQueue(new URLSearchParams('call=1&queue=today'))).toBe(true);
	});
	it('the calling layout is a lead page with ?queue=today, nothing else', () => {
		const at = (href: string) => new URL(href, 'https://portal.example');
		expect(inCallingLayout(at('/sales/people/p1?queue=today'))).toBe(true);
		expect(inCallingLayout(at('/sales/people/p1'))).toBe(false);
		expect(inCallingLayout(at('/sales/people?queue=today'))).toBe(false);
		expect(inCallingLayout(at('/sales/people/p1/x?queue=today'))).toBe(false);
	});
	it('a lead opened from anywhere else has no queue', () => {
		expect(inQueue(new URLSearchParams(''))).toBe(false);
		expect(inQueue(new URLSearchParams('queue=other'))).toBe(false);
		expect(inQueue(new URLSearchParams('tab=email'))).toBe(false);
	});
});

describe('a Today row follows its next action (CRM feedback, 14 Dec)', () => {
	it('actionHref follows a due action and falls back to Call', () => {
		const today = '2026-12-14';
		expect(actionHref({ id: 'p1', follow_up_on: today, follow_up_action: 'email' }, today)).toEqual({
			href: '/sales/people/p1?queue=today&tab=email&compose=followup',
			label: 'Email'
		});
		expect(actionHref({ id: 'p1', follow_up_on: '2026-12-10', follow_up_action: 'whatsapp' }, today).label).toBe('WhatsApp');
		// Not due yet, or a call: the call link, as before.
		expect(actionHref({ id: 'p1', follow_up_on: '2026-12-20', follow_up_action: 'email' }, today)).toEqual({
			href: '/sales/people/p1?call=1&queue=today',
			label: 'Call'
		});
		expect(actionHref({ id: 'p1', follow_up_on: null }, today).label).toBe('Call');
	});
});

describe('a lead held for calling hours', () => {
	const at = { day: '2026-12-23', now: Date.parse('2026-12-23T06:00:00Z') };
	const from = '2026-12-23T09:00:00Z';
	const listed = today([{ key: 'fresh', items: [item('a'), { ...item('b'), reason: 'new', calls_from: from } as never, item('c')] }]);
	it('is listed, muted, and never offered next', () => {
		const q = queueOf(listed, at);
		expect(q.map((r) => !!r.held)).toEqual([false, true, false]);
		expect(q[1].calls_from).toBe(from);
		expect(position(q, 'a').next?.id).toBe('c');
		expect(position(q, 'c').next?.id).toBe('a');
	});

	it('is held only for a Call: a reply or a due Email is offered next', () => {
		const q = queueOf(
			today([{ key: 'replied', items: [item('a'), { ...item('r'), calls_from: from, replied_on: 'whatsapp' } as never, { ...item('e'), calls_from: from, follow_up_on: '2026-12-23', follow_up_action: 'email' } as never] }]),
			at
		);
		expect(q.map((r) => !!r.held)).toEqual([false, false, false]);
		expect(position(q, 'a').next?.id).toBe('r');
	});

	it('wakes up once its calls_from has passed', () => {
		const q = queueOf(listed, { day: at.day, now: Date.parse(from) + 1 });
		expect(q.some((r) => r.held)).toBe(false);
	});

	it('at the end of the queue says when the held leads can be called', () => {
		const q = queueOf(today([{ key: 'fresh', items: [item('a'), { ...item('b'), calls_from: '2026-12-23T11:00:00Z' } as never, { ...item('c'), calls_from: from } as never] }]), at);
		// Only "a" is callable: once it is done, nobody else is, and the held ones say from when.
		const done = q.map((r) => (r.id === 'a' ? { ...r, done: true } : r));
		expect(finished(done, 'a')).toBe(true);
		expect(heldUntil(done, 'a')).toBe(from);
		expect(heldUntil(queueOf(today([{ key: 'fresh', items: [item('a')] }]), at), 'a')).toBeNull();
	});

	it("keeps calls_from when Today is read again", () => {
		const q = mergeQueue(queueOf(listed, at), queueOf(listed, at));
		expect(q.find((r) => r.id === 'b')?.calls_from).toBe(from);
	});
});
