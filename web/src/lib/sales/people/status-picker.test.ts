import { describe, expect, it } from 'vitest';
import {
	EMPTY_INPUT,
	addDays,
	buildStatusBody,
	followUpChips,
	bookedMeeting,
	instantAt,
	moreStatuses,
	quickStatuses,
	reasonNeeded
} from './status-picker';
import type { StatusDef } from './types';

const def = (code: string, over: Partial<StatusDef> = {}): StatusDef => ({
	code,
	label: code,
	lane: 'working',
	needs_follow_up: false,
	quick_button: false,
	hidden: false,
	position: 0,
	...over
});
const CB = def('CB', { needs_follow_up: true, quick_button: true, position: 2 });
const MS = def('MS', { lane: 'meeting', quick_button: true, position: 9 });
const NI = def('NI', { lane: 'closed', quick_button: true, position: 11 });
const CO = def('CO', { lane: 'closed', position: 10 });
const NR = def('NR', { position: 8 });
const COLD = def('COLD', { lane: 'closed', hidden: true, position: 20 });

describe('dates', () => {
	it('adds days across a month end', () => {
		expect(addDays('2026-12-30', 3)).toBe('2027-01-02');
	});
	it('offers Tomorrow, 3 days and Next week', () => {
		expect(followUpChips('2026-12-01')).toEqual([
			{ label: 'Tomorrow', date: '2026-12-02' },
			{ label: '3 days', date: '2026-12-04' },
			{ label: 'Next week', date: '2026-12-08' }
		]);
	});
	it('turns a day and time on a wall clock into an instant', () => {
		expect(instantAt('2026-12-10', '15:30', 'Asia/Kolkata')).toBe('2026-12-10T10:00:00.000Z');
		expect(instantAt('2026-12-10', '09:00', 'UTC')).toBe('2026-12-10T09:00:00.000Z');
		// New York is on winter time in December.
		expect(instantAt('2026-12-10', '09:00', 'America/New_York')).toBe('2026-12-10T14:00:00.000Z');
	});
});

describe('which buttons', () => {
	const all = [COLD, NI, NR, MS, CB, CO];
	it('shows the quick ones in list order, never hidden ones', () => {
		expect(quickStatuses(all).map((d) => d.code)).toEqual(['CB', 'MS', 'NI']);
	});
	it('puts the rest, not hidden, under More', () => {
		expect(moreStatuses(all).map((d) => d.code)).toEqual(['NR', 'CO']);
	});
});

describe('the reason rule', () => {
	it('is needed only when leaving MS or DC for a closed status but CO', () => {
		expect(reasonNeeded('MS', NI)).toBe(true);
		expect(reasonNeeded('DC', NI)).toBe(true);
		expect(reasonNeeded('MS', CO)).toBe(false);
		expect(reasonNeeded('CB', NI)).toBe(false);
	});
});

describe('buildStatusBody', () => {
	it('keeps a follow-up with its time', () => {
		const r = buildStatusBody(CB, { ...EMPTY_INPUT, followUpOn: '2026-12-04', followUpTime: '15:30' }, 'UNKNOWN');
		expect(r).toEqual({
			ok: true,
			body: { code: 'CB', follow_up_on: '2026-12-04', follow_up_time: '15:30:00', follow_up_action: 'call' }
		});
	});
	it('refuses a call back without a date, sending nothing', () => {
		expect(buildStatusBody(CB, EMPTY_INPUT, 'UNKNOWN')).toEqual({ ok: false, error: 'follow_up_date_required' });
	});
	it('needs a day and a time for a meeting', () => {
		expect(buildStatusBody(MS, { ...EMPTY_INPUT, meetingDay: '2026-12-10' }, 'CB')).toEqual({
			ok: false,
			error: 'meeting_time_required'
		});
		const r = buildStatusBody(MS, { ...EMPTY_INPUT, meetingDay: '2026-12-10', meetingTime: '15:30' }, 'CB');
		expect(r.ok && r.body.meeting_at).toBe('2026-12-10T10:00:00.000Z');
	});
	// D3 (owner, 15 Dec): the closed status is the reason, so leaving a meeting for a closed status
	// asks for nothing more; a reason typed by an older screen is still sent.
	it('needs no reason when leaving a meeting for not interested: the closed status is the reason', () => {
		expect(buildStatusBody(NI, EMPTY_INPUT, 'MS')).toEqual({ ok: true, body: { code: 'NI' } });
		const r = buildStatusBody(NI, { ...EMPTY_INPUT, reason: ' Budget ' }, 'MS');
		expect(r).toEqual({ ok: true, body: { code: 'NI', lost_reason: 'Budget' } });
		expect(buildStatusBody(NI, EMPTY_INPUT, 'CB')).toEqual({ ok: true, body: { code: 'NI' } });
	});
	it('ignores a follow-up date for a status that does not keep one', () => {
		const r = buildStatusBody(NR, { ...EMPTY_INPUT, followUpOn: '2026-12-04' }, 'UNKNOWN');
		expect(r).toEqual({ ok: true, body: { code: 'NR' } });
	});
});

