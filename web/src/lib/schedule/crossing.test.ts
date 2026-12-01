import { describe, expect, it } from 'vitest';
import { buildBody, interpret } from './change';
import {
	askedSentence,
	blockedSentence,
	crossingChoices,
	crossingIntro,
	extendsSentence,
	offersSplit,
	reassignFrom,
	recordSummary,
	recordedSentence
} from './crossing';
import type { Crossing } from './change';

const base: Crossing = {
	milestone: 'm1',
	milestone_name: 'Lighting review',
	agreed: '2026-12-12',
	wanted: '2026-12-14',
	wanted_span: { start: '2026-12-03', end: '2026-12-14' },
	can_request: true,
	can_record: true
};

describe('which choices show', () => {
	it('shows each choice only to someone who may make it', () => {
		expect(crossingChoices(base)).toEqual({ ask: true, record: true, blocked: null });
		expect(crossingChoices({ ...base, can_record: false })).toEqual({ ask: true, record: false, blocked: null });
		expect(crossingChoices({ ...base, can_request: false, can_record: false })).toEqual({
			ask: false,
			record: false,
			blocked: null
		});
	});

	it('shows neither while the plan waits or a change waits', () => {
		for (const blocked of ['plan_sent', 'request_pending']) {
			expect(crossingChoices({ ...base, blocked })).toEqual({ ask: false, record: false, blocked });
		}
		expect(blockedSentence('plan_sent')).toMatch(/waiting for the client's confirmation/);
		expect(blockedSentence('request_pending')).toMatch(/already waiting for the client/);
	});
});

describe('the words', () => {
	it('says the client date and the end the change would give it (P-6)', () => {
		expect(crossingIntro(base)).toBe("Lighting review's client date is 12 Dec. This would move Lighting review's end to 14 Dec.");
		// A task's drag moves its milestone's end: the milestone is named.
		expect(crossingIntro({ ...base, task_name: 'Blocking' })).toBe(
			"Lighting review's client date is 12 Dec. This would move Lighting review's end to 14 Dec."
		);
	});

	it('says exactly what happens when the client agrees (C-1, P-1)', () => {
		// A milestone lands on the span it was dropped on (a shift carries its tasks).
		expect(askedSentence(base)).toBe(
			'Asked the client to move Lighting review to 14 Dec. When they agree, Lighting review moves to 3–14 Dec.'
		);
		// A task lands on its span and stretches its milestone, which is named.
		expect(askedSentence({ ...base, task_name: 'Blocking', wanted_span: { start: '2026-12-09', end: '2026-12-14' } })).toBe(
			'Asked the client to move Lighting review to 14 Dec. When they agree, Blocking moves to 9–14 Dec and Lighting review stretches to end on 14 Dec.'
		);
	});

	it('offers "split it into tasks" only for a milestone without tasks (P-6)', () => {
		expect(offersSplit({ kind: 'milestone' }, 0)).toBe(true);
		expect(offersSplit({ kind: 'milestone' }, 3)).toBe(false);
		expect(offersSplit({ kind: 'task' }, 0)).toBe(false);
		expect(offersSplit({ kind: 'band' }, 0)).toBe(false);
	});

	it('summarises what recording means, never "override"', () => {
		expect(recordSummary(base)).toBe('The client agreed to move Lighting review from 12 Dec to 14 Dec.');
		expect(recordedSentence(base)).toBe("Recorded for the client: Lighting review's client date is now 14 Dec.");
		for (const s of [recordSummary(base), recordedSentence(base), askedSentence(base)]) {
			expect(s).not.toMatch(/override|force|proxy/i);
		}
	});

	it('names the stretch a task would cause', () => {
		expect(extendsSentence(base, [])).toBeNull();
		expect(extendsSentence(base, ['extends_milestone'])).toBe('This also stretches Lighting review to end on 14 Dec.');
	});
});

describe('giving it to someone free', () => {
	it('replaces the person the bar was dragged from, or its one person', () => {
		expect(reassignFrom({ people: ['a'] }, { assignee: { from: 'b', to: 'c' } })).toBe('b');
		expect(reassignFrom({ people: ['a'] }, {})).toBe('a');
		expect(reassignFrom({ people: [] }, {})).toBeNull();
		// Several people and no drag between rows: the new person is added.
		expect(reassignFrom({ people: ['a', 'b'] }, {})).toBeNull();
	});
});

describe('the request and the answer', () => {
	const bar = { kind: 'milestone' as const, id: 'm1', start: '2026-12-03', end: '2026-12-10', people: [] };
	it('carries the choice', () => {
		const parts = { dates: { start: '2026-12-03', end: '2026-12-14' } };
		expect(buildBody(bar, parts, [], { mode: 'ask', reason: 'More time' })).toMatchObject({
			crossing: { mode: 'ask', reason: 'More time' }
		});
		const agreed = { via: 'call', agreed_on: '2026-11-30', note: 'On the call' };
		expect(buildBody(bar, parts, ['extends_milestone'], { mode: 'record', agreed })).toMatchObject({
			accept: ['extends_milestone'],
			crossing: { mode: 'record', agreed }
		});
		expect(buildBody(bar, parts, [])).not.toHaveProperty('crossing');
	});

	it('keeps the consents a record would need, and what was asked or recorded', async () => {
		const res = (body: unknown) => new Response(JSON.stringify(body), { status: 200 });
		const c = await interpret(res({ status: 'needs_consent', needs: ['extends_milestone'], crossing: base, warnings: [] }));
		expect(c).toMatchObject({ kind: 'crossing', needs: ['extends_milestone'] });
		const a = await interpret(
			res({ status: 'applied', plan_status: 'confirmed', shifted_tasks: 0, released: [], requested: 'r1', warnings: [] })
		);
		expect(a).toMatchObject({ kind: 'applied', requested: 'r1', recorded: null });
	});
});
