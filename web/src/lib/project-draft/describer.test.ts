import { describe, expect, it } from 'vitest';
import { Describer } from './describer.svelte';
import type { DraftRef } from './helper';

const json = (body: unknown, status = 200) =>
	new Response(JSON.stringify(body), {
		status,
		headers: { 'content-type': 'application/json' }
	});

describe('Describe the project', () => {
	it('sends a drafting message, carries the conversation on and hands each draft over', async () => {
		const sent: Record<string, unknown>[] = [];
		const drafts: DraftRef[] = [];
		const answers = [
			json({
				reply: 'When is the delivery?',
				draft: {
					id: 'd1',
					href: '/projects/new?draft=d1',
					ready: false,
					missing: ['delivery_date']
				},
				history: [
					{ role: 'user', text: 'a' },
					{ role: 'draft', id: 'd1' }
				]
			}),
			json({
				reply: 'Drafted.',
				draft: {
					id: 'd2',
					href: '/projects/new?draft=d2',
					ready: true,
					missing: []
				},
				history: [{ role: 'draft', id: 'd2' }]
			})
		];
		const d = new Describer(
			async (body) => {
				sent.push(body as Record<string, unknown>);
				return answers.shift()!;
			},
			(ref) => {
				drafts.push(ref);
			}
		);
		d.text = '  Spring film for Kestrel  ';
		expect(await d.send()).toBe(true);
		expect(sent[0]).toMatchObject({
			flow: 'draft',
			history: [],
			text: 'Spring film for Kestrel',
			context: { route: '/projects/new' }
		});
		expect(d.reply).toBe('When is the delivery?');
		expect(d.text).toBe('');
		d.text = '26 Feb';
		await d.send();
		expect(sent[1].history).toEqual([
			{ role: 'user', text: 'a' },
			{ role: 'draft', id: 'd1' }
		]);
		expect(drafts.map((x) => x.id)).toEqual(['d1', 'd2']);
	});

	it('tells the helper which draft is on the page, saved first', async () => {
		const sent: { context: { draftId?: string } }[] = [];
		const order: string[] = [];
		const d = new Describer(
			async (body) => {
				order.push('sent');
				sent.push(body as { context: { draftId?: string } });
				return json({ reply: 'Moved to 5 March.', draft: { id: 'd1', href: '/projects/new?draft=d1', ready: true, missing: [] }, history: [] });
			},
			() => {},
			async () => {
				order.push('saved');
				return 'd1';
			}
		);
		d.text = 'Move the delivery to 5 March';
		expect(await d.send()).toBe(true);
		expect(order).toEqual(['saved', 'sent']);
		expect(sent[0].context.draftId).toBe('d1');
		// A page that could not be saved stops nothing.
		const offline = new Describer(
			async () => json({ reply: 'Hello.', history: [] }),
			() => {},
			() => Promise.reject(new Error('offline'))
		);
		offline.text = 'x';
		expect(await offline.send()).toBe(true);
	});

	it('keeps what was typed when the helper cannot answer', async () => {
		const d = new Describer(
			async () => json({ error: 'not_found' }, 404),
			() => {}
		);
		d.text = 'Spring film';
		expect(await d.send()).toBe(false);
		expect(d.failed).toBe(true);
		expect(d.text).toBe('Spring film');
		const offline = new Describer(
			async () => {
				throw new Error('offline');
			},
			() => {}
		);
		offline.text = 'x';
		expect(await offline.send()).toBe(false);
		expect(offline.reply).toMatch(/could not reach the server/);
		expect(
			await new Describer(
				async () => json({}),
				() => {}
			).send()
		).toBe(false);
	});
});
