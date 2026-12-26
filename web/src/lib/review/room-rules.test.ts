import { describe, expect, it } from 'vitest';
import {
	addedByLine,
	approvedLines,
	approveLabel,
	atTime,
	cardHeading,
	changesOf,
	clientBar,
	commentHint,
	declinedOf,
	madeLine,
	nameList,
	qcBoxShown,
	roundCostSentence,
	SAID_LABEL,
	shownNumbers,
	startTicked,
	studioBar,
	studioStateLine,
	whereText,
	type Change,
	type ClientBarInput,
	type StudioBarInput
} from './room-rules';
import type { Comment } from './types';

const change = (o: Partial<Change> = {}): Change => ({
	id: 'c',
	number: 1,
	body: 'b',
	item: 'Hero',
	made: true,
	answer: 'good',
	looked: true,
	...o
});

const panel = (o: Record<string, unknown> = {}) =>
	({
		approved: null,
		archived: false,
		drafts: [],
		extra_pending: false,
		is_current: true,
		joins_round: null,
		powers: { approve: true, comment: true, request_extra: false, send: true },
		ready: { done: false, done_people: [], leads: [], may_tell: false },
		round_next: { number: 1, limit: 3, extra: false },
		unsent: [],
		verdicts: [],
		...o
	}) as unknown as ClientBarInput['panel'];

const bar = (o: Partial<ClientBarInput> = {}) =>
	clientBar({
		panel: panel(),
		contact: { name: 'Lena Lead', email: 'l@x' },
		ticked: 0,
		tickedBack: 0,
		withStudio: 0,
		recorded: false,
		changes: [],
		opened: true,
		itemTicks: 0,
		itemsLeft: 1,
		currentNumber: 2,
		due: 'Feedback due Fri 4 Dec',
		today: '2026-12-03',
		...o
	});

const mine = { name: 'Riya K', mine: true, count: 1, done: false, drafts: ['a'] };
const dev = { name: 'Dev P', mine: false, count: 2, done: false, drafts: ['b', 'c'] };
const recorded = { how: 'recorded' as const, via: 'call' as const, agreed_on: '2026-12-02', note: 'Told me' };
const reviewer = { approve: false, comment: true, request_extra: false, send: true };
const toRiya = { done: false, done_people: [], leads: ['Riya K'], may_tell: true };

describe('the approval is never put in the wrong mouth (M1)', () => {
	it('words every case', () => {
		const now = '2026-12-03';
		expect(approvedLines({ how: 'portal', name: 'Riya K', by_you: true }, '2026-12-02', now)).toEqual(['Approved by you, 2 Dec']);
		expect(approvedLines({ how: 'portal', name: 'Riya K', by_you: false }, '2026-12-02', now)).toEqual(['Approved by Riya K, 2 Dec']);
		expect(approvedLines({ ...recorded, added_by: 'Lena' }, '2026-12-02', now)).toEqual([
			'Approved on a call, 2 Dec. Added by Lena',
			'“Told me”'
		]);
		expect(approvedLines(recorded, '2026-12-02', now)[0]).toContain('Added by the studio');
	});
	it('offers the way back by email and nothing that acts', () => {
		const b = bar({ panel: panel({ approved: { on: '2026-12-02', by_you: false, how: { ...recorded, added_by: 'Lena' } } }) });
		expect(b.main).toBeUndefined();
		expect(b.second?.label).toBe('Not right? Email Lena');
		const own = bar({ panel: panel({ approved: { on: '2026-12-02', by_you: true, how: { how: 'portal', name: 'R', by_you: true } } }) });
		expect(own.second?.label).toBe('By mistake? Email Lena');
	});
});

