import { describe, expect, it, vi } from 'vitest';

vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
vi.mock('$lib/live/connection.svelte', () => ({ isLiveHealthy: () => false, onLive: () => () => {} }));

// Runes are not compiled here: plain values are enough for the order of the reads.
vi.stubGlobal('$state', Object.assign((v: unknown) => v, { snapshot: (v: unknown) => v, raw: (v: unknown) => v }));
const { CommentStore } = await import('./store.svelte');

const page = (full: boolean, comments: object[], cursor: string) =>
	({ comments, removed: [], full, cursor, conflicts: [], disputes: [], composer: { allowed: true }, current_version: null, may_hold_back: false }) as object;

describe('a full read and a live poll at the same time', () => {
	// "Looks good" is saved, the whole list is read again, and the live update asks for the changes: the changes
	// do not name the mark (it is not part of the comment), so they must never replace the full list.
	it('never loses what only the full list says', async () => {
		const waiting: { url: string; answer: (body: object) => void }[] = [];
		const fetcher = ((url: string) =>
			new Promise<Response>((resolve) =>
				waiting.push({ url: String(url), answer: (b) => resolve(new Response(JSON.stringify(b), { headers: { 'content-type': 'application/json' } })) })
			)) as unknown as typeof fetch;
		const store = new CommentStore({
			project: 'p',
			version: 'v',
			side: 'client',
			fetch: fetcher,
			initial: page(true, [{ id: 'a', pending_verdict: null }], 'c1') as never
		});
		const full = store.refresh();
		await vi.waitFor(() => expect(waiting).toHaveLength(1));
		const poll = store.poll();
		await new Promise((r) => setTimeout(r, 5));
		// Whatever was asked meanwhile answers first, without the mark.
		for (const w of waiting.filter((x) => x.url.includes('since='))) w.answer(page(false, [], 'c2'));
		await new Promise((r) => setTimeout(r, 5));
		waiting[0].answer(page(true, [{ id: 'a', pending_verdict: true }], 'c2'));
		await full;
		for (let i = 0; i < 5; i++) {
			await new Promise((r) => setTimeout(r, 2));
			for (const w of waiting.slice(1)) w.answer(page(false, [], 'c3'));
		}
		await poll;
		expect((store.comments[0] as unknown as { pending_verdict: boolean }).pending_verdict).toBe(true);
	});
});
