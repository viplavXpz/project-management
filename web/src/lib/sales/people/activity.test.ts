import { describe, expect, it } from 'vitest';
import type { EmailThread } from '../google/types';
import type { WaMessage } from '../whatsapp/types';
import { ACTIVITY_ICON, NOTE_ICON, RUN_SHOW, applyFilter, filterOptions, byDay, countByGroup, foldRuns, fromEntry, horizonOf, mergeActivity, runShown, type ActivityItem } from './activity';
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
		expect(items[0].side).toBe('theirs');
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

	it('names the files an email carried (review, 17 Dec)', () => {
		const mail: EmailThread = {
			id: 't2',
			subject: 'Xperienz brochure for Brightleaf',
			last_at: '2026-12-17T11:01:00Z',
			mine: true,
			messages: [{ id: 'm2', direction: 'out', from: 'Ravi Rep', to: ['a@b.example'], at: '2026-12-17T11:01:00Z', snippet: 'Hi', body_text: 'Hi Priya', has_attachments: true }]
		};
		const items = mergeActivity({
			entries: [
				entry({ id: 't-f', kind: 'email', summary: 'Email sent: Xperienz brochure for Brightleaf', data: { direction: 'out', files: ['Brochure.pdf', 'Rates.xlsx'] }, ref_id: 'm2', at: '2026-12-17T11:01:00Z' })
			],
			whatsapp: [],
			threads: [mail],
			name: 'Priya Nair'
		});
		expect(items.map((i) => [i.title, i.detail])).toEqual([['Email sent', 'Brochure.pdf, Rates.xlsx · Xperienz brochure for Brightleaf']]);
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

describe('our side and their side (owner, 17 Dec: messages left and right)', () => {
	const mail: EmailThread = {
		id: 't1',
		subject: 'CGI films',
		last_at: '2026-12-14T11:01:00Z',
		mine: true,
		messages: [
			{ id: 'm-in', direction: 'in', from: 'Ankit', to: ['r@x.example'], at: '2026-12-14T12:00:00Z', snippet: 'Thanks', body_text: 'Thanks', has_attachments: false },
			{ id: 'm-out', direction: 'out', from: 'Ravi Rep', to: ['a@b.example'], at: '2026-12-14T11:01:00Z', snippet: 'Hello', body_text: 'Hello', has_attachments: false }
		]
	};

	it('puts their messages and emails on their side, ours on ours, and nothing else on a side', () => {
		const items = mergeActivity({
			entries: [
				entry({ id: 'n1', kind: 'note', summary: 'Bring the render.', at: '2026-12-15T12:40:00Z' }),
				entry({ id: 'c1', kind: 'call', summary: 'No answer', data: { connected: false, attempt: 1 }, at: '2026-12-15T12:30:00Z' }),
				entry({ id: 's1', kind: 'status', summary: 'Status changed to Hot.', at: '2026-12-15T12:20:00Z' })
			],
			whatsapp: [wa({ id: 'w-in', direction: 'in' }), wa({ id: 'w-out', direction: 'out', sent_by: 'u1', at: '2026-12-16T03:50:00Z' })],
			threads: [mail],
			name: 'Ankit Shah'
		});
		const side = Object.fromEntries(items.map((i) => [i.key, i.side]));
		expect(side).toEqual({
			'w:w-out': 'ours',
			'w:w-in': 'theirs',
			't:n1': null,
			't:c1': null,
			't:s1': null,
			'e:m-in': 'theirs',
			'e:m-out': 'ours'
		});
	});

	it('names who wrote it: the lead by first name, You for your own, a colleague by first name', () => {
		const items = mergeActivity({
			entries: [
				entry({ id: 't-other', kind: 'note', summary: 'x', actor_id: 'u2', actor_name: 'Meena Iyer', at: '2026-12-01T00:00:00Z' }),
				entry({ id: 't-mail', kind: 'email', summary: 'Email sent: CGI films', data: { direction: 'out' }, ref_id: 'm-out', actor_id: 'u1', actor_name: 'Ravi Rep', at: '2026-12-14T11:01:00Z' })
			],
			whatsapp: [
				wa({ id: 'w-in', direction: 'in' }),
				wa({ id: 'w-me', direction: 'out', sent_by: 'u1', at: '2026-12-16T03:50:00Z' }),
				wa({ id: 'w-her', direction: 'out', sent_by: 'u2', at: '2026-12-16T03:55:00Z' }),
				wa({ id: 'w-who', direction: 'out', sent_by: null, at: '2026-12-16T03:56:00Z' })
			],
			threads: [mail],
			name: 'Ankit Shah',
			me: 'u1'
		});
		const by = Object.fromEntries(items.filter((i) => i.side).map((i) => [i.key, i.by]));
		expect(by).toEqual({ 'w:w-who': '', 'w:w-her': 'Meena', 'w:w-me': 'You', 'w:w-in': 'Ankit', 'e:m-in': 'Ankit', 'e:m-out': 'You' });
	});
});

describe('long chats fold (owner, 17 Dec)', () => {
	let n = 0;
	const it_ = (over: Partial<ActivityItem>): ActivityItem => ({
		key: `x${++n}`,
		at: '2026-12-16T03:42:00Z',
		group: 'notes',
		icon: 'note',
		title: 'Note',
		detail: '',
		body: '',
		side: null,
		by: '',
		who: '',
		entry: null,
		callId: null,
		wa: null,
		threadId: null,
		...over
	});
	const msg = (id: string, side: 'ours' | 'theirs' = 'theirs') =>
		it_({ key: `w:${id}`, group: 'whatsapp', icon: 'whatsapp', side, wa: wa({ id, direction: side === 'ours' ? 'out' : 'in' }) });
	const note = (key: string) => it_({ key });
	const shape = (rows: ReturnType<typeof foldRuns>) => rows.map((r) => (r.type === 'item' ? r.item.key : `${r.key}[${r.items.map((i) => i.key).join(',')}]`));

	it('folds three or more WhatsApp messages in a row, both sides, keyed by the run’s first message', () => {
		// Newest first, as the list is: m5 is the newest, m1 the first of the run.
		const rows = foldRuns([note('n2'), msg('m5', 'ours'), msg('m4'), msg('m3', 'ours'), msg('m2'), msg('m1'), note('n1')]);
		expect(shape(rows)).toEqual(['n2', 'run:w:m1[w:m5,w:m4,w:m3,w:m2,w:m1]', 'n1']);
	});

	it('leaves two in a row, and anything else between them, as they are', () => {
		expect(shape(foldRuns([msg('a'), msg('b'), note('n'), msg('c'), msg('d')]))).toEqual(['w:a', 'w:b', 'n', 'w:c', 'w:d']);
		// An email or a WhatsApp history entry (no message behind it) breaks a run too.
		const mail = it_({ key: 'e:1', group: 'email', icon: 'email', side: 'theirs' });
		const stop = it_({ key: 't:stop', group: 'whatsapp', icon: 'whatsapp' });
		expect(shape(foldRuns([msg('a'), msg('b'), mail, msg('c'), stop, msg('d')]))).toEqual(['w:a', 'w:b', 'e:1', 'w:c', 't:stop', 'w:d']);
	});

	it('shows the last three (the newest) until opened, then all', () => {
		const [run] = foldRuns([msg('m5'), msg('m4'), msg('m3'), msg('m2'), msg('m1')]);
		if (run.type !== 'run') throw new Error('not folded');
		expect(RUN_SHOW).toBe(3);
		expect(runShown(run, new Set()).map((i) => i.key)).toEqual(['w:m5', 'w:m4', 'w:m3']);
		expect(runShown(run, new Set([run.key])).map((i) => i.key)).toEqual(['w:m5', 'w:m4', 'w:m3', 'w:m2', 'w:m1']);
	});

	it('keeps the same key when a new message arrives, so an opened run stays open', () => {
		const before = foldRuns([msg('m3'), msg('m2'), msg('m1')]);
		const after = foldRuns([msg('m4'), msg('m3'), msg('m2'), msg('m1')]);
		const key = (r: ReturnType<typeof foldRuns>[number]) => (r.type === 'run' ? r.key : '');
		expect(key(after[0])).toBe(key(before[0]));
		// The new message is among the three shown.
		if (after[0].type !== 'run') throw new Error('not folded');
		expect(runShown(after[0], new Set()).map((i) => i.key)).toContain('w:m4');
	});
});

describe('the Show list (owner, 17 Dec: the channel names once, on the box)', () => {
	it('offers_everything_then_each_kind_with_its_count', () => {
		const counts = { all: 9, calls: 3, whatsapp: 5, email: 1, notes: 0, changes: 0 };
		expect(filterOptions(counts)).toEqual([
			{ value: 'all', label: 'Everything' },
			{ value: 'calls', label: 'Calls · 3' },
			{ value: 'whatsapp', label: 'WhatsApp · 5' },
			{ value: 'email', label: 'Email · 1' },
			{ value: 'notes', label: 'Notes' },
			{ value: 'changes', label: 'Changes' }
		]);
	});

	it('the_box_and_the_list_share_one_icon_per_kind', () => {
		expect(ACTIVITY_ICON.note).toBe(NOTE_ICON);
		expect(new Set(Object.values(ACTIVITY_ICON)).size).toBe(Object.keys(ACTIVITY_ICON).length);
	});
});