describe('the approve button says only what is so (M5)', () => {
	it('words', () => {
		expect(approveLabel([])).toBe('Approve');
		expect(approveLabel([change(), change({ looked: false, answer: null })])).toBe('Approve');
		expect(approveLabel([change(), change({ answer: null })])).toBe('Approve');
		expect(approveLabel(Array.from({ length: 8 }, () => change()))).toBe('All 8 look good, approve');
		expect(approveLabel([change(), change({ made: false, answer: null })])).toBe('Approve without 1 change');
		expect(approveLabel([change(), change({ made: false, answer: 'fine' }), change({ made: false })])).toBe('Approve without 2 changes');
	});
	it('counts a declined change and never says all look good (B2)', () => {
		const seven = Array.from({ length: 7 }, () => change());
		const no = change({ made: false, declined: true, reason: 'A second candle would hide the figs', answer: 'fine' });
		expect(madeLine([...seven, no])).toBe('What you asked for: 7 of 8 made, 1 not changing');
		expect(madeLine([...seven, change({ made: false })])).toBe('What you asked for: 7 of 8 made');
		expect(approveLabel([...seven, no])).toBe('Approve without 1 change');
		expect(approveLabel([...seven, { ...no, answer: null, looked: false }])).toBe('Approve');
		expect(bar({ changes: [...seven, no] }).note[1]).toBe('1 change not being made');
		expect(bar({ changes: [...seven, no, change({ made: false })] }).note[1]).toBe('1 change not made yet, 1 not being made');
	});
	it('is quiet until every change was looked at (5a)', () => {
		const half = bar({ changes: [change(), change({ looked: false, answer: null })] });
		expect(half.main).toBeUndefined();
		expect(half.second?.key).toBe('approve');
		expect(half.note[0]).toBe('1 of 2 looked at');
		expect(bar({ changes: [change(), change()] }).main?.label).toBe('All 2 look good, approve');
	});
});

