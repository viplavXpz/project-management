import { describe, expect, it } from 'vitest';
import { draftButtons, endedNote, qcStatus, whenRoomGone, type DraftInput, type QcState, type QcView } from './qc-rules';

const STATES: (QcState | null)[] = [null, 'asked', 'passed', 'needs_work', 'withdrawn', 'reset'];
const SHARED: DraftInput['shared'][] = ['no', 'waiting', 'sent'];

function all(): DraftInput[] {
	const out: DraftInput[] = [];
	for (const qc of STATES)
		for (const qcRequired of [false, true])
			for (const shareBy of ['artist', 'lead'] as const)
				for (const role of ['artist', 'lead'] as const)
					for (const mayUpload of [false, true])
						for (const shared of SHARED) out.push({ qc, qcRequired, shareBy, role, mayUpload, shared });
	return out;
}

const base: DraftInput = { qc: null, qcRequired: false, shareBy: 'artist', role: 'artist', mayUpload: true, shared: 'no' };
const labels = (i: Partial<DraftInput>) => {
	const b = draftButtons({ ...base, ...i });
	return { main: b.main?.label, others: b.others.map((o) => o.label), note: b.note };
};

describe('draftButtons: one main button at a time', () => {
	it('never has two main buttons and never repeats a button, in any state', () => {
		for (const i of all()) {
			const b = draftButtons(i);
			const keys = [...(b.main ? [b.main.key] : []), ...b.others.map((o) => o.key)];
			expect(new Set(keys).size, JSON.stringify(i)).toBe(keys.length);
		}
	});
	it('offers nothing but Undo while a share waits, and nothing once it went', () => {
		for (const i of all().filter((x) => x.shared === 'waiting')) {
			const b = draftButtons(i);
			expect(b.main).toBeUndefined();
			expect(b.others.map((o) => o.key)).toEqual(['undo']);
		}
		for (const i of all().filter((x) => x.shared === 'sent')) expect(draftButtons(i).others).toEqual([]);
	});
	it('never offers Share without QC to an artist, nor Share anyway where QC is required', () => {
		for (const i of all().filter((x) => x.shared === 'no')) {
			const b = draftButtons(i);
			const shares = [b.main, ...b.others].filter((x) => x?.key === 'share' || x?.key === 'share_without');
			if (i.role === 'artist' && i.qcRequired && i.qc !== 'passed') expect(shares, JSON.stringify(i)).toEqual([]);
			if (i.qcRequired && i.qc !== 'passed' && i.role === 'lead')
				expect(shares.map((s) => s?.label)).toEqual(['Share without QC…']);
			expect(shares.some((s) => s?.label === 'Share anyway' && i.qcRequired)).toBe(false);
		}
	});
});

describe('draftButtons: the table of states (the mockup)', () => {
	it('artist, a fresh draft: Send for QC is main, Share is beside it unless QC is required', () => {
		expect(labels({})).toMatchObject({ main: 'Send for QC', others: ['Share with client'] });
		expect(labels({ qcRequired: true })).toMatchObject({
			main: 'Send for QC',
			others: [],
			note: 'This project needs QC before sharing.'
		});
		expect(labels({ shareBy: 'lead' })).toMatchObject({ main: 'Send for QC', others: [], note: 'The Lead shares on this project.' });
	});
	it('a withdrawn or reset check reads as not checked', () => {
		expect(labels({ qc: 'withdrawn' })).toEqual(labels({}));
		expect(labels({ qc: 'reset' })).toEqual(labels({}));
	});
	it('asked: Withdraw, no main button', () => {
		expect(labels({ qc: 'asked' })).toMatchObject({ main: undefined, others: ['Withdraw', 'Share with client'] });
		expect(labels({ qc: 'asked', qcRequired: true }).others).toEqual(['Withdraw']);
	});
	it('needs work: new files are main, Share anyway is quiet and only where QC is optional', () => {
		expect(labels({ qc: 'needs_work' })).toMatchObject({ main: 'Upload new files', others: ['Send for QC again', 'Share anyway'] });
		expect(labels({ qc: 'needs_work', qcRequired: true })).toMatchObject({ main: 'Upload new files', others: ['Send for QC again'] });
		expect(labels({ qc: 'needs_work', mayUpload: false }).main).toBeUndefined();
	});
	it('passed: Share is main for whoever shares, a note for the others', () => {
		expect(labels({ qc: 'passed' }).main).toBe('Share with client');
		expect(labels({ qc: 'passed', shareBy: 'lead' })).toMatchObject({ main: undefined, others: [] });
		expect(labels({ qc: 'passed', shareBy: 'lead' }).note).toContain('Lead');
		expect(labels({ qc: 'passed', role: 'lead', shareBy: 'lead' }).main).toBe('Share with client');
		expect(labels({ qc: 'passed', role: 'lead' }).main).toBeUndefined();
		expect(labels({ qc: 'passed', role: 'lead' }).others).toEqual(['Share with client']);
	});
	it('the Lead: shares first where the Lead shares and QC is optional, asks first otherwise', () => {
		expect(labels({ role: 'lead', shareBy: 'lead' })).toMatchObject({ main: 'Share with client', others: ['Send for QC'] });
		expect(labels({ role: 'lead', shareBy: 'lead', qcRequired: true })).toMatchObject({
			main: 'Send for QC',
			others: ['Share without QC…']
		});
		expect(labels({ role: 'lead', shareBy: 'artist' })).toMatchObject({ main: 'Send for QC', others: ['Share with client'] });
	});
});

