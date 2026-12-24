import { describe, expect, it } from 'vitest';
import {
	afterRefusal,
	closeAction,
	enterSaves,
	escapeAction,
	followChips,
	outcomeKey,
	refusalText,
	restoreTarget,
	saveReady,
	saveWhy,
	savePlan,
	laterTodayAt,
	statusKeys,
	statusNote,
	bookedPick,
	extrasBook
} from './outcome';

const key = (k: string, mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) => ({
	key: k,
	ctrlKey: false,
	metaKey: false,
	altKey: false,
	shiftKey: false,
	...mods
});

describe('the keys of the outcome form', () => {
	it('1 to 6 pick a quick status, by place', () => {
		expect(outcomeKey(key('1'), false)).toEqual({ type: 'status', index: 0 });
		expect(outcomeKey(key('6'), false)).toEqual({ type: 'status', index: 5 });
		expect(outcomeKey(key('7'), false)).toBeNull();
		expect(outcomeKey(key('0'), false)).toBeNull();
	});
	it('T is tomorrow and L is later today, either case', () => {
		expect(outcomeKey(key('t'), false)).toEqual({ type: 'tomorrow' });
		expect(outcomeKey(key('T'), false)).toEqual({ type: 'tomorrow' });
		expect(outcomeKey(key('l'), false)).toEqual({ type: 'later' });
	});
	it('Ctrl+Enter (or Cmd+Enter) saves and goes to the next lead, even while typing', () => {
		expect(outcomeKey(key('Enter', { ctrlKey: true }), true)).toEqual({ type: 'save' });
		expect(outcomeKey(key('Enter', { metaKey: true }), false)).toEqual({ type: 'save' });
		expect(outcomeKey(key('Enter'), false)).toBeNull();
	});
	it('plain Enter saves only when it is said to (a status chosen, focus not in a text box)', () => {
		expect(outcomeKey(key('Enter'), false, true)).toEqual({ type: 'save' });
		expect(outcomeKey(key('Enter'), true, true)).toBeNull();
		expect(outcomeKey(key('Enter'), false, false)).toBeNull();
		expect(outcomeKey(key('Enter', { shiftKey: true }), false, true)).toBeNull();
		expect(outcomeKey(key('Enter', { altKey: true }), false, true)).toBeNull();
	});
	it('letters and digits typed into a text field are the field\'s own', () => {
		expect(outcomeKey(key('1'), true)).toBeNull();
		expect(outcomeKey(key('t'), true)).toBeNull();
		expect(outcomeKey(key('l'), true)).toBeNull();
	});
	it('a key with Ctrl, Alt or Cmd is left to the browser', () => {
		expect(outcomeKey(key('t', { ctrlKey: true }), false)).toBeNull();
		expect(outcomeKey(key('1', { altKey: true }), false)).toBeNull();
		expect(outcomeKey(key('l', { metaKey: true }), false)).toBeNull();
	});
	it('Escape is ignored while the outcome is unsaved, and closes a form opened by hand with nothing typed', () => {
		expect(escapeAction({ pending: true, dirty: false })).toBe('ignore');
		expect(escapeAction({ pending: false, dirty: true })).toBe('ignore');
		expect(escapeAction({ pending: false, dirty: false })).toBe('close');
	});
	it('Enter on a status that is not chosen chooses it and never saves the one chosen before (audit 23 Dec)', () => {
		// "Call back" chosen, Tab to "Not interested", Enter: no save, the button is pressed instead.
		expect(enterSaves('status', true)).toBe(false);
		expect(outcomeKey(key('Enter'), false, enterSaves('status', true))).toBeNull();
		// Enter on the chosen status, or the form itself, saves; Ctrl+Enter saves from anywhere.
		expect(enterSaves('chosen', true)).toBe(true);
		expect(enterSaves('form', true)).toBe(true);
		expect(enterSaves('control', true)).toBe(false);
		expect(enterSaves('chosen', false)).toBe(false);
		expect(outcomeKey(key('Enter', { ctrlKey: true }), false, enterSaves('status', true))).toEqual({ type: 'save' });
	});
	it('Close asks before it throws away what was typed, as Escape never closes then (audit 23 Dec)', () => {
		expect(closeAction({ pending: false, dirty: true })).toBe('ask');
		expect(closeAction({ pending: false, dirty: false })).toBe('close');
	});
	it('names the key beside each quick status, up to six', () => {
		expect(statusKeys(3)).toEqual(['1', '2', '3']);
		expect(statusKeys(9)).toEqual(['1', '2', '3', '4', '5', '6']);
	});
});

