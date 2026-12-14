import { describe, expect, it, vi } from 'vitest';
import { errorText } from '$lib/admin/errors';
import { GOOGLE_REFUSALS, defaultStart, inputsFor, instantOf, onceOnly, resultOf } from './book-meeting';

describe('book a meeting', () => {
	it('the_default_time_is_the_next_half_hour', () => {
		// Fri 11 Dec 2026, 10:07 in Kolkata (04:37 UTC).
		const now = new Date('2026-12-11T04:37:00Z');
		expect(defaultStart(now, 'Asia/Kolkata').toISOString()).toBe('2026-12-11T05:00:00.000Z');
	});

	it('the_default_time_is_inside_the_persons_working_hours', () => {
		// 19:10 in Kolkata on a Friday: the next working half hour is Monday 9:00 there.
		const now = new Date('2026-12-11T13:40:00Z');
		expect(defaultStart(now, 'Asia/Kolkata').toISOString()).toBe('2026-12-14T03:30:00.000Z');
		// 7:00 in Dubai: 9:00 the same day.
		expect(defaultStart(new Date('2026-12-10T03:00:00Z'), 'Asia/Dubai').toISOString()).toBe(
			'2026-12-10T05:00:00.000Z'
		);
		// A meeting must end by 18:00: 17:45 is too late for 30 minutes.
		expect(defaultStart(new Date('2026-12-10T12:10:00Z'), 'Asia/Kolkata').toISOString()).toBe(
			'2026-12-11T03:30:00.000Z'
		);
	});

	it('the_date_and_time_fields_round_trip_in_a_zone', () => {
		const at = new Date('2026-12-11T10:00:00Z');
		expect(inputsFor(at, 'Asia/Kolkata')).toEqual({ date: '2026-12-11', time: '15:30' });
		expect(instantOf('2026-12-11', '15:30', 'Asia/Kolkata')?.toISOString()).toBe('2026-12-11T10:00:00.000Z');
		expect(instantOf('2026-12-11', '', 'Asia/Kolkata')).toBeNull();
	});

	it('the_result_view_shows_the_copy_text', () => {
		const r = resultOf({ id: 'm1', meet_url: 'https://meet.google.com/a', copy_text: 'Hi Anita, …', at: '2026-12-11T10:00:00Z' });
		expect(r).toEqual({ meetUrl: 'https://meet.google.com/a', copyText: 'Hi Anita, …', at: '2026-12-11T10:00:00Z' });
	});

	it('onbooked_is_called_once', () => {
		const onbooked = vi.fn();
		const finish = onceOnly(onbooked);
		finish({ at: '2026-12-11T10:00:00Z' });
		finish({ at: '2026-12-11T10:00:00Z' });
		expect(onbooked).toHaveBeenCalledTimes(1);
		expect(onbooked).toHaveBeenCalledWith({ at: '2026-12-11T10:00:00Z' });
		expect(() => onceOnly(undefined)({ at: 'x' })).not.toThrow();
	});
});

describe('Google refuses or does not answer', () => {
	const answer = (status: number, error: string) => new Response(JSON.stringify({ error, code: error }), { status });
	it('a_calendar_refusal_says_why', async () => {
		expect(await errorText(answer(409, 'calendar_refused'), GOOGLE_REFUSALS)).toBe(
			'Google Calendar refused to create the meeting. Ask an Admin to check that Google Calendar is switched on for the portal.'
		);
	});
	it('an_outage_says_the_meeting_was_not_booked', async () => {
		expect(await errorText(answer(503, 'google_unavailable'), GOOGLE_REFUSALS)).toBe(
			'Google Calendar did not answer. The meeting was not booked. Try again in a moment.'
		);
	});
	it('another_5xx_keeps_the_general_sentence', async () => {
		expect(await errorText(answer(500, 'internal'), GOOGLE_REFUSALS)).toMatch(/^Something went wrong on our side/);
	});
});
