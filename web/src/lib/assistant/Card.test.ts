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

/** Each call takes the next answer; an `Error` is thrown, as `fetch` does when the network fails. */
function setup(answers: (Response | Error)[], c: CardView = card()) {
	const sent: { method: string; path: string; body: any }[] = [];
	const queue = [...answers];
	const waits: number[] = [];
	const run = new CardRun(
		c,
		async (method, path, body) => {
			sent.push({ method, path, body });
			const next = queue.shift();
			if (next === undefined) throw new Error(`no answer for ${method} ${path}`);
			if (next instanceof Error) throw next;
			return next;
		},
		{ wait: async (ms) => void waits.push(ms) }
	);
	return { run, sent, waits };
}

const NOTHING_CHANGED = /nothing was changed/i;
const READ = { method: 'GET', path: '/api/assistant/cards/c1', body: undefined };
const ran = (state: string, outcomes: unknown[] = []) => json({ ...card(), state, outcomes });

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
			href: '/projects/p#client-said',
			link: 'Open the record form'
		});
		// A new project: done, with a way on to its page.
		expect(outcomeWords({ n: 1, outcome: 'applied', href: '/projects/p' })).toEqual({
			kind: 'done',
			text: 'Done',
			href: '/projects/p',
			link: 'Open the project'
		});
		expect(outcomeWords({ n: 2, outcome: 'applied' })).toEqual({ kind: 'done', text: 'Done' });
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
		const used = setup([json({ error: 'card_used', message: 'x' }, 409), ran('cancelled')]);
		await used.run.confirm();
		expect(used.run.message).toBe('This change list was already used or replaced. Ask again to make a new one.');
		expect(used.run.state).toBe('cancelled');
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

	it('a_cancelled_or_expired_card_that_applied_lines_says_which_were_done', () => {
		const one = [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'asked', question: 'Which?', choices: [] }, { n: 3, outcome: 'not_applied', reason: 'x' }] as any;
		const two = [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'applied' }, { n: 3, outcome: 'not_applied', reason: 'x' }] as any;
		for (const state of ['cancelled', 'expired'] as const) {
			const part = new CardRun(card({ state, outcomes: one }), vi.fn()).stateLine;
			expect(part).not.toMatch(NOTHING_CHANGED);
			expect(part).toMatch(/line 1 was done/i);
			const more = new CardRun(card({ state, outcomes: two }), vi.fn()).stateLine;
			expect(more).not.toMatch(NOTHING_CHANGED);
			expect(more).toMatch(/lines 1 and 2 were done/i);
		}
		expect(new CardRun(card({ state: 'cancelled', outcomes: one }), vi.fn()).stateLine).toBe(
			'Cancelled. Line 1 was done. The other lines were not applied.'
		);
		expect(new CardRun(card({ state: 'expired', outcomes: one }), vi.fn()).stateLine).toBe(
			'Expired after 30 minutes. Line 1 was done. The other lines were not applied.'
		);
		// A card that applied nothing still says so.
		const none = [{ n: 1, outcome: 'not_applied', reason: 'x' }] as any;
		expect(new CardRun(card({ state: 'cancelled', outcomes: none }), vi.fn()).stateLine).toBe('Cancelled. Nothing was changed.');
	});

	it('cancelling_an_asked_card_that_applied_a_line_says_so', async () => {
		const asked = [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'asked', question: 'Which?', choices: [] }] as any;
		const { run } = setup([new Response(null, { status: 204 })], card({ state: 'asked', outcomes: asked }));
		await run.cancel();
		expect(run.state).toBe('cancelled');
		expect(run.stateLine).toBe('Cancelled. Line 1 was done. The other lines were not applied.');
	});

	it('a_503_on_confirm_reads_the_card_back_and_shows_its_outcomes', async () => {
		const outcomes = [
			{ n: 1, outcome: 'applied' },
			{ n: 2, outcome: 'applied' },
			{ n: 3, outcome: 'not_applied', reason: 'Not run.' }
		];
		const { run, sent, waits } = setup([
			new Response('upstream gone', { status: 503 }),
			// Still running: read again a little later.
			ran('applying', [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'waiting' }]),
			ran('done', outcomes)
		]);
		await run.confirm();
		expect(sent.slice(1)).toEqual([READ, READ]);
		expect(waits).toEqual([2000]);
		expect(run.state).toBe('done');
		expect(run.outcomes).toEqual(outcomes);
		expect(run.words(1)).toMatchObject({ kind: 'done' });
		expect(run.message).not.toMatch(NOTHING_CHANGED);
		expect(run.busy).toBe(false);
	});

	it('a_network_error_on_confirm_reads_the_card_back', async () => {
		const { run, sent } = setup([new TypeError('Failed to fetch'), ran('done', [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'applied' }])]);
		await run.confirm();
		expect(sent[1]).toEqual(READ);
		expect(run.state).toBe('done');
		expect(run.words(2)).toMatchObject({ kind: 'done' });
		expect(run.message).not.toMatch(NOTHING_CHANGED);
	});

	it('card_used_reads_the_card_back_and_shows_its_real_state', async () => {
		const { run, sent } = setup([json({ error: 'card_used', message: 'x' }, 409), ran('done', [{ n: 1, outcome: 'applied' }])]);
		await run.confirm();
		expect(sent[1]).toEqual(READ);
		expect(run.state).toBe('done');
		expect(run.open).toBe(false);
		expect(run.words(1)).toMatchObject({ kind: 'done' });
	});

	it('a_card_still_running_after_a_minute_says_so', async () => {
		const answers: (Response | Error)[] = [json({ error: 'internal' }, 502)];
		for (let i = 0; i < 40; i++) answers.push(ran('applying', [{ n: 1, outcome: 'applied' }]));
		const { run, waits } = setup(answers);
		await run.confirm();
		expect(run.state).toBe('applying');
		expect(waits.reduce((a, b) => a + b, 0)).toBe(60_000);
		expect(run.message).toBe('The changes are still being made. Check the page in a moment.');
		expect(run.message).not.toMatch(NOTHING_CHANGED);
	});

	it('when_even_the_read_fails_it_says_check_the_page', async () => {
		const { run } = setup([new TypeError('Failed to fetch'), new TypeError('Failed to fetch')]);
		await run.confirm();
		expect(run.message).toBe("We couldn't confirm what happened. Check the page.");
		const five = setup([json({ error: 'internal' }, 500), json({ error: 'internal' }, 500)]);
		await five.run.confirm();
		expect(five.run.message).toBe("We couldn't confirm what happened. Check the page.");
	});

	it('a_lost_answer_reads_the_card_back_too', async () => {
		const asked = {
			n: 1,
			outcome: 'asked',
			question: 'Move it anyway?',
			choices: [{ id: 'go', label: 'Go', needs_reason: false }]
		};
		const { run, sent } = setup([
			json({ state: 'asked', outcomes: [asked, { n: 2, outcome: 'waiting' }] }),
			new Response('', { status: 504 }),
			ran('done', [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'applied' }])
		]);
		await run.confirm();
		await run.answer('go');
		expect(sent[2]).toEqual(READ);
		expect(run.state).toBe('done');
		expect(run.message).not.toMatch(NOTHING_CHANGED);
	});

	it('an_interrupted_run_with_no_message_uses_the_cut_off_sentence', async () => {
		const { run } = setup([
			json({ error: 'apply_interrupted', message: '', outcomes: [{ n: 1, outcome: 'applied' }, { n: 2, outcome: 'unknown', reason: 'Unknown — check the page.' }] }, 500)
		]);
		await run.confirm();
		expect(run.state).toBe('interrupted');
		expect(run.message).toBe('The changes were cut off part of the way. Check the pages before trying again.');
	});

	it('a_switched_off_helper_says_so_and_the_card_stays_open', async () => {
		const { run } = setup([json({ error: 'assistant_off', message: 'x' }, 409), ran('open')]);
		await run.confirm();
		expect(run.message).toBe('The helper is switched off. An admin can turn it on in Settings > AI helper.');
		expect(run.state).toBe('open');
	});
});
