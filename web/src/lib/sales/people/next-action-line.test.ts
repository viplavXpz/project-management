import { describe, expect, it } from 'vitest';
import { keptByDefault, nextActionLine, withKeep, type LineInput, type LineLead, bulkNextLine } from './next-action-line';

const today = '2026-12-23';
const lead = (over: Partial<LineLead> = {}): LineLead => ({ status: 'FP', lane: 'working', follow_up_on: '2026-12-30', follow_up_action: 'call', ...over });
const def = (code: string, lane: 'working' | 'meeting' | 'closed' = 'working', needs_follow_up = false) => ({ code, lane, needs_follow_up });
const kept = (over: Partial<LineInput>) => keptByDefault({ lead: lead(), def: def('FOK'), how: 'log', today, ...over });
const due = { follow_up_on: '2026-12-23' };

describe('keptByDefault: what the server does when the request says nothing', () => {
	it('a status with no follow-up keeps it; a closed one clears it', () => {
		expect(kept({})).toBe(true);
		expect(kept({ def: def('NI', 'closed') })).toBe(false);
	});
	it('into the meeting lane it is cleared; a meeting saved again keeps it', () => {
		expect(kept({ def: def('MS', 'meeting') })).toBe(false);
		expect(kept({ def: def('MS', 'meeting'), lead: lead({ status: 'MS', lane: 'meeting' }) })).toBe(true);
	});
	it('Call back or Mail brochure to No response or Find other KDM clears it', () => {
		for (const status of ['CB', 'MB']) {
			expect(kept({ lead: lead({ status }) })).toBe(false);
			expect(kept({ lead: lead({ status }), def: def('NR'), how: 'answered' })).toBe(false);
			expect(kept({ lead: lead({ status }), def: def('DC') })).toBe(true);
		}
	});
	it('No response by hand on a qualified lead changes nothing', () => {
		expect(kept({ lead: lead({ status: 'CB' }), def: def('NR') })).toBe(true);
		expect(kept({ lead: lead({ ...due }), def: def('NR'), how: 'table' })).toBe(true);
	});
	it('a miss on a lead nobody reached spends a call due, once a half-day', () => {
		const nr = { lead: lead({ status: 'NR', ...due }), def: def('NR'), how: 'miss' as const };
		expect(kept(nr)).toBe(false);
		expect(kept({ ...nr, how: 'log' })).toBe(false);
		expect(kept({ ...nr, repeatMiss: true })).toBe(true);
		expect(kept({ ...nr, lead: lead({ status: 'NR' }) })).toBe(true);
		expect(kept({ ...nr, lead: lead({ status: 'NR', ...due, follow_up_action: 'email' }) })).toBe(true);
	});
	it('an answer spends a call due today or earlier', () => {
		expect(kept({ lead: lead(due), how: 'answered' })).toBe(false);
		expect(kept({ lead: lead(due), how: 'log' })).toBe(false);
		expect(kept({ lead: lead(due), how: 'table' })).toBe(false);
		// The same status again in the table, and a changed outcome, keep it.
		expect(kept({ lead: lead({ status: 'FOK', ...due }), how: 'table' })).toBe(true);
		expect(kept({ lead: lead(due), how: 'edit' })).toBe(true);
		expect(kept({ lead: lead({ ...due, follow_up_action: 'whatsapp' }) })).toBe(true);
	});
});

