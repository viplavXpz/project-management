import { describe, expect, it, vi } from 'vitest';
import {
	checkedLine,
	recordKind,
	recordPayload,
	sendPayload,
	submitBatch,
	submitSend,
	type BatchShown
} from './dialogs';

const agreed = { via: 'call' as const, agreed_on: '2026-12-02', note: 'Agreed on the call.' };

describe('send_payload_is_what_was_shown', () => {
	it('sends the ids the dialog showed, what is ticked of them, and the round it named', () => {
		const shown: BatchShown = { comments: ['c1', 'c2'], verdicts: ['v1'] };
		expect(sendPayload(shown, ['c2', 'gone'], ['i1'], 1)).toEqual({
			drafts: ['c1', 'c2'],
			chosen: ['c2'],
			verdicts: ['v1'],
			approve_items: ['i1'],
			joins_round: 1
		});
		expect(sendPayload(shown, ['c1'], [], null)).not.toHaveProperty('joins_round');
	});
	it('reads round_changed: what it would use now, and nothing was sent', async () => {
		const body = { error: 'round_changed', joins_round: null, round_next: { number: 2, limit: 3, extra: false } };
		const fetchFn = (async () => new Response(JSON.stringify(body), { status: 409 })) as unknown as typeof fetch;
		const a = await submitSend(fetchFn, '/send', {});
		expect(a.changed).toBeNull();
		expect(a.round).toEqual({ joins_round: null, round_next: { number: 2, limit: 3, extra: false } });
	});
});

describe('record_payload_is_what_was_shown', () => {
	it('sends the logged comments and checkable comments shown, the checks given and the agreement', () => {
		const shown: BatchShown = { comments: ['l1'], verdicts: ['a1', 'a2'] };
		expect(recordPayload(shown, { a1: true, a2: false }, { i2: true }, agreed)).toEqual({
			logged: ['l1'],
			checkable: ['a1', 'a2'],
			verdicts: [{ comment_id: 'a1', verified: true }],
			approve_items: ['i2'],
			agreed
		});
	});
});

describe('batch_changed_rerenders', () => {
	it('answers the current lists on 409, then sends them next time', async () => {
		const calls: unknown[] = [];
		const fetchFn = vi.fn(async (_url: string, init?: RequestInit) => {
			calls.push(JSON.parse(String(init?.body)));
			if (calls.length === 1) {
				return new Response(JSON.stringify({ error: 'batch_changed', drafts: ['c1', 'c3'], verdicts: [] }), {
					status: 409,
					headers: { 'content-type': 'application/json' }
				});
			}
			return new Response(JSON.stringify({ number: 2, extra: false, rounds_used: 2, milestone_done: false }), {
				status: 200,
				headers: { 'content-type': 'application/json' }
			});
		}) as unknown as typeof fetch;
		let shown: BatchShown = { comments: ['c1'], verdicts: [] };
		const first = await submitBatch(fetchFn, '/send', sendPayload(shown, ['c1'], [], null), 'drafts');
		expect(first.changed).toEqual({ comments: ['c1', 'c3'], verdicts: [] });
		expect(first.res.status).toBe(409);
		shown = first.changed!;
		const second = await submitBatch(fetchFn, '/send', sendPayload(shown, ['c1'], [], null), 'drafts');
		expect(second.changed).toBeNull();
		expect(calls[1]).toEqual({ drafts: ['c1', 'c3'], chosen: ['c1'], verdicts: [], approve_items: [] });
	});

	it('reads the logged list of a recorded round', async () => {
		const fetchFn = (async () =>
			new Response(JSON.stringify({ error: 'batch_changed', logged: ['l2'], verdicts: ['a1'] }), {
				status: 409
			})) as unknown as typeof fetch;
		const r = await submitBatch(fetchFn, '/record', {}, 'logged');
		expect(r.changed).toEqual({ comments: ['l2'], verdicts: ['a1'] });
	});
});

describe('recorded answer without comments (gate P-2)', () => {
	it('records a round with logged comments, an answer with checks or approvals only, else nothing', () => {
		expect(recordKind({ comments: ['l1'], verdicts: [] }, {}, {})).toBe('round');
		expect(recordKind({ comments: [], verdicts: ['a1'] }, { a1: true }, {})).toBe('answer');
		expect(recordKind({ comments: [], verdicts: ['a1'] }, { a1: false }, { i1: true })).toBe('answer');
		expect(recordKind({ comments: [], verdicts: ['a1'] }, { a1: false }, { i1: false })).toBe('nothing');
		// A tick on a comment the dialog no longer lists does not count.
		expect(recordKind({ comments: [], verdicts: [] }, { gone: true }, {})).toBe('nothing');
	});
});

describe('send_dialog_wording', () => {
	it('has no double colon in a check line (P-16)', () => {
		const line = checkedLine('#4 · Riya: Make the cap darker');
		expect(line).toBe('Looks good · #4 · Riya: Make the cap darker');
		expect(line.match(/:/g)).toHaveLength(1);
	});
});