describe('the follow-up chips', () => {
	const chips = followChips('2026-12-10');
	it('are Later today, Tomorrow, 3 days and Next week, with their days', () => {
		expect(chips.map((c) => c.label)).toEqual(['Later today', 'Tomorrow', '3 days', 'Next week']);
		expect(chips.map((c) => c.date)).toEqual(['2026-12-10', '2026-12-11', '2026-12-13', '2026-12-17']);
	});
	it('Later today is the one that lets the server choose the time', () => {
		expect(chips.map((c) => c.later)).toEqual([true, false, false, false]);
	});
	it('count across a month end', () => {
		expect(followChips('2026-12-30').map((c) => c.date)).toEqual(['2026-12-30', '2026-12-31', '2027-01-02', '2027-01-06']);
	});
});

describe('what is sent on Save and next', () => {
	const phoneCall = { callId: undefined, source: 'phone' as const };
	it('an unanswered call saves the call as not connected, with the retry the server works out', () => {
		const p = savePlan({ pending: { callId: 'c1', source: 'browser' }, form: 'no_answer', status: null, later: false, remark: '', today: '2026-12-10' });
		expect(p).toEqual({ kind: 'wrapup', body: { source: 'browser', connected: false, call_id: 'c1' } });
	});
	it('a connected call carries the status and the remark', () => {
		const p = savePlan({ pending: phoneCall, form: 'connected', status: { code: 'DC' }, later: false, remark: ' sent deck ', today: '2026-12-10' });
		expect(p).toEqual({ kind: 'wrapup', body: { source: 'phone', connected: true, status: { code: 'DC' }, remark: 'sent deck' } });
	});
	it('Later today after a call lets the server set the call-back', () => {
		const p = savePlan({ pending: { callId: 'c1', source: 'browser' }, form: 'connected', status: null, later: true, remark: 'busy now', today: '2026-12-10' });
		expect(p).toEqual({ kind: 'wrapup', body: { source: 'browser', connected: true, call_id: 'c1', later_today: true, remark: 'busy now' } });
	});
	it('with no call (logged by hand) it sets the status and adds the remark as a note', () => {
		const p = savePlan({ pending: null, form: 'connected', status: { code: 'RE' }, later: false, remark: 'wrote back', today: '2026-12-10' });
		expect(p).toEqual({ kind: 'manual', status: { code: 'RE' }, note: 'wrote back' });
	});
	it('Later today with no call is a timed call-back, the server\'s gap on, on the rep\'s clock (round 2, 24 Dec)', () => {
		// 11:07 in India: back at 14:07, the same as after a call (`later_today`, 3 hours).
		const now = new Date('2026-12-10T05:37:20Z');
		const p = savePlan({ pending: null, form: 'connected', status: null, later: true, remark: '', today: '2026-12-10', now, zone: 'Asia/Kolkata' });
		expect(p).toEqual({ kind: 'manual', status: { code: 'CB', follow_up_on: '2026-12-10', follow_up_time: '14:07' }, note: '' });
	});
	it('Later today by hand follows the rep\'s own zone', () => {
		// 05:37 UTC is 05:37 in London: three hours on is 08:37, before the day starts, so 09:00.
		expect(laterTodayAt(new Date('2026-12-10T05:37:00Z'), 'Europe/London')).toEqual({ on: '2026-12-10', time: '09:00' });
		expect(laterTodayAt(new Date('2026-12-10T09:00:00Z'), 'Europe/London')).toEqual({ on: '2026-12-10', time: '12:00' });
	});
	it('Later today by hand past the working day is the next morning, as the server does', () => {
		// 16:00 in India: 19:00 is past 18:00.
		expect(laterTodayAt(new Date('2026-12-11T10:30:00Z'), 'Asia/Kolkata')).toEqual({ on: '2026-12-12', time: '09:00' });
		// Late at night: three hours on is tomorrow.
		expect(laterTodayAt(new Date('2026-12-11T17:30:00Z'), 'Asia/Kolkata')).toEqual({ on: '2026-12-12', time: '09:00' });
	});
});