describe('client bar by state', () => {
	it('nothing written: approve, once every item was opened', () => {
		expect(bar().main).toEqual({ key: 'approve', label: 'Approve' });
		expect(bar({ opened: false }).main).toBeUndefined();
	});
	it('comments waiting: who wrote them and what it costs', () => {
		const b = bar({ panel: panel({ drafts: ['a', 'b', 'c'], unsent: [mine, { ...dev, done: true }] }), ticked: 3 });
		// D7 (owner, 16 Dec): "Send for changes" says what it costs (its name keeps the count), and
		// Approve stays beside it, approving with the comments as notes.
		expect(b.main).toEqual({ key: 'send', label: 'Send for changes (uses a round)', name: 'Send 3 comments: send for changes (uses a round)' });
		expect(b.second).toEqual({ key: 'approve', label: 'Approve with these notes' });
		expect(b.note).toEqual(['2 by Dev, 1 by you. Dev is done']);
		// The cost stands over the button in full words, from the real numbers (ruling 6).
		expect(b.lead).toEqual([
			'Sending uses 1 of your 3 feedback rounds. 2 left after this.',
			'Or approve it now: your comments go to the studio as notes, and no feedback round is used.',
			// The answer-by date (ruling 5).
			'Feedback due Fri 4 Dec'
		]);
	});
	it('a phone says the note a desktop says, one text (round 6, ui 14)', () => {
		const lead = bar({ panel: panel({ drafts: ['a', 'b'], unsent: [mine] }), ticked: 2 });
		expect(lead.short).toBe(lead.note.join('\n'));
		const own = bar({ panel: panel({ drafts: ['a'], unsent: [mine], powers: reviewer, ready: toRiya }), ticked: 1 });
		expect(own.short).toBe(own.note.join('\n'));
	});
	it('counts only what starts ticked (M4)', () => {
		const b = bar({ panel: panel({ drafts: ['a', 'b', 'c'], unsent: [mine, dev] }), ticked: 1 });
		expect(b.main?.name).toBe('Send 1 comment: send for changes (uses a round)');
		expect(b.note[0]).toContain('Dev is still writing');
	});
	it('only a colleague wrote and not everything was opened: quiet (S3)', () => {
		const b = bar({ panel: panel({ drafts: ['b', 'c'], unsent: [{ ...dev, done: true }] }), ticked: 2, opened: false });
		expect(b.main).toBeUndefined();
		expect(b.second?.key).toBe('send');
	});
	it('only "Not yet" answers (M10)', () => {
		const b = bar({ panel: panel({ drafts: ['a'], unsent: [mine] }), ticked: 1, tickedBack: 1 });
		expect(b.main?.name).toBe('Send 1 change back: send for changes (uses a round)');
	});
	it('a reviewer tells the lead, and may send too', () => {
		const b = bar({ panel: panel({ drafts: ['a'], unsent: [mine], powers: reviewer, ready: toRiya }), ticked: 1 });
		expect(b.main?.label).toBe("I'm done, tell Riya");
		// UX review 12.2: a reviewer sends only their own comments; the lead sends the rest.
		expect(b.second).toEqual({ key: 'send', label: 'Send my 1 comment', name: 'Send my 1 comment to the studio' });
		expect(b.note[1]).toBe('You can send yours. Riya sends the rest.');
		// A reviewer cannot approve here, so no sentence about approving.
		expect(b.lead).toEqual(['Sending uses 1 of your 3 feedback rounds. 2 left after this.', 'Feedback due Fri 4 Dec']);
	});
	it('a reviewer who said done reads it, and Send stays quiet (S9)', () => {
		const ready = { ...toRiya, done: true, may_tell: false };
		const b = bar({ panel: panel({ drafts: ['a'], unsent: [mine], powers: reviewer, ready }), ticked: 1 });
		expect(b.note[1]).toBe('Riya knows you are done');
		expect(b.main).toBeUndefined();
		expect(b.second?.key).toBe('send');
		const second = bar({ panel: panel({ powers: reviewer, ready }), changes: [change()] });
		expect(second.note).toContain('Riya knows you are done');
	});
	it('a reviewer who may not send reads who can', () => {
		const b = bar({ panel: panel({ drafts: ['a'], unsent: [mine], powers: { ...reviewer, send: false }, ready: toRiya }) });
		expect(b.note[1]).toBe('Riya can send');
		expect(b.second).toBeUndefined();
		const nobody = { ...toRiya, leads: [], may_tell: false };
		const alone = bar({ panel: panel({ drafts: ['a'], unsent: [mine], powers: { ...reviewer, send: false }, ready: nobody }) });
		expect(alone.note[1]).toBe('No one on your side can send yet. Ask Lena.');
		expect(alone.second?.key).toBe('email');
	});
	it('after a send', () => {
		const b = bar({ withStudio: 9 });
		expect(b.note).toEqual(['Sent to the studio, 9 comments.', "Lena's team is on it."]);
		expect(b.main).toBeUndefined();
		expect(b.second?.label).toBe('Add something?');
		expect(b.menu.map((m) => m.key)).toEqual(['approve']);
		expect(bar({ withStudio: 1, changes: [change({ answer: null })] }).note[0]).toBe('Sent to the studio, 1 comment.');
		// Written down by the studio: not "sent".
		expect(bar({ withStudio: 1, recorded: true }).note[0]).toBe('1 comment with the studio.');
	});
	it('joining a round, an extra round, and one that waits', () => {
		const one = { drafts: ['a'], unsent: [mine] };
		expect(bar({ panel: panel({ ...one, joins_round: 1 }), ticked: 1 }).lead?.[0]).toBe('These join round 1, so no new feedback round is used.');
		expect(bar({ panel: panel({ ...one, round_next: { number: 4, limit: 3, extra: true } }), ticked: 1 }).lead?.[0]).toBe(
			'This would be an extra feedback round, so Lena has to say yes first.'
		);
		// The last round says so; the answer-by date joins the lines over the button.
		expect(bar({ panel: panel({ ...one, round_next: { number: 3, limit: 3, extra: false } }), ticked: 1, due: 'Feedback due Fri 4 Dec' }).lead).toEqual([
			'Sending uses 1 of your 3 feedback rounds. None left after this.',
			'Or approve it now: your comments go to the studio as notes, and no feedback round is used.',
			'Feedback due Fri 4 Dec'
		]);
		expect(roundCostSentence({ round_next: { number: 1, limit: 1, extra: false } })).toBe('Sending uses 1 of your 1 feedback round. None left after this.');
		// 0125: on each review step, the step is named.
		expect(roundCostSentence({ round_next: { number: 1, limit: 2, extra: false, step: 'Look' } })).toBe('Sending uses 1 of your 2 feedback rounds on Look. 1 left after this.');
		expect(bar({ panel: panel({ ...one, extra_pending: true }) }).main).toBeUndefined();
	});
	it('an earlier version leads to the current one', () => {
		expect(bar({ panel: panel({ is_current: false }) }).second).toEqual({ key: 'current', label: 'Go to Version 2' });
	});
	it('some items ticked', () => {
		expect(bar({ itemTicks: 1, itemsLeft: 2 }).main).toEqual({ key: 'send', label: 'Approve 1 of 3' });
	});
});

