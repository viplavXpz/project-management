import { describe, expect, it } from 'vitest';
import { confirmState } from '$lib/ui/confirm.svelte';
import { giveAnyway, otherMarketAsked, templateInUse } from './other-market';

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

describe('a template in use', () => {
	it("is the server's sentence for a 422 template_in_use only", async () => {
		const said = 'The follow-up WhatsApp uses this template, so it stays for both markets.';
		expect(await templateInUse(answer(422, { error: 'template_in_use', setting: 'follow_up', message: said }))).toBe(said);
		expect(await templateInUse(answer(422, { error: 'template_in_use', setting: 'meeting_reminders' }))).toBe('A meeting reminder uses this template: it must stay for both markets.');
		expect(await templateInUse(answer(422, { error: 'invalid_template' }))).toBeNull();
		expect(await templateInUse(answer(200, {}))).toBeNull();
	});
});