describe('when Save and next can be pressed', () => {
	it('not while a save runs', () => {
		expect(saveReady({ form: 'no_answer', hasStatus: false, later: false, saving: true })).toBe(false);
	});
	it('an unanswered call needs nothing more', () => {
		expect(saveReady({ form: 'no_answer', hasStatus: false, later: false, saving: false })).toBe(true);
	});
	it('a connected call or a logged outcome needs a status or Later today', () => {
		expect(saveReady({ form: 'connected', hasStatus: false, later: false, saving: false })).toBe(false);
		expect(saveReady({ form: 'connected', hasStatus: true, later: false, saving: false })).toBe(true);
		expect(saveReady({ form: 'connected', hasStatus: false, later: true, saving: false })).toBe(true);
	});
});

describe('a refused save (the status was removed)', () => {
	it('says so in plain words', () => {
		expect(refusalText('status_gone')).toBe('That status was removed. Pick another.');
	});
	it('keeps the remark, the day and the time, and drops only the status', () => {
		const draft = { code: 'HP', remark: 'asked for a call on Monday', followOn: '2026-12-14', followTime: '10:30', later: false };
		expect(afterRefusal(draft, 'status_gone')).toEqual({ ...draft, code: null });
	});
	it('leaves the draft alone for any other refusal', () => {
		const draft = { code: 'HP', remark: 'x', followOn: '', followTime: '', later: false };
		expect(afterRefusal(draft, 'stale')).toEqual(draft);
	});
});

describe('an outcome left unsaved is asked for again', () => {
	const pending = { personId: 'p7', source: 'phone' as const };
	it('takes the rep to that lead from anywhere else', () => {
		expect(restoreTarget(pending, '/sales/today')).toBe('/sales/people/p7');
		expect(restoreTarget(pending, '/sales/people/other')).toBe('/sales/people/p7');
	});
	it('stays when the rep is already on that lead', () => {
		expect(restoreTarget(pending, '/sales/people/p7')).toBeNull();
	});
	it('does nothing when no outcome waits', () => {
		expect(restoreTarget(null, '/sales/today')).toBeNull();
	});
	it('does not drag the rep away from sign-in or the sales settings', () => {
		expect(restoreTarget(pending, '/sign-in')).toBeNull();
		expect(restoreTarget(pending, '/settings/sales/statuses')).toBeNull();
		expect(restoreTarget(pending, '/settings/email')).toBeNull();
	});
});

describe('review focus 4: a reload or a sign-in elsewhere still asks for the outcome', () => {
	const memory = () => {
		const m = new Map<string, string>();
		return {
			getItem: (k: string) => m.get(k) ?? null,
			setItem: (k: string, v: string) => void m.set(k, v),
			removeItem: (k: string) => void m.delete(k)
		} as unknown as Storage;
	};

	it('a phone call kept in the browser comes back after a reload, and the rep is taken to that lead', async () => {
		const { wrapUp } = await import('../wrapup.svelte');
		const storage = memory();
		wrapUp.close();
		wrapUp.remember(storage, 'u1');
		wrapUp.open({ personId: 'p9', source: 'phone', name: 'Sana' });
		// The page is reloaded: the state is gone, the browser kept it.
		wrapUp.remember(null, '');
		expect(wrapUp.pending).not.toBeNull();
		wrapUp.close();
		const back = wrapUp.remember(storage, 'u1');
		expect(back.restored).toBe(true);
		expect(wrapUp.pending?.personId).toBe('p9');
		expect(restoreTarget(wrapUp.pending, '/sales/today')).toBe('/sales/people/p9');
		wrapUp.close();
		wrapUp.remember(null, '');
	});

	it('a browser call the server still holds opens its outcome on this device too', async () => {
		const { wrapUp } = await import('../wrapup.svelte');
		wrapUp.close();
		// The phone dock asks `pending-wrap-up` on load and opens what it finds.
		wrapUp.open({ personId: 'p4', callId: 'c4', connected: true, source: 'browser' });
		expect(restoreTarget(wrapUp.pending, '/sales/people/p1')).toBe('/sales/people/p4');
		wrapUp.close();
		expect(restoreTarget(wrapUp.pending, '/sales/people/p1')).toBeNull();
	});
});

