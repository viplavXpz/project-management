import { describe, expect, it } from 'vitest';
import type { WaThread } from '../whatsapp/types';
import { readOlder } from './activity';
import type { TimelinePage } from './types';

/** A promise the test settles by hand, to play a slow network. */
function later<T>() {
	let settle!: (v: T) => void;
	const promise = new Promise<T>((r) => (settle = r));
	return { promise, settle };
}

const page = (id: string): TimelinePage => ({
	items: [{ id, at: '2026-12-10T10:00:00Z', actor_id: null, actor_name: null, kind: 'note', summary: id, data: {}, ref_id: null }],
	next_before: null
});

const thread = (id: string): WaThread =>
	({
		messages: [{ id, direction: 'in', body: id, template: null, status: 'read', error: null, sent_by: null, at: '2026-12-09T10:00:00Z', media: null }],
		window: { state: 'template_required' },
		opted_out: false,
		do_not_contact: false
	}) as unknown as WaThread;

describe('Show older on a page reused from lead to lead (review I-5)', () => {
	it('drops a history page that comes back after the rep moved to the next lead', async () => {
		let shown = 'lead-a';
		const slow = later<TimelinePage | null>();
		const asked: string[] = [];
		const press = readOlder(
			'lead-a',
			() => shown,
			{ before: 'cursor-a', waBefore: 'wa-a-oldest' },
			{
				timeline: (id) => (asked.push(`timeline:${id}`), slow.promise),
				whatsapp: async (id) => (asked.push(`wa:${id}`), thread('wa-of-a'))
			}
		);
		shown = 'lead-b'; // Skip / Save and next while the page is on its way.
		slow.settle(page('entry-of-a'));
		const got = await press;
		expect(got).toEqual({ timeline: null, whatsapp: null });
		// Nothing more is asked for lead A once the page shows lead B.
		expect(asked).toEqual(['timeline:lead-a']);
	});

	it('drops WhatsApp messages that come back for the lead before', async () => {
		let shown = 'lead-a';
		const slow = later<WaThread | null>();
		const press = readOlder(
			'lead-a',
			() => shown,
			{ before: null, waBefore: 'wa-a-oldest' },
			{ timeline: async () => page('x'), whatsapp: () => slow.promise }
		);
		shown = 'lead-b';
		slow.settle(thread('wa-of-a'));
		expect(await press).toEqual({ timeline: null, whatsapp: null });
	});

	it('brings both pages while the same lead is shown', async () => {
		const got = await readOlder(
			'lead-a',
			() => 'lead-a',
			{ before: 'cursor-a', waBefore: 'wa-a-oldest' },
			{ timeline: async (id, before) => page(`${id}/${before}`), whatsapp: async (id, before) => thread(`${id}/${before}`) }
		);
		expect(got.timeline?.items[0].id).toBe('lead-a/cursor-a');
		expect(got.whatsapp?.messages[0].id).toBe('lead-a/wa-a-oldest');
		// Nothing left to read: nothing is asked.
		const none = await readOlder('lead-a', () => 'lead-a', { before: null, waBefore: null }, {
			timeline: () => Promise.reject(new Error('not asked')),
			whatsapp: () => Promise.reject(new Error('not asked'))
		});
		expect(none).toEqual({ timeline: null, whatsapp: null });
	});
});
