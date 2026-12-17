import { describe, expect, it } from 'vitest';
import type { EmailThread } from '../google/types';
import type { WaMessage } from '../whatsapp/types';
import { applyFilter, byDay, countByGroup, fromEntry, horizonOf, mergeActivity } from './activity';
import type { TimelineItem } from './types';

const entry = (over: Partial<TimelineItem>): TimelineItem => ({
	id: 'e1',
	at: '2026-12-15T12:10:00Z',
	actor_id: 'u1',
	actor_name: 'Ravi Rep',
	kind: 'note',
	summary: '',
	data: {},
	ref_id: null,
	...over
});

const wa = (over: Partial<WaMessage>): WaMessage => ({
	id: 'w1',
	direction: 'in',
	body: 'Is Thursday good for a call?',
	template: null,
	status: 'read',
	error: null,
	sent_by: null,
	at: '2026-12-16T03:42:00Z',
	media: null,
	...over
});

describe('one Activity list (owner, 16 Dec)', () => {
	it('words a call by how it went, with the try or the status it left', () => {
		const no = fromEntry(entry({ kind: 'call', summary: 'No response. No answer, attempt 2.', data: { connected: false, attempt: 2 }, ref_id: 'c1' }), 6);
		expect([no.title, no.detail, no.group, no.callId]).toEqual(['No answer', 'try 2 of 6', 'calls', 'c1']);
		const yes = fromEntry(entry({ kind: 'call', summary: 'Call back. Wants a quote.', data: { connected: true, to: 'CB', to_label: 'Call back', remark: 'Wants a quote.' } }));
		expect([yes.title, yes.detail, yes.body]).toEqual(['Answered', 'Call back', 'Wants a quote.']);
		// An old entry without the stored name: the summary's words, never the key.
		const old = fromEntry(entry({ kind: 'call', summary: 'Call back. Wants a quote.', data: { connected: true, to: 'CB' } }));
		expect(old.detail).toBe('Call back');
		const missed = fromEntry(entry({ kind: 'call', summary: 'Missed call', data: { direction: 'in' } }));
		expect(missed.title).toBe('Missed call');
	});

	it('shows their WhatsApp reply, which the history alone never had', () => {
		const items = mergeActivity({
			entries: [entry({ id: 'n1', kind: 'note', summary: 'Bring the chimney render.', at: '2026-12-15T12:40:00Z' })],
			whatsapp: [wa({})],
			threads: [],
			name: 'Ankit Shah'
		});
		expect(items.map((i) => i.title)).toEqual(['WhatsApp from Ankit', 'Note']);
		expect(items[0].bubble).toBe('in');
	});

	it('shows a send once, as the message, and keeps a brochure’s name', () => {
		const sentWa = wa({ id: 'w2', direction: 'out', body: 'Here is our reel.', status: 'read', sent_by: 'Ravi Rep', at: '2026-12-15T05:35:00Z' });
		const mail: EmailThread = {
			id: 't1',
			subject: 'CGI films for Brightleaf',
			last_at: '2026-12-14T11:01:00Z',
			mine: true,
			messages: [{ id: 'm1', direction: 'out', from: 'Ravi Rep', to: ['a@b.example'], at: '2026-12-14T11:01:00Z', snippet: 'Please find', body_text: 'Please find our brochure.', has_attachments: true }]
		};
		const items = mergeActivity({
			entries: [
				entry({ id: 't-wa', kind: 'whatsapp', summary: 'Sent a WhatsApp message.', data: { direction: 'out' }, ref_id: 'w2', at: sentWa.at }),
				entry({ id: 't-br', kind: 'email', summary: 'Brochure sent: Studio reel', data: { direction: 'out', brochure: true }, ref_id: 'm1', at: '2026-12-14T11:01:00Z' })
			],
			whatsapp: [sentWa],
			threads: [mail],
			name: 'Priya Nair'
		});
		expect(items.map((i) => [i.title, i.detail])).toEqual([
			['WhatsApp sent', 'read'],
			['Brochure sent', 'Studio reel · CGI films for Brightleaf']
		]);
	});

	it('keeps STOP and a bounce, which no message carries', () => {
		const items = mergeActivity({
			entries: [
				entry({ id: 's', kind: 'whatsapp', summary: 'Replied STOP. No more WhatsApp messages.', data: { opt_out: true }, ref_id: 'w9' }),
				entry({ id: 'b', kind: 'email', summary: 'Email bounced', data: { bounced: true } })
			],
			whatsapp: [wa({ id: 'w9', body: 'STOP' })],
			threads: [],
			name: 'Priya'
		});
		expect(items.map((i) => i.title).sort()).toEqual(['Email bounced', 'WhatsApp', 'WhatsApp from Priya']);
	});

	it('filters and counts by kind; status changes and moves are Changes', () => {
		const items = mergeActivity({
			entries: [
				entry({ id: 'a', kind: 'call', data: { connected: false, attempt: 1 } }),
				entry({ id: 'b', kind: 'status', summary: 'Status set to Call back' }),
				entry({ id: 'c', kind: 'owner', summary: 'Moved to Ravi Rep' }),
				entry({ id: 'd', kind: 'note', summary: 'x' })
			],
			whatsapp: [],
			threads: [],
			name: 'P'
		});
		const c = countByGroup(items);
		expect([c.all, c.calls, c.changes, c.notes, c.whatsapp]).toEqual([4, 1, 2, 1, 0]);
		expect(applyFilter(items, 'changes')).toHaveLength(2);
	});

	it('groups by day, newest first, with Today and Yesterday named', () => {
		const items = mergeActivity({
			entries: [entry({ id: 'a', at: '2026-12-15T12:10:00Z' }), entry({ id: 'b', at: '2026-12-14T10:50:00Z' })],
			whatsapp: [wa({ at: '2026-12-16T03:42:00Z' })],
			threads: [],
			name: 'P'
		});
		const days = byDay(items, 'Asia/Kolkata', new Date('2026-12-16T08:30:00Z'));
		expect(days.map((d) => d.heading)).toEqual(['Today · Wed 16 Dec', 'Yesterday · Tue 15 Dec', 'Mon 14 Dec']);
	});

	it('stops at the oldest moment every source with more has reached', () => {
		expect(
			horizonOf([
				{ oldest: '2026-12-10T00:00:00Z', more: true },
				{ oldest: '2026-12-12T00:00:00Z', more: true },
				{ oldest: '2026-12-14T00:00:00Z', more: false }
			])
		).toBe('2026-12-12T00:00:00Z');
		expect(horizonOf([{ oldest: '2026-12-10T00:00:00Z', more: false }])).toBeNull();
		const items = mergeActivity({
			entries: [entry({ id: 'new', at: '2026-12-13T00:00:00Z' }), entry({ id: 'old', at: '2026-12-11T00:00:00Z' })],
			whatsapp: [],
			threads: [],
			name: 'P',
			horizon: '2026-12-12T00:00:00Z'
		});
		expect(items.map((i) => i.key)).toEqual(['t:new']);
	});
});