describe('studio bar by state', () => {
	const sp = (o: Record<string, unknown> = {}) =>
		({
			approved: null,
			archived: false,
			extra_pending: false,
			is_current: true,
			logged: [],
			may_record: true,
			nobody_can_approve: false,
			nobody_can_send: false,
			...o
		}) as unknown as StudioBarInput['panel'];
	const s = (o: Partial<StudioBarInput> = {}) =>
		studioBar({
			panel: sp(),
			final: false,
			shared: true,
			currentNumber: 2,
			company: 'Kestrel',
			madeBy: 'Meera',
			madeOn: 'today',
			mayShare: true,
			shareBlocked: '',
			uploading: [],
			fixed: null,
			mayAssign: true,
			mayUpload: true,
			open: 0,
			unassigned: 0,
			disputed: 0,
			done: 0,
			mine: 0,
			mineDone: 0,
			person: 'Meera R',
			givenOn: 'Tue 1 Dec',
			due: 'Feedback due Fri 4 Dec',
			...o
		});
	it('a draft with QC facts: one main button, the QC line in the note', () => {
		const f = (o: object = {}) => ({ qc: null, required: false, shareBy: 'artist' as const, role: 'artist' as const, ...o });
		const draft = s({ shared: false, qcFacts: f() });
		expect(draft.main).toMatchObject({ key: 'ask', label: 'Send for QC' });
		expect(draft.second).toMatchObject({ key: 'share' });
		expect(draft.note).toEqual(['From Meera, today', 'Not checked yet']);
		const wait = s({ shared: false, qcFacts: f({ qc: { state: 'asked', checker: 'Meera Nair' } }) });
		expect(wait.main).toBeUndefined();
		expect(wait.second).toMatchObject({ key: 'withdraw' });
		expect(wait.note[1]).toBe('With Meera for QC');
		const lead = s({ shared: false, qcFacts: f({ required: true, role: 'lead', shareBy: 'lead' }) });
		expect(lead.main?.key).toBe('ask');
		expect(lead.second?.key).toBe('share_without');
		// Files still arriving: no share is offered, asking a colleague is.
		const blocked = s({ shared: false, shareBlocked: '2 files are still being prepared', qcFacts: f() });
		expect(blocked.main?.key).toBe('ask');
		expect([blocked.second, ...blocked.menu].some((b) => b?.key === 'share')).toBe(false);
		// The internal milestone and may_ask_qc reach the buttons.
		const step = s({ shared: false, qcFacts: f({ internal: true, mayShare: true }) });
		expect([step.main, step.second, ...step.menu].some((b) => b?.key === 'share')).toBe(false);
		expect(s({ shared: false, qcFacts: f({ mayAsk: false }) }).main?.key).toBe('share');
	});
	it('a share that waits: its countdown, Undo sharing only, no main button', () => {
		const f = { qc: null, required: false, shareBy: 'artist' as const, role: 'artist' as const, shared: 'waiting' as const, waitText: 'The message to the client goes out in 5 minutes.' };
		const wait = s({ shared: false, qcFacts: f });
		expect(wait.main).toBeUndefined();
		expect(wait.second).toMatchObject({ key: 'undo', label: 'Undo sharing' });
		expect(wait.note.at(-1)).toBe('The message to the client goes out in 5 minutes.');
		// No files are added while it waits.
		expect(wait.menu).toEqual([]);
		expect(s({ shared: false, qcFacts: { ...f, mayUndo: false } })).toMatchObject({ second: undefined, menu: [] });
	});
	it('follows the version', () => {
		expect(s({ shared: false, fixed: { made: 7, total: 8 } })).toMatchObject({
			note: ['From Meera, today', '7 of 8 comments fixed'],
			main: { key: 'share' }
		});
		expect(s()).toMatchObject({ note: ['With Kestrel since Tue 1 Dec', 'Feedback due Fri 4 Dec'], second: { label: SAID_LABEL } });
		expect(s().main).toBeUndefined();
		// After sharing: until when the client answers, and who can take it back.
		expect(s({ dueOn: '2026-12-14' }).note).toEqual([
			'With Kestrel since Tue 1 Dec',
			'Kestrel answers by Mon 14 Dec, 18:00 IST. From here only the Lead Artist can take it back.'
		]);
		expect(s({ open: 8, unassigned: 8 }).main?.label).toBe('Assign all 8 to Meera');
		expect(s({ open: 12, unassigned: 12 }).main?.key).toBe('choose');
		expect(s({ open: 8, done: 8 }).main?.label).toBe('New version');
		expect(s({ open: 2, mine: 2, mayAssign: false }).main?.label).toBe('Upload');
		expect(s({ panel: sp({ logged: ['a', 'b'] }) }).main?.label).toBe('Record 2 comments');
		expect(s({ panel: sp({ nobody_can_send: true }) }).note[1]).toBe('No one at Kestrel can send feedback here');
		expect(s({ panel: sp({ nobody_can_send: true }), dueOn: '2026-12-14' }).note[2]).toBe('From here only the Lead Artist can take it back.');
	});
	it('leaves disputed comments out and says so (M3)', () => {
		const b = s({ open: 3, unassigned: 3, disputed: 1 });
		expect(b.main?.label).toBe('Assign 2 to Meera');
		expect(b.note[1]).toBe('1 disputed, ask the client first');
		expect(s({ open: 1, unassigned: 1, disputed: 1 }).main).toBeUndefined();
	});
});