describe('review focus 2: a status renamed or removed while the form is open', async () => {
	const { buildStatusBody, EMPTY_INPUT } = await import('./status-picker');
	const { PEOPLE_MESSAGES } = await import('./messages');
	const def = (over: object) => ({ code: 'HP', label: 'Hot prospect', lane: 'working' as const, needs_follow_up: false, quick_button: true, hidden: false, position: 1, ...over });

	it('a rename of the shown code or the name still saves onto the same status (the key is what is sent)', () => {
		const before = buildStatusBody(def({ short_code: 'HP' }), { ...EMPTY_INPUT }, 'UNKNOWN');
		const after = buildStatusBody(def({ short_code: 'HOT', label: 'Very hot' }), { ...EMPTY_INPUT }, 'UNKNOWN');
		expect(before).toEqual({ ok: true, body: { code: 'HP' } });
		expect(after).toEqual({ ok: true, body: { code: 'HP' } });
	});

	it('a removed status is refused with the plain sentence, and the server code has its own entry', () => {
		expect(PEOPLE_MESSAGES.status_gone).toBe('That status was removed. Pick another.');
		expect(PEOPLE_MESSAGES.unknown_status).toBeUndefined();
	});

	it('after the refusal the form stays open with what was typed, and only the status is dropped', () => {
		const draft = { code: 'HP', remark: 'asked for the reel', followOn: '2026-12-14', followTime: '10:30', later: false };
		expect(afterRefusal(draft, 'status_gone')).toEqual({ ...draft, code: null });
	});
});

describe('Save and next says why it is grey (A11Y-5)', () => {
	it('names what is missing, and says nothing when it can be pressed or is saving', () => {
		expect(saveWhy({ form: 'connected', ready: false, saving: false, missing: null })).toBe('Choose a status first.');
		expect(saveWhy({ form: 'connected', ready: false, saving: false, missing: 'Pick the next action’s day.' })).toBe('Pick the next action’s day.');
		expect(saveWhy({ form: 'connected', ready: true, saving: false, missing: null })).toBe('');
		expect(saveWhy({ form: 'connected', ready: false, saving: true, missing: null })).toBe('');
		expect(saveWhy({ form: 'no_answer', ready: false, saving: false, missing: null })).toBe('');
	});
});

describe('the line under a chosen status', () => {
	it('says what saving will do', () => {
		// Review 8.9: the words follow the outcome; only a call-back is "to call back".
		expect(statusNote({ needs_follow_up: true, lane: 'working' })).toBe('Pick the next action’s day below.');
		expect(statusNote({ code: 'CB', needs_follow_up: true, lane: 'working' })).toBe('Pick the day to call back below.');
		expect(statusNote({ needs_follow_up: false, lane: 'meeting' })).toBe('Pick the meeting day below.');
		expect(statusNote({ needs_follow_up: false, lane: 'closed' })).toContain('takes it out of your queue');
		expect(statusNote({ needs_follow_up: false, lane: 'working' })).toBe('');
	});
});

describe('after a meeting is booked from the form (review, 17 Dec)', () => {
	it('refuses a status that is not a meeting, with the reason', () => {
		expect(bookedPick('2026-12-18T09:30:00Z', { lane: 'working' })).toMatch(/meeting is booked/);
		expect(bookedPick('2026-12-18T09:30:00Z', { lane: 'closed' })).toMatch(/meeting is booked/);
		expect(bookedPick('2026-12-18T09:30:00Z', { lane: 'meeting' })).toBeNull();
		expect(bookedPick(null, { lane: 'working' })).toBeNull();
	});

	it('offers the extra Book meeting only with nothing booked and no meeting status waiting', () => {
		expect(extrasBook({ lane: 'working' }, null, null)).toBe(true);
		expect(extrasBook(null, null, null)).toBe(true);
		expect(extrasBook({ lane: 'meeting' }, null, null)).toBe(false);
		expect(extrasBook({ lane: 'meeting' }, '2026-12-18T09:30:00Z', null)).toBe(false);
		expect(extrasBook({ lane: 'working' }, null, 'm1')).toBe(false);
	});
});