describe('nextActionLine', () => {
	const line = (over: Partial<Parameters<typeof nextActionLine>[0]> = {}) => nextActionLine({ lead: lead(), def: def('FOK'), how: 'log', today, ...over });

	it('says the date and kind, and switches', () => {
		expect(line()).toEqual({ text: 'Next action Wed 30 Dec (call) will be kept', keep: true, toggle: 'Clear it instead' });
		expect(line({ choice: false })).toEqual({ text: 'Next action Wed 30 Dec (call) will be cleared', keep: false, toggle: 'Keep it instead' });
		expect(line({ lead: lead({ follow_up_action: 'whatsapp' }) })?.text).toBe('Next action Wed 30 Dec (WhatsApp) will be kept');
	});
	it('nothing for a status that sets a new day, or with no next action', () => {
		expect(line({ def: def('CB', 'working', true) })).toBeNull();
		expect(line({ lead: lead({ follow_up_on: null }) })).toBeNull();
	});
	it('a miss that keeps the status has no switch', () => {
		expect(line({ def: null, how: 'miss' })).toEqual({ text: 'Next action Wed 30 Dec (call) will be kept', keep: true, toggle: null });
	});
	it('into the meeting lane', () => {
		const ms = def('MS', 'meeting');
		expect(line({ def: ms, meeting: { day: '2027-01-12', today } })).toEqual({
			text: 'Next action Wed 30 Dec (call) will be cleared: call on Wed 13 Jan to log how it went',
			keep: false,
			toggle: 'Keep it instead',
			meeting: '2027-01-13'
		});
		expect(line({ def: ms, meeting: { day: '2027-01-12', today }, choice: true })?.meeting).toBe('kept');
		expect(line({ def: ms, meeting: { day: '', today }, choice: true })?.keep).toBe(false);
		expect(line({ def: ms, lead: lead({ follow_up_on: null }), meeting: { day: '', today } })?.keep).toBeNull();
	});
	it('a moved meeting takes its call along', () => {
		const l = lead({ status: 'MS', lane: 'meeting', follow_up_on: '2027-01-13' });
		expect(line({ lead: l, def: def('MS', 'meeting'), meeting: { day: '2027-01-14', today, was: '2027-01-12' } })?.text).toBe('Next action Wed 13 Jan (call) will move to Fri 15 Jan');
	});
});

describe('withKeep: the body says what the line says', () => {
	it('adds the choice, and nothing with no line', () => {
		expect(withKeep({ code: 'FOK' }, { text: '', keep: false, toggle: null })).toEqual({ code: 'FOK', keep_next_action: false });
		expect(withKeep({ code: 'FOK' }, null)).toEqual({ code: 'FOK' });
		expect(withKeep({ code: 'MS' }, { text: '', keep: null, toggle: null })).toEqual({ code: 'MS' });
	});
});

describe('bulkNextLine: the bulk status change', () => {
	const def = (code: string, lane: 'working' | 'closed' | 'meeting' = 'working', needs_follow_up = false) => ({ code, lane, needs_follow_up });
	const lead = (status: string, follow_up_on: string | null = '2026-12-23') => ({ status, follow_up_on });

	it('counts the ticked leads that have a next action, kept or cleared as the server would', () => {
		expect(bulkNextLine(def('NNF'), [lead('FU'), lead('FU'), lead('FU', null)])).toMatchObject({
			text: '2 of the selected leads have a next action: it will be kept',
			keep: true,
			toggle: 'Clear it instead'
		});
		expect(bulkNextLine(def('NI', 'closed'), [lead('FU')])).toMatchObject({ text: '1 of the selected leads has a next action: it will be cleared', keep: false });
		expect(bulkNextLine(def('NI', 'closed'), [lead('FU')], true)).toMatchObject({ keep: true, toggle: 'Clear it instead' });
	});

	it('says nothing when no status, a new day is asked, or nobody has a next action', () => {
		expect(bulkNextLine(undefined, [lead('FU')])).toBeNull();
		expect(bulkNextLine(def('CB', 'working', true), [lead('FU')])).toBeNull();
		expect(bulkNextLine(def('NI', 'closed'), [lead('FU', null)])).toBeNull();
	});

	it('words it for all of them when the page does not hold the leads', () => {
		expect(bulkNextLine(def('NI', 'closed'), null)).toMatchObject({ text: 'Any next actions will be cleared', keep: false });
	});

	it('No response or Find other KDM: Call back and Mail brochure lose theirs, unless told', () => {
		expect(bulkNextLine(def('FOK'), [lead('CB'), lead('MB')])).toMatchObject({ keep: false });
		expect(bulkNextLine(def('FOK'), [lead('FU')])).toMatchObject({ keep: true });
		const mixed = [lead('CB'), lead('FU')];
		expect(bulkNextLine(def('NR'), mixed)).toMatchObject({ keep: null, toggle: 'Keep them all' });
		expect(bulkNextLine(def('NR'), mixed, true)).toMatchObject({ keep: true });
		expect(bulkNextLine(def('NR'), null)).toMatchObject({ text: 'Any next actions will be kept, except on Call back and Mail brochure leads', keep: null });
	});
});
