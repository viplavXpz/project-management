import { describe, expect, it } from 'vitest';
import { confirmState } from '$lib/ui/confirm.svelte';
import { giveAnyway, otherMarketAsked } from './other-market';

const answer = (status: number, body: unknown) => new Response(JSON.stringify(body), { status });

describe('the other-market question', () => {
	it("reads the server's question from a 409 other_market only", async () => {
		const q = 'This lead is India. Give it to Rina Rep (International)?';
		expect(await otherMarketAsked(answer(409, { error: 'other_market', message: q }))).toBe(q);
		expect(await otherMarketAsked(answer(409, { code: 'other_market', message: q }))).toBe(q);
		expect(await otherMarketAsked(answer(409, { error: 'duplicate', message: 'x' }))).toBeNull();
		expect(await otherMarketAsked(answer(422, { error: 'other_market', message: q }))).toBeNull();
		expect(await otherMarketAsked(null)).toBeNull();
	});

	it('asks it with "Give it"', async () => {
		const asked = giveAnyway('Give it to Mo Rep (no market yet)?');
		expect(confirmState.current).toMatchObject({ title: 'Give it to Mo Rep (no market yet)?', confirmLabel: 'Give it' });
		confirmState.current!.resolve(true);
		expect(await asked).toBe(true);
		confirmState.current = null;
	});
});
