import { describe, expect, it } from 'vitest';
import type { WaThread } from '../whatsapp/types';
import { keepOlder, readOlder } from './activity';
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

describe('a reload of the first page keeps the older pages shown (review minor 9)', () => {
	const entry = (id: string, at: string): TimelinePage['items'][number] => ({
		id,
		at,
		actor_id: null,
		actor_name: null,
		kind: 'note',
		summary: id,
		data: {},
		ref_id: null
	});
	// First page e5..e4 (next: cursor-1), an older page e3..e2 shown (next: cursor-2).
	const first = [entry('e5', '2026-12-15T10:00:00Z'), entry('e4', '2026-12-14T10:00:00Z')];
	const older = [entry('e3', '2026-12-13T10:00:00Z'), entry('e2', '2026-12-12T10:00:00Z')];

	it('keeps them, and what a new entry pushed off the first page, with their cursor', () => {
		// A new note e6: the fresh first page is e6, e5; e4 fell off it.
		const fresh: TimelinePage = { items: [entry('e6', '2026-12-16T10:00:00Z'), first[0]], next_before: 'cursor-0' };
		const got = keepOlder(fresh, first, older, 'cursor-2');
		expect(got.older.map((i) => i.id)).toEqual(['e4', 'e3', 'e2']);
		expect(got.before).toBe('cursor-2');
	});

	it('drops an entry deleted from the first page, and never shows one twice', () => {
		const fresh: TimelinePage = { items: [first[0], older[0]], next_before: 'cursor-x' };
		const got = keepOlder(fresh, first, older, 'cursor-2');
		expect(got.older.map((i) => i.id)).toEqual(['e2']);
		expect(got.before).toBe('cursor-2');
	});

	it('with no older page shown, takes the fresh cursor', () => {
		const fresh: TimelinePage = { items: first, next_before: 'cursor-new' };
		expect(keepOlder(fresh, first, [], null)).toEqual({ older: [], before: 'cursor-new' });
	});

	it('when the fresh page holds everything, nothing older is left', () => {
		const fresh: TimelinePage = { items: [first[0]], next_before: null };
		expect(keepOlder(fresh, first, older, 'cursor-2')).toEqual({ older: [], before: null });
	});
});
