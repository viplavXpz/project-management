import { describe, expect, it } from 'vitest';
import { buildBody, consentSentence, interpret, warningSentences } from './change';

const bar = { kind: 'task' as const, id: 't1', start: '2026-12-03', end: '2026-12-07', people: ['a'] };

function res(status: number, body: unknown): Response {
	return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
}

describe('the request', () => {
	it('sends what the person saw and the consents given', () => {
		expect(buildBody(bar, { dates: { start: '2026-12-04', end: '2026-12-08' } }, ['extends_milestone'])).toEqual({
			item: { kind: 'task', id: 't1' },
			dates: { start: '2026-12-04', end: '2026-12-08' },
			expected: { start: '2026-12-03', end: '2026-12-07', assignees: ['a'] },
			accept: ['extends_milestone']
		});
		expect(buildBody({ ...bar, kind: 'band', id: 'm1' }, { assignee: { from: 'a', to: null } }, [])).toMatchObject({
			item: { kind: 'milestone', id: 'm1' },
			assignee: { from: 'a', to: null }
		});
	});
});

describe('the answer', () => {
	it('applied: refresh, with the warnings said in words', async () => {
		const out = await interpret(
			res(200, {
				status: 'applied',
				plan_status: 'draft',
				shifted_tasks: 0,
				released: [],
				warnings: [{ type: 'non_working_day', date: '2026-12-06', holiday: null }]
			})
		);
		expect(out.kind).toBe('applied');
		if (out.kind === 'applied') expect(out.warnings).toHaveLength(1);
	});

	it('needs_consent: asks, with the consents and the crossing', async () => {
		const out = await interpret(res(200, { status: 'needs_consent', needs: ['withdraws_sent_plan'], warnings: [] }));
		expect(out).toMatchObject({ kind: 'consent', needs: ['withdraws_sent_plan'] });
		const crossing = {
			milestone: 'm',
			milestone_name: 'Layout review',
			agreed: '2026-12-12',
			wanted: '2026-12-14',
			wanted_span: { start: '2026-12-10', end: '2026-12-14' },
			can_request: true,
			can_record: false
		};
		const c = await interpret(res(200, { status: 'needs_consent', needs: [], crossing, warnings: [] }));
		expect(c).toMatchObject({ kind: 'crossing', crossing: { wanted: '2026-12-14' } });
	});

	it('409: refresh and say someone else changed it', async () => {
		const out = await interpret(res(409, { error: 'schedule_changed' }));
		expect(out.kind).toBe('stale');
		if (out.kind === 'stale') expect(out.message).toMatch(/Someone else/);
	});

	it('404 is stale too, 422 snaps back with its sentence', async () => {
		expect((await interpret(res(404, { error: 'not_found' }))).kind).toBe('stale');
		const out = await interpret(res(422, { error: 'tasks_outside_milestone' }));
		expect(out.kind).toBe('refused');
		if (out.kind === 'refused') expect(out.message.length).toBeGreaterThan(10);
	});
});

describe('warnings in words', () => {
	const names = new Map([
		['a', 'Asha'],
		['r', 'Ravi']
	]);
	const items = new Map([['x', 'Nova stills']]);
	it('names the person, the days and the other work', () => {
		const out = warningSentences(
			[
				{ type: 'double_booked', person: 'a', start: '2026-12-03', end: '2026-12-05', with: [{ kind: 'task', id: 'x' }] },
				{ type: 'non_working_day', date: '2026-12-06', holiday: null },
				{ type: 'non_working_day', date: '2026-12-25', holiday: 'Christmas' },
				{ type: 'past_access_end', person: 'a', ends_on: '2026-12-04' }
			],
			names,
			items,
			(span) => ['Ravi', 'Meera'].slice(0, span.start ? 2 : 0)
		);
		expect(out[0]).toBe('Asha is now double-booked 3–5 Dec with Nova stills · 2 others free then: Ravi, Meera');
		expect(out[1]).toBe('6 Dec is not a working day.');
		expect(out[2]).toBe('25 Dec is a holiday (Christmas).');
		expect(out[3]).toBe("Asha's access to the studio ends on 4 Dec.");
	});
});

describe('consents in words (P-5, QA-2)', () => {
	const ctx = { milestoneName: 'Lighting', barName: 'Rig' };
	it('says the project plan goes back to draft', () => {
		expect(consentSentence('withdraws_sent_plan', ctx)).toBe(
			"This project's plan is waiting for the client's confirmation. Changing Lighting takes the plan back to draft: you will send it to them again."
		);
	});

	it('names the date the milestone stretches to', () => {
		expect(consentSentence('extends_milestone', { ...ctx, grows: { start: '2026-12-01', end: '2026-12-14' }, was: { start: '2026-12-01', end: '2026-12-10' } })).toBe(
			'This also stretches Lighting to end on 14 Dec, to cover Rig.'
		);
		expect(consentSentence('extends_milestone', { ...ctx, grows: { start: '2026-11-27', end: '2026-12-10' }, was: { start: '2026-12-01', end: '2026-12-10' } })).toBe(
			'This also stretches Lighting to start on 27 Nov, to cover Rig.'
		);
		expect(consentSentence('extends_milestone', ctx)).toBe('This also stretches Lighting to cover Rig.');
	});

	it('names who loses access with their last work', () => {
		expect(consentSentence('removes_access', { ...ctx, person: 'Arjun' })).toBe(
			'Arjun has no other work on this project, so this ends their access to it. They get it back when they are given work here again.'
		);
		expect(consentSentence('removes_access', ctx)).toMatch(/^This person has no other work/);
	});

	it('keeps the person a removal names', async () => {
		const res = new Response(
			JSON.stringify({ status: 'needs_consent', needs: ['removes_access'], removes_access: { id: 'a', name: 'Arjun' }, warnings: [] }),
			{ status: 200 }
		);
		expect(await interpret(res)).toMatchObject({ kind: 'consent', needs: ['removes_access'], removesAccess: { id: 'a', name: 'Arjun' } });
	});
});