describe('small rules', () => {
	const c = (o: Record<string, unknown>) =>
		({ id: 'x', status: 'draft', author_name: 'Riya', created_at: '2026-12-01T10:00:00Z', number: null, ...o }) as unknown as Comment;
	it('numbers unsent comments from the start', () => {
		const rows = [c({ id: 'b', created_at: '2026-12-01T11:00:00Z' }), c({ id: 'a' }), c({ id: 's', status: 'with_studio', number: 4 })];
		const m = shownNumbers(rows, [6]);
		expect([m.get('s'), m.get('a'), m.get('b')]).toEqual([4, 7, 8]);
	});
	it('gives those that stay behind the last numbers, so a send changes none', () => {
		const before = [c({ id: 'a', disputed: true }), c({ id: 'b', created_at: '2026-12-01T11:00:00Z' }), c({ id: 'h', held_back_by_name: 'Riya', created_at: '2026-12-01T10:30:00Z' })];
		const m = shownNumbers(before, [], new Set(['a']));
		expect([m.get('b'), m.get('a'), m.get('h')]).toEqual([1, 2, 3]);
		const after = shownNumbers([before[0], c({ id: 'b', status: 'with_studio', number: 1 }), before[2]], [], new Set(['a']));
		expect([after.get('b'), after.get('a'), after.get('h')]).toEqual([1, 2, 3]);
	});
	it('finds what was declined since the client last looked', () => {
		const row = (o: Record<string, unknown>) => c({ status: 'not_changing', version_id: 'v1', updated_at: '2026-12-02T10:00:00Z', not_changing_reason: 'No', slot_name: 'Hero', body: 'x', number: 8, ...o });
		const rows = [row({ id: 'new' }), row({ id: 'old', updated_at: '2026-11-20T10:00:00Z' }), row({ id: 'open', status: 'with_studio' })];
		expect(declinedOf(rows, '2026-12-01T10:00:00Z')).toEqual([{ comment_id: 'new', number: 8, body: 'x', item: 'Hero', declined: true, reason: 'No' }]);
	});
	it('lists a declined change of the version before, whatever the clocks say', () => {
		// Two clocks (API and database) can put the refusal a moment before the sharing it followed.
		const row = c({ id: 'prev', number: 8, status: 'not_changing', body: 'x', slot_name: 'Hero', version_id: 'v1', updated_at: '2026-12-01T09:59:59.900Z', not_changing_reason: 'No' });
		expect(declinedOf([row], '2026-12-01T10:00:00Z', 'v1').map((d) => d.comment_id)).toEqual(['prev']);
		expect(declinedOf([{ ...row, version_id: 'v0' } as Comment], '2026-12-01T10:00:00Z', 'v1')).toEqual([]);
	});
	it('keeps a change that was sent back in the count', () => {
		const list = changesOf([c({ id: '1', number: 1, status: 'reopened', addressed_in_client_number: 2, body: 'one', slot_name: 'Hero' })], [], new Set(), new Set());
		expect(list).toMatchObject([{ id: '1', made: true, answer: 'not_yet', looked: true, back: true }]);
	});
	it('lists what was made and what was not, in order, with the answers', () => {
		const list = changesOf(
			[
				c({ id: '2', number: 2, status: 'changed', body: 'two', slot_name: 'Hero', pending_verdict: false }),
				c({ id: '1', number: 1, status: 'changed', body: 'one', slot_name: 'Hero', pending_verdict: true }),
				c({ id: 'd', reopens: '2' })
			],
			[{ comment_id: '3', number: 3, body: 'three', item: 'Film' }],
			new Set(),
			new Set()
		);
		expect(list.map((x) => [x.id, x.made, x.answer, x.looked])).toEqual([
			['1', true, 'good', true],
			['2', true, 'not_yet', true],
			['3', false, null, false]
		]);
	});
	it('ticks own and done, never disputed', () => {
		expect(startTicked([mine, dev], new Set())).toEqual(['a']);
		expect(startTicked([mine, { ...dev, done: true }], new Set(['b']))).toEqual(['a', 'c']);
	});
	it('says where', () => {
		expect(atTime(150, { num: 24000, den: 1001 })).toBe('0:06');
		expect(whereText({ slot_name: 'Hero film', anchor: { kind: 'point', frame: 150 } }, { num: 24, den: 1 })).toBe('Hero film, at 0:06');
		expect(whereText({ slot_name: 'Bottle', anchor: { kind: 'pin' } })).toBe('Bottle, on the model');
		expect(whereText({ slot_name: 'Hero', whole_version: true, anchor: { kind: 'whole' } })).toBe('Whole version');
		expect(whereText({ slot_name: 'Hero', anchor: { kind: 'whole' } })).toBe('Hero, whole picture');
	});
	it('joins names', () => expect(nameList(['Riya K', 'Dev P', 'Asha R'])).toBe('Riya, Dev and Asha'));
});

