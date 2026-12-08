import { describe, expect, it, vi } from 'vitest';
import { CardRun, outcomeWords, type CardView } from './cardrun.svelte';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

function card(over: Partial<CardView> = {}): CardView {
	return {
		id: 'c1',
		state: 'open',
		expires_at: '2026-12-01T09:30:00.000Z',
		lines: [
			{ n: 1, text: 'Put Asha on Modelling (Alpha)', prepared: true, edit_href: '/projects/p#milestone-m' },
			{ n: 2, text: "Send Alpha's plan to the client", warning: 'The client is notified', prepared: true },
			{ n: 3, text: 'Set a milestone’s dates', warning: "This step couldn't be prepared", prepared: false }
		],
		...over
	};
}

function setup(answers: Response[], c: CardView = card()) {
	const sent: { method: string; path: string; body: any }[] = [];
	const queue = [...answers];
	const run = new CardRun(c, async (method, path, body) => {
		sent.push({ method, path, body });
		return queue.shift()!;
	});
	return { run, sent };
}

describe('the card', () => {
	it('unticking_a_line_leaves_it_out_of_confirm', async () => {
		const { run, sent } = setup([json({ outcomes: [], state: 'done' })]);
		// Prepared lines start ticked; the unprepared one never is.
		expect(run.isTicked(1)).toBe(true);
		expect(run.isTicked(2)).toBe(true);
		expect(run.isTicked(3)).toBe(false);
		run.tick(3, true);
		expect(run.isTicked(3)).toBe(false);
		run.tick(2, false);
		await run.confirm();
		expect(sent).toEqual([{ method: 'POST', path: '/api/assistant/cards/c1/confirm', body: { lines: [1] } }]);
		// Nothing ticked: nothing is sent.
		const none = setup([]);
		none.run.tick(1, false);
		none.run.tick(2, false);
		expect(none.run.canConfirm).toBe(false);
		await none.run.confirm();
		expect(none.sent).toEqual([]);
	});

	it('outcomes_render_in_words', async () => {
		const { run } = setup([
			json({
				state: 'done',
				outcomes: [
					{ n: 1, outcome: 'applied' },
					{ n: 2, outcome: 'failed', status: 409, code: 'plan_not_confirmed', message: 'x' },
					{ n: 3, outcome: 'not_applied', reason: 'Not ticked.' }
				]
			})
		]);
		await run.confirm();
		expect(run.state).toBe('done');
		expect(run.words(1)).toMatchObject({ kind: 'done', text: 'Done' });
		expect(run.words(2)).toMatchObject({
			kind: 'failed',
			text: 'The client has not confirmed a plan yet, so the final delivery cannot be marked done.'
		});
		expect(run.words(3)).toEqual({ kind: 'not_applied', text: 'Not applied: Not ticked.' });
		// A code the portal has no sentence for falls back to the server's own.
		expect(outcomeWords({ n: 1, outcome: 'failed', status: 422, code: 'strange', message: 'The server says no.' }).text).toBe(
			'The server says no.'
		);
		expect(outcomeWords({ n: 1, outcome: 'failed', status: 500, code: 'internal', message: 'boom' }).text).toMatch(/our side/);
		expect(outcomeWords({ n: 1, outcome: 'unknown', reason: 'Unknown — check the page.' })).toEqual({
			kind: 'unknown',
			text: 'Unknown — check the page.'
		});
		expect(outcomeWords({ n: 1, outcome: 'open_record_form', project_id: 'p', milestone_id: 'm' })).toMatchObject({
			kind: 'record',
			href: '/projects/p#client-said'
		});
	});

	it('an_asked_line_shows_its_choices', async () => {
		const asked = {
			n: 1,
			outcome: 'asked',
			question: 'This date was agreed with the client. Move it anyway?',
			choices: [
				{ id: 'ask_client', label: 'Ask the client', needs_reason: true },
				{ id: 'open_form', label: 'Open the record form', needs_reason: false }
			]
		};
		const { run, sent } = setup([
			json({ state: 'asked', outcomes: [asked, { n: 2, outcome: 'waiting' }, { n: 3, outcome: 'waiting' }] }),
			json({ state: 'done', outcomes: [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'applied' }, { n: 3, outcome: 'not_applied', reason: 'x' }] })
		]);
		await run.confirm();
		expect(run.state).toBe('asked');
		const a = run.asked;
		expect(a?.question).toContain('Move it anyway?');
		expect(a?.choices.map((c) => c.label)).toEqual(['Ask the client', 'Open the record form']);
		expect(run.words(2)).toMatchObject({ kind: 'waiting' });
		// A choice that needs a reason is not sent without one.
		await run.answer('ask_client');
		expect(sent.length).toBe(1);
		expect(run.message).toBe('Write the reason the client will read first.');
		await run.answer('ask_client', '  Dates moved by two days  ');
		expect(sent[1]).toEqual({
			method: 'POST',
			path: '/api/assistant/cards/c1/answer',
			body: { line: 1, choice: 'ask_client', reason: 'Dates moved by two days' }
		});
		expect(run.state).toBe('done');
		expect(run.asked).toBeNull();
	});

	it('refusals_and_cut_off_runs_say_so_in_words', async () => {
		const used = setup([json({ error: 'card_used', message: 'x' }, 409)]);
		await used.run.confirm();
		expect(used.run.message).toBe('This change list was already used or replaced. Ask again to make a new one.');
		const gone = setup([json({ error: 'card_expired' }, 410)]);
		await gone.run.confirm();
		expect(gone.run.message).toBe('This change list expired after 30 minutes. Ask again to make a new one.');
		expect(gone.run.state).toBe('expired');
		const cut = setup([
			json(
				{
					error: 'apply_interrupted',
					message: 'Step 1 was done. Step 2 may not have been.',
					outcomes: [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'unknown', reason: 'Unknown — check the page.' }, { n: 3, outcome: 'not_applied', reason: 'Not run.' }]
				},
				500
			)
		]);
		await cut.run.confirm();
		expect(cut.run.message).toBe('Step 1 was done. Step 2 may not have been.');
		expect(cut.run.state).toBe('interrupted');
		expect(cut.run.words(1)?.kind).toBe('done');
		expect(cut.run.words(2)?.kind).toBe('unknown');
		// An interrupted card with no stored outcomes: every line is unknown.
		const bare = new CardRun(card({ state: 'interrupted' }), vi.fn());
		expect([1, 2, 3].map((n) => bare.words(n)?.kind)).toEqual(['unknown', 'unknown', 'unknown']);
		// A cancelled or expired card reads as plain state.
		expect(new CardRun(card({ state: 'cancelled' }), vi.fn()).stateLine).toBe('Cancelled. Nothing was changed.');
		expect(new CardRun(card({ state: 'expired' }), vi.fn()).stateLine).toMatch(/xpired/);
	});
});
