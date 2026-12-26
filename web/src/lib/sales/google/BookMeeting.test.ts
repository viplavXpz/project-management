import { describe, expect, it, vi } from 'vitest';
import { errorText } from '$lib/admin/errors';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { EMAIL_NEEDED, EMAIL_REFUSALS, GOOGLE_REFUSALS, INVITATION_NOTE, OPTED_OUT, canBook, defaultStart, emailOk, givenStart, guestText, guestsBefore, inputsFor, instantOf, invitedClient, meetingPreset, onceOnly, resultOf, whenText } from './book-meeting';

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
		expect(r).toEqual({ meetUrl: 'https://meet.google.com/a', copyText: 'Hi Anita, …', at: '2026-12-11T10:00:00Z', guests: [] });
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
	it('an_outage_says_book_again_invites_nobody_twice', async () => {
		// Round 3 (5.2): Google may have made it; Book again takes up the same booking, and (round 4,
		// 5.3) the same time pressed again sends no second invitation.
		expect(await errorText(answer(503, 'google_unavailable'), GOOGLE_REFUSALS)).toBe(
			"Google didn't answer, so the booking isn't confirmed. Press Book again with the same time; the client won't get a second invitation."
		);
	});
	it('a_rate_limit_says_try_again_later_not_ask_an_admin', async () => {
		// Round 4 (5.5): a 403 for a rate limit is busy, never "switch on Google Calendar".
		const busy = await errorText(answer(503, 'calendar_busy'), GOOGLE_REFUSALS);
		expect(busy).toBe('Google Calendar is busy right now, so nothing was booked. Try again in a few minutes.');
		expect(busy).not.toMatch(/Admin/);
	});
	it('a_daily_limit_says_tomorrow_not_a_few_minutes', async () => {
		// Round 5 (3.8): Google's daily or usage limit is not "busy": trying again soon won't help.
		const limit = await errorText(answer(503, 'calendar_limit'), GOOGLE_REFUSALS);
		expect(limit).toBe("Google's daily calendar limit is reached, so nothing was booked. Try again tomorrow or ask the sales manager.");
		expect(limit).not.toMatch(/few minutes/);
	});
	it('a_reps_own_calendar_limits_say_a_colleague_can_book', async () => {
		// Round 6 (3.4): one account's usage limits are not the portal's: they lift within a day.
		const own = await errorText(answer(503, 'calendar_account_limit'), GOOGLE_REFUSALS);
		expect(own).toBe(
			"Your Google account hit Google Calendar's usage limits (often too many invitations to outside guests), so nothing was booked. It lifts by itself within a day; a colleague can book this one meanwhile."
		);
		expect(own).not.toMatch(/tomorrow|few minutes|Admin/);
	});
	it('a_second_press_waits_for_the_first', async () => {
		// Round 4 (5.3): a press while another is asking Google waits.
		expect(await errorText(answer(409, 'request_in_progress'), GOOGLE_REFUSALS)).toBe('A booking for this lead is on its way. Wait a moment.');
	});
	it('another_5xx_keeps_the_general_sentence', async () => {
		expect(await errorText(answer(500, 'internal'), GOOGLE_REFUSALS)).toMatch(/^Something went wrong on our side/);
	});
});

describe('the meeting date is asked once (17 Dec)', () => {
	const now = new Date('2026-12-17T06:00:00Z');

	it('a day and time already chosen come in when they are still ahead', () => {
		expect(givenStart('2026-12-18', '15:00', 'Asia/Kolkata', now)).toEqual({ date: '2026-12-18', time: '15:00' });
		// 11:00 in Kolkata on the 17th is 05:30 UTC: already gone.
		expect(givenStart('2026-12-17', '11:00', 'Asia/Kolkata', now)).toBeNull();
		expect(givenStart('', '15:00', 'Asia/Kolkata', now)).toBeNull();
		expect(givenStart('2026-12-18', '', 'Asia/Kolkata', now)).toBeNull();
	});

	it('is the rep’s clock: the same words are another instant in another zone', () => {
		// 11:00 in London on the 17th is 11:00 UTC, still ahead of 06:00 UTC.
		expect(givenStart('2026-12-17', '11:00', 'Europe/London', now)).toEqual({ date: '2026-12-17', time: '11:00' });
	});

	it('says the chosen day and time in one line', () => {
		expect(whenText('2026-12-18', '15:00')).toBe('Fri 18 Dec at 15:00');
		expect(whenText('bad', '15:00')).toBe('15:00');
	});
});

describe('no second meeting from the lead page (review, 17 Dec)', () => {
	const at = '2026-12-18T09:30:00Z';

	it('starts from the meeting a status set, never from a meeting already booked', () => {
		expect(meetingPreset({ lane: 'meeting', meeting_at: at, meeting_id: null }, 'Asia/Kolkata')).toEqual({ day: '2026-12-18', time: '15:00' });
		expect(meetingPreset({ lane: 'meeting', meeting_at: at, meeting_id: 'm1' }, 'Asia/Kolkata')).toEqual({ day: '', time: '' });
		expect(meetingPreset({ lane: 'working', meeting_at: at, meeting_id: null }, 'Asia/Kolkata')).toEqual({ day: '', time: '' });
	});

	it('offers Book meeting only while nothing is booked', () => {
		expect(canBook({ meeting_id: null })).toBe(true);
		expect(canBook({})).toBe(true);
		expect(canBook({ meeting_id: 'm1' })).toBe(false);
	});

	it('says why a second booking was refused', () => {
		expect(GOOGLE_REFUSALS.already_booked).toMatch(/already has a meeting booked/);
	});
});