describe('the hint over a client\'s comments', () => {
	it('is_for_a_client_who_may_comment_until_the_first_comment', () => {
		const words = 'Tap the picture where you want a change, or write a general comment.';
		expect(commentHint('client', true, 0)).toBe(words);
		expect(commentHint('client', true, 1)).toBe('Tap the picture to add another comment.');
		expect(commentHint('client', false, 0)).toBe('');
		expect(commentHint('studio', true, 0)).toBe('');
		// UI audit 23 Dec, 37: a mouse clicks, and with no picture only a general comment is possible.
		expect(commentHint('client', true, 0, null, 'Click')).toBe('Click the picture where you want a change, or write a general comment.');
		expect(commentHint('client', true, 0, null, 'Click', false)).toBe('Write a general comment with the changes you want.');
		// Round 4 (7.7): nothing under the "Add a general comment" button that would only repeat it.
		expect(commentHint('client', true, 2, null, 'Tap', false)).toBe('');
	});
});

describe("the studio's line over the comment list", () => {
	const row = (o: Record<string, unknown>) => ({ id: 'x', side: 'client', status: 'open', author: { name: 'Riya' }, assignee: null, done: false, ...o }) as unknown as Comment;
	const panel = (o: Record<string, unknown> = {}) =>
		({ state: 'with_studio', round_next: { number: 2, limit: 3, extra: false }, approved: null, client_started: true, ...o }) as never;
	it('says the round and how far the comments are', () => {
		const comments = [row({ id: 'a' }), row({ id: 'b', assignee: { name: 'Meera' } }), row({ id: 'c', status: 'addressed', assignee: { name: 'Meera' } })];
		expect(studioStateLine({ panel: panel(), comments })).toBe('Round 1 of 3. 3 comments: 2 assigned, 1 fixed.');
	});
	it('says nothing before the client has sent comments, or once approved', () => {
		expect(studioStateLine({ panel: panel(), comments: [] })).toBe('');
		expect(studioStateLine({ panel: panel({ approved: {} }), comments: [row({})] })).toBe('');
		expect(studioStateLine({ panel: null, comments: [row({})] })).toBe('');
	});
	it('leaves out the round of an extra round and counts one comment in the singular', () => {
		expect(studioStateLine({ panel: panel({ round_next: { number: 4, limit: 3, extra: true } }), comments: [row({})] })).toBe('1 comment: 0 assigned, 0 fixed.');
	});
});

describe('a comment card says its number and author once (round 4, 7.7)', () => {
	it('names the number as the comment\'s, not a count', () => {
		expect(cardHeading(4, 'Lena')).toBe('Comment 4 · Lena');
		expect(cardHeading(null, 'Lena')).toBe('Lena');
	});
	it('drops "Added by" when it only repeats the author', () => {
		expect(addedByLine('Lena', 'Lena')).toBe('');
		expect(addedByLine('Riya', 'Lena')).toBe('Added by Lena');
		expect(addedByLine('Riya', null)).toBe('');
	});
});

describe("the checker's comment box on a phone (round 4, 7.5)", () => {
	const at = (o: Partial<{ phone: boolean; open: boolean; writing: boolean; text: string }>) =>
		qcBoxShown({ phone: true, open: true, writing: false, text: '', ...o });
	it('waits behind "Add comment" on a phone until pressed', () => {
		expect(at({})).toBe(false);
		expect(at({ writing: true })).toBe(true);
		expect(at({ phone: false })).toBe(true);
	});
	it('always shows words already typed', () => {
		expect(at({ text: 'The logo' })).toBe(true);
		expect(at({ open: false, text: 'The logo' })).toBe(true);
		expect(at({ open: false, phone: false })).toBe(false);
	});
});
