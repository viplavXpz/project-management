import { describe, expect, it } from 'vitest';
import { bookedMeetingText, comingBooking, needsCancelChoice, notBooked, oddMeetingAsk, othersMeetingText } from './meeting-guards';

const ist = 'Asia/Kolkata';
const now = new Date('2027-01-10T06:00:00Z');
// 3:00 pm in India on Tue 12 Jan.
const at = '2027-01-12T09:30:00.000Z';
const past = '2027-01-09T09:30:00.000Z';

describe('the odd-hour question on a meeting saved without booking', () => {
	it('offers the afternoon for a small hour', () => {
		expect(oddMeetingAsk('2027-01-12', '02:00', null, ist, now)).toEqual({
			at: '2027-01-11T20:30:00.000Z',
			question: "That's 2:00 at night for you. Did you mean 2:00 PM?",
			use: { time: '14:00', at: '2027-01-12T08:30:00.000Z', label: 'Use 2:00 PM' },
			keep: 'Keep 2:00 AM'
		});
	});
	it('only keeps a late evening, and asks about the lead’s hour', () => {
		const late = oddMeetingAsk('2027-01-12', '21:00', null, ist, now);
		expect(late).toMatchObject({ question: "That's 9:00 at night for you.", use: null, keep: 'Keep 9:00 PM' });
		const theirs = oddMeetingAsk('2027-01-12', '15:00', 'America/New_York', ist, now);
		expect(theirs?.question).toMatch(/for the lead.*is that right\?$/);
		expect(theirs?.use).toBeNull();
	});
	it('says nothing for an ordinary hour or an unfinished one', () => {
		expect(oddMeetingAsk('2027-01-12', '15:00', ist, ist, now)).toBeNull();
		expect(oddMeetingAsk('2027-01-12', '', ist, ist, now)).toBeNull();
	});
	it('offers only the afternoon once the small hour has passed', () => {
		// 11:30 in India on the 10th: 02:00 today has passed, 14:00 has not.
		expect(oddMeetingAsk('2027-01-10', '02:00', null, ist, now)?.keep).toBeNull();
		expect(oddMeetingAsk('2027-01-09', '02:00', null, ist, now)).toBeNull();
	});
});

describe('the odd-hour question by the lead’s clock', () => {
	const ny = 'America/New_York';
	it('offers no afternoon when the small hour is a good one for a New York lead', () => {
		// 02:00 in India on the 12th is 3:30 pm on the 11th in New York.
		const a = oddMeetingAsk('2027-01-12', '02:00', ny, ist, now);
		expect(a).toMatchObject({ question: "That's 2:00 at night for you, 3:30 PM for them. Keep it?", use: null, keep: 'Keep 2:00 AM' });
	});
	it('offers the afternoon for a lead on the same clock, or on none known', () => {
		for (const zone of [ist, null, 'Nowhere/Town']) {
			const a = oddMeetingAsk('2027-01-12', '02:00', zone, ist, now);
			expect(a?.question).toBe("That's 2:00 at night for you. Did you mean 2:00 PM?");
			expect(a?.use?.time).toBe('14:00');
		}
	});
	it('offers it when both clocks are odd and the afternoon is good for both', () => {
		// 02:00 in India is 8:30 pm in London; 14:00 is 8:30 am there.
		const a = oddMeetingAsk('2027-01-12', '02:00', 'Europe/London', ist, now);
		expect(a?.question).toBe("That's 2:00 at night for you (8:30 PM for them). Did you mean 2:00 PM?");
		expect(a?.use?.time).toBe('14:00');
	});
	it('offers none when the afternoon is odd for the lead', () => {
		// 07:30 in India is 9:00 pm in New York, and 19:30 is 9:00 am: offered there.
		expect(oddMeetingAsk('2027-01-12', '07:30', ny, ist, now)?.use?.time).toBe('19:30');
		// 05:00 in India is 12:30 pm in Auckland (a good hour), and 17:00 is past midnight there.
		const b = oddMeetingAsk('2027-01-12', '05:00', 'Pacific/Auckland', ist, now);
		expect(b?.use).toBeNull();
	});
});

describe('keep or cancel the booked meeting', () => {
	const lead = { lane: 'meeting', meeting_id: 'm1', meeting_at: at };
	const cb = { lane: 'working', code: 'CB' };
	it('is asked on leaving the meeting status with a booking ahead', () => {
		expect(needsCancelChoice(lead, cb, now)).toBe(true);
		expect(needsCancelChoice(lead, { lane: 'closed', code: 'NI' }, now)).toBe(true);
	});
	it('is not asked for a held meeting, another meeting status, or nothing booked', () => {
		expect(needsCancelChoice(lead, { lane: 'working', code: 'DC' }, now)).toBe(false);
		expect(needsCancelChoice(lead, { lane: 'meeting', code: 'MS' }, now)).toBe(false);
		expect(needsCancelChoice({ ...lead, meeting_id: null }, cb, now)).toBe(false);
		expect(needsCancelChoice({ ...lead, meeting_at: past }, cb, now)).toBe(false);
		expect(needsCancelChoice({ ...lead, lane: 'working' }, cb, now)).toBe(false);
	});
	it('finds the confirmed booking still ahead, whose it is, and says when it is', () => {
		const m = { id: 'm1', at, state: 'booked', mine: true };
		expect(comingBooking([{ ...m, id: 'x', state: 'cancelled' }, m], now)).toEqual({ id: 'm1', at, mine: true, holder: null });
		const other = { ...m, id: 'm2', mine: false, guests: [{ name: 'Rep Two', role: 'organizer' }] };
		expect(comingBooking([m, other], now, 'm2')).toEqual({ id: 'm2', at, mine: false, holder: 'Rep Two' });
		expect(othersMeetingText('Rep Two')).toBe("This meeting is on Rep Two's calendar; ask them to cancel it.");
		expect(othersMeetingText(null)).toBe("This meeting is on another rep's calendar; ask them to cancel it.");
		expect(comingBooking([{ ...m, confirmed: false }, { ...m, at: past }], now)).toBeNull();
		expect(bookedMeetingText(at, ist)).toBe('This lead has a meeting on Tue 12 Jan, 15:00 with a Google invite.');
	});
});

describe('a meeting time that was never booked', () => {
	it('is a meeting status with a time ahead and no booked meeting', () => {
		expect(notBooked({ lane: 'meeting', meeting_at: at, meeting_id: null }, now)).toBe(true);
		expect(notBooked({ lane: 'meeting', meeting_at: at, meeting_id: 'm1' }, now)).toBe(false);
		expect(notBooked({ lane: 'meeting', meeting_at: past }, now)).toBe(false);
		expect(notBooked({ lane: 'meeting', meeting_at: null }, now)).toBe(false);
		expect(notBooked({ lane: 'working', meeting_at: at }, now)).toBe(false);
	});
});