describe('a meeting booked on the wrap-up card (QA I2)', () => {
	it('chooses MS with the booked day and time on the rep clock, keeping the remarks', () => {
		const before = { ...EMPTY_INPUT, followUpOn: '2026-12-10', meetingRemarks: 'Bring the reel' };
		const b = bookedMeeting([CB, MS], before, '2026-12-11T10:00:00.000Z', 'Asia/Kolkata');
		expect(b?.def.code).toBe('MS');
		expect(b?.input).toEqual({ ...EMPTY_INPUT, meetingDay: '2026-12-11', meetingTime: '15:30', meetingRemarks: 'Bring the reel' });
	});

	it('builds the same request the booking made', () => {
		const at = '2026-12-11T14:00:00.000Z';
		const b = bookedMeeting([MS], EMPTY_INPUT, at, 'America/New_York');
		expect(b?.input.meetingDay).toBe('2026-12-11');
		expect(b?.input.meetingTime).toBe('09:00');
		const built = buildStatusBody(b!.def, b!.input, 'CB', 'America/New_York');
		expect(built).toEqual({ ok: true, body: { code: 'MS', meeting_at: at } });
	});

	it('is nothing without a meeting status', () => {
		expect(bookedMeeting([CB], EMPTY_INPUT, '2026-12-11T10:00:00.000Z', 'UTC')).toBeNull();
	});

	it('keeps the meeting status already chosen (17 Dec: the date is asked once)', () => {
		const DEMO = { ...MS, code: 'DEMO', label: 'Demo booked' };
		const b = bookedMeeting([CB, MS, DEMO], EMPTY_INPUT, '2026-12-11T10:00:00.000Z', 'Asia/Kolkata', DEMO);
		expect(b?.def.code).toBe('DEMO');
		expect(bookedMeeting([CB, MS], EMPTY_INPUT, '2026-12-11T10:00:00.000Z', 'Asia/Kolkata', CB)?.def.code).toBe('MS');
	});
});

describe('the next action with a status (CRM feedback, 14 Dec)', () => {
	it('a follow-up status sends the action and what we wait for', () => {
		const r = buildStatusBody(CB, { ...EMPTY_INPUT, followUpOn: '2026-12-18', action: 'email', waitingFor: ' A reply to my email ' }, 'NR');
		expect(r).toEqual({
			ok: true,
			body: { code: 'CB', follow_up_on: '2026-12-18', follow_up_action: 'email', waiting_for: 'A reply to my email' }
		});
	});
	it('a status without follow-up sends keep_next_action only when the rep chose', () => {
		expect(buildStatusBody(NR, { ...EMPTY_INPUT }, 'UNKNOWN')).toEqual({ ok: true, body: { code: 'NR' } });
		expect(buildStatusBody(NR, { ...EMPTY_INPUT, keepNext: false }, 'UNKNOWN')).toEqual({
			ok: true,
			body: { code: 'NR', keep_next_action: false }
		});
		expect(buildStatusBody(NI, { ...EMPTY_INPUT, keepNext: true }, 'UNKNOWN')).toEqual({
			ok: true,
			body: { code: 'NI', keep_next_action: true }
		});
	});
});