describe('draftButtons: a share that waits', () => {
	it('Undo sharing only for who may undo; never a main button', () => {
		expect(labels({ shared: 'waiting' })).toMatchObject({ main: undefined, others: ['Undo sharing'] });
		expect(labels({ shared: 'waiting', mayUndo: false })).toMatchObject({ main: undefined, others: [] });
		expect(labels({ shared: 'waiting', role: 'lead', qc: 'passed' }).others).toEqual(['Undo sharing']);
	});
});

describe('draftButtons: the version says the caller may not share', () => {
	it('no Share button, Send for QC stays', () => {
		expect(labels({ mayShare: false })).toMatchObject({ main: 'Send for QC', others: [] });
		expect(labels({ mayShare: false, qc: 'passed' }).main).toBeUndefined();
	});
});

describe('draftButtons: when the version says may_share it alone decides', () => {
	it('an artist the server allows gets Share even where the Lead shares; the role only words it', () => {
		expect(labels({ shareBy: 'lead', mayShare: true }).others).toEqual(['Share with client']);
		expect(labels({ role: 'lead', shareBy: 'artist', mayShare: false }).others).toEqual([]);
		expect(labels({ role: 'lead', qcRequired: true, mayShare: true }).others).toEqual(['Share without QC…']);
		expect(labels({ role: 'artist', qcRequired: true, mayShare: true }).others).toEqual([]);
	});
	it('needs work without the right to upload says who can go on', () => {
		expect(labels({ qc: 'needs_work', mayUpload: false }).note).toContain('upload');
	});
});

describe('qcStatus', () => {
	const view = (state: QcState, answered_at: string | null = null): QcView => ({
		id: 'q',
		state,
		checker: 'Meera Nair',
		checker_is_me: false,
		asked_by: 'Arjun Mehta',
		asked_at: '2026-12-10T04:35:00Z',
		answered_at
	});
	it('says the four states in words', () => {
		expect(qcStatus(null).text).toBe('Not checked yet');
		expect(qcStatus(view('reset')).text).toBe('Not checked yet');
		expect(qcStatus(view('asked')).text).toBe('With Meera for QC');
		expect(qcStatus(view('needs_work', '2026-12-10T06:00:00Z')).text).toBe('Needs work, says Meera');
		expect(qcStatus(view('passed', '2026-12-10T06:00:00Z')).text).toBe('QC passed by Meera, Thu 10 Dec');
	});
});

describe('endedNote', () => {
	it('says why the box stopped and that the words are kept', () => {
		for (const s of ['withdrawn', 'reset', 'passed', 'needs_work'] as const) expect(endedNote(s)).toContain('kept');
		expect(endedNote('asked')).toBe('');
	});
});

describe('whenRoomGone: the room answered 404 while the checker was there', () => {
	const room = '/projects/p1/versions/v1';
	const w = { version: 'v1', text: 'The logo', user: 'u1' };
	it('keeps the page and the words when unsent text stands on this version, for this person', () => {
		expect(whenRoomGone(w, room, 'u1')).toBe('keep');
	});
	it('goes to My work when nothing was typed', () => {
		expect(whenRoomGone({ ...w, text: '  ' }, room, 'u1')).toBe('leave');
	});
	it('does nothing special for another page, another person or when no check was open', () => {
		expect(whenRoomGone({ ...w, version: 'v2' }, room, 'u1')).toBe('plain');
		expect(whenRoomGone(w, room, 'u2')).toBe('plain');
		expect(whenRoomGone(null, room, 'u1')).toBe('plain');
	});
});