describe('the client is always invited (23 Dec)', () => {
	it('takes the addresses the server takes', () => {
		for (const ok of ['anita@brightleaf.example', '  Anita.Rao@Brightleaf.co.in ']) expect(emailOk(ok), ok).toBe(true);
		for (const bad of ['', 'anita', 'anita@', '@brightleaf.example', 'anita@brightleaf', 'a@b@c.example', 'anita rao@x.example', 'a,b@x.example', 'anita@.example', 'anita@x.example.'])
			expect(emailOk(bad), bad).toBe(false);
	});

	it('lists the guests before booking: the client, you as organizer, the colleagues ticked', () => {
		const team = [
			{ id: 'u2', name: 'Rina' },
			{ id: 'u3', name: 'Dev' }
		];
		const guests = guestsBefore({ name: 'Anita Rao', email: 'anita@brightleaf.example' }, team, ['u3']);
		expect(guests.map((g) => guestText(g))).toEqual(['Anita Rao, anita@brightleaf.example', 'you, organizer', 'Dev']);
		// No email yet: the client is still the first guest, waiting for one.
		expect(guestText(guestsBefore({ name: 'Anita Rao', email: null }, team, [])[0])).toBe('Anita Rao, no email yet');
	});

	it('names another rep as the organizer on their meeting', () => {
		expect(guestText({ name: 'Ravi', role: 'organizer' }, false)).toBe('Ravi, organizer');
	});

	it('says why the email is needed, and no longer offers booking without the client', () => {
		expect(EMAIL_NEEDED).toBe('The invite goes to the client, so their email is needed.');
		expect(EMAIL_REFUSALS.no_email).toBe(EMAIL_NEEDED);
		const dialog = readFileSync(fileURLToPath(new URL('./BookMeeting.svelte', import.meta.url)), 'utf8');
		expect(dialog).not.toContain('invite_person');
		expect(dialog).not.toContain('Invite the person by email');
		expect(dialog).toContain('data-testid="meeting-email"');
		expect(dialog).toContain('data-testid="meeting-guests"');
	});

	it('an opted-out client is named as not invited, and the reason is said before Book', () => {
		const g = guestsBefore({ name: 'Anita Rao', email: 'anita@brightleaf.example', optedOut: true }, [], [])[0];
		expect(g.email).toBeNull();
		expect(guestText(g)).toBe('Anita Rao, opted out of email: not invited');
		expect(OPTED_OUT).toBe("This client opted out of email, so an invite can't be sent.");
		expect(EMAIL_REFUSALS.opted_out).toBe(OPTED_OUT);
		const dialog = readFileSync(fileURLToPath(new URL('./BookMeeting.svelte', import.meta.url)), 'utf8');
		expect(dialog).toContain('data-testid="meeting-opted-out"');
		expect(dialog).toMatch(/bookBlocked = \$derived\([^)]*optedOut/);
	});

	it('the outcome form learns the address the invitation went to', () => {
		const guests = [
			{ name: 'You', role: 'organizer', email: 'ravi@xperie.nz' },
			{ name: 'Anita Rao', email: 'anita@brightleaf.example', role: 'client' }
		];
		expect(invitedClient({ guests, attendees: ['x@y.example'] })).toBe('anita@brightleaf.example');
		expect(invitedClient({ attendees: ['anita@brightleaf.example', 'rina@xperie.nz'] })).toBe('anita@brightleaf.example');
		expect(invitedClient({})).toBeNull();
		// The window starts from the form's typed address, and hands back the invited one.
		const dialog = readFileSync(fileURLToPath(new URL('./BookMeeting.svelte', import.meta.url)), 'utf8');
		expect(dialog).toContain('typedEmail = givenEmail.trim()');
		expect(dialog).toContain('email: invitedClient(r.data)');
		const form = readFileSync(fileURLToPath(new URL('../people/OutcomeForm.svelte', import.meta.url)), 'utf8');
		expect(form.match(/<BookMeeting [^>]*email=\{emailTyped\}/g)?.length).toBe(2);
	});

	it('the result view carries the guests', () => {
		const guests = [{ name: 'Anita Rao', email: 'anita@brightleaf.example', role: 'client' }];
		expect(resultOf({ copy_text: '', at: '2026-12-11T10:00:00Z', guests }).guests).toEqual(guests);
	});
});

describe('the invitation carries only what is typed for it (round 4, 5.1)', () => {
	const dialog = readFileSync(fileURLToPath(new URL('./BookMeeting.svelte', import.meta.url)), 'utf8');
	const page = readFileSync(fileURLToPath(new URL('../../../routes/(app)/sales/people/[id]/+page.svelte', import.meta.url)), 'utf8');

	it('the lead page never hands the lead\'s stored remarks to Book meeting', () => {
		const tag = page.match(/<BookMeeting [^\n]*/)?.[0] ?? '';
		expect(tag).not.toBe('');
		expect(tag).not.toContain('remarks');
		expect(tag).not.toContain('meeting_remarks');
	});

	it('the window shows the note before Book, empty unless typed, and posts only that', () => {
		expect(INVITATION_NOTE).toBe("Remarks · goes on the client's invitation");
		expect(dialog).toContain('<Field label={INVITATION_NOTE} optional>');
		expect(dialog).toContain('bind:value={note}');
		expect(dialog).toContain('note = remarks.trim()');
		expect(dialog).toContain('{ remarks: note.trim() }');
		expect(dialog).not.toContain('remarks: remarks.trim()');
	});
});
