import { describe, expect, it } from 'vitest';
import { callText, callTone, lastNote, marketTag, nextStep, placeText, replyBanner, summaryNext } from './lead';

describe('the Call button of the lead page', () => {
	it('names the number it dials', () => {
		expect(callText({ label: 'Call' }, '+919876543210')).toBe('Call +919876543210');
	});
	it('says Call from my phone where browser calling is not available', () => {
		expect(callText({ label: 'Call from my phone' }, '+919876543210')).toBe('Call from my phone');
	});
	it('is just Call when the person has no number', () => {
		expect(callText(null, undefined)).toBe('Call');
	});
	it('is the main (orange) button until the outcome form is open, then it steps back', () => {
		expect(callTone(false)).toBe('main');
		expect(callTone(true)).toBe('quiet');
	});
});

describe('the next step is a sentence (UI review finding 3)', () => {
	const ctx = { today: '2026-12-11', zone: 'Asia/Kolkata' };
	const person = (over: Record<string, unknown> = {}) => ({
		statusName: 'Call back',
		status: 'CB',
		lane: 'working' as const,
		follow_up_on: null as string | null,
		follow_up_time: null as string | null,
		meeting_at: null as string | null,
		tries: 0,
		tries_max: 5,
		...over
	});

	it('says First call for a lead nobody has called', () => {
		expect(nextStep(person({ statusName: 'New lead', status: 'UNKNOWN' }), ctx)).toBe('First call');
		expect(nextStep(person({ statusName: 'Fresh Unqualified Lead', status: 'FU' }), ctx)).toBe('First call');
	});
	it('says the call back today with its time', () => {
		expect(nextStep(person({ follow_up_on: '2026-12-11', follow_up_time: '15:00:00' }), ctx)).toBe('Call back today at 15:00');
		expect(nextStep(person({ follow_up_on: '2026-12-11', follow_up_time: '15:30:00' }), ctx)).toBe('Call back today at 15:30');
		expect(nextStep(person({ follow_up_on: '2026-12-11', follow_up_time: '09:05' }), ctx)).toBe('Call back today at 09:05');
	});
	it('says the call back on a later day, with the time when there is one', () => {
		expect(nextStep(person({ follow_up_on: '2026-12-18' }), ctx)).toBe('Call back on Fri 18 Dec');
		expect(nextStep(person({ follow_up_on: '2026-12-18', follow_up_time: '10:30:00' }), ctx)).toBe('Call back on Fri 18 Dec at 10:30');
	});
	it('says Call back by the status key when a studio renamed the status', () => {
		expect(nextStep(person({ statusName: 'Ring again', follow_up_on: '2026-12-11', follow_up_time: '15:00:00' }), ctx)).toBe('Call back today at 15:00');
	});
	it('says a call back that is late', () => {
		expect(nextStep(person({ follow_up_on: '2026-12-09' }), ctx)).toBe('Call back on Wed 9 Dec, late');
	});
	it('names another status that needs a date by its own words', () => {
		expect(nextStep(person({ statusName: 'Interested', status: 'IN', follow_up_on: '2026-12-14' }), ctx)).toBe('Call on Mon 14 Dec');
		expect(nextStep(person({ statusName: 'Discovery call done', status: 'DC', follow_up_on: '2026-12-11' }), ctx)).toBe('Call today');
		expect(nextStep(person({ statusName: 'Discovery call done', status: 'DC', follow_up_on: '2026-12-09', follow_up_time: '10:00' }), ctx)).toBe('Call on Wed 9 Dec at 10:00, late');
	});
	it('says the meeting in the rep\'s zone', () => {
		// 03:30 UTC is 9:00 am in India.
		expect(nextStep(person({ statusName: 'Meeting set', status: 'MS', lane: 'meeting', meeting_at: '2026-12-11T03:30:00Z' }), ctx)).toBe('Meeting on Fri 11 Dec, 09:00');
	});
	it('counts the next try of a lead who did not answer', () => {
		expect(nextStep(person({ statusName: 'No response', status: 'NR', tries: 2, follow_up_on: '2026-12-11' }), ctx)).toBe('Try 3 of 5, due today');
		expect(nextStep(person({ statusName: 'No response', status: 'NR', tries: 2, follow_up_on: '2026-12-14' }), ctx)).toBe('Try 3 of 5, due Mon 14 Dec');
	});
	it('says how it closed', () => {
		expect(nextStep(person({ statusName: 'Not interested', status: 'NI', lane: 'closed' }), ctx)).toBe('Closed: Not interested');
	});
	it('is the status alone with no follow-up, and empty until the name is known (never the raw code)', () => {
		expect(nextStep(person({ statusName: 'Interested', status: 'IN' }), ctx)).toBe('Interested');
		expect(nextStep(person({ statusName: '', follow_up_on: '2026-12-14' }), ctx)).toBe('');
	});
});

describe('the last note', () => {
	it('reads the server\'s text, or a bare string', () => {
		expect(lastNote({ text: 'Asked for the deck', by: 'Asha' })).toBe('Asked for the deck');
		expect(lastNote('Sent the deck')).toBe('Sent the deck');
	});
	it('is empty when there is none', () => {
		expect(lastNote(null)).toBe('');
		expect(lastNote(undefined)).toBe('');
	});
	it('is one line', () => {
		expect(lastNote({ text: 'a\nb' })).toBe('a b');
	});
});

describe('review focus 5: Back on the lead page from a new tab or a notification', () => {
	it('the page names Leads as its parent, so a direct open goes to /sales/people', async () => {
		const { readFileSync } = await import('node:fs');
		const { fileURLToPath } = await import('node:url');
		const { backLink } = await import('$lib/ui/back');
		const page = readFileSync(fileURLToPath(new URL('../../../routes/(app)/sales/people/[id]/+page.svelte', import.meta.url)), 'utf8');
		// Leads (the glossary's name, review 2.1), outside the calling layout. Opened from Today
		// (?queue=today) the queue bar replaces the crumb and its own back link goes to Today.
		expect(page).toContain("<BackLink parent={{ label: 'Leads', href: '/sales/people' }} />");
		expect(page).toMatch(/\{#if queued\}[\s\S]*<QueueBar[\s\S]*\{:else\}[\s\S]*<BackLink/);
		const bar = readFileSync(fileURLToPath(new URL('../day/QueueBar.svelte', import.meta.url)), 'utf8');
		expect(bar).toMatch(/<a class="back" href=\{backHref\}[^>]*>.*Today<\/a>/);
		const origin = 'https://portal.example';
		const parent = { label: 'Leads', href: '/sales/people' };
		const here = `${origin}/sales/people/p1`;
		// A new tab or an email link: nothing before it.
		expect(backLink({ parent, previous: null, current: here, origin })).toEqual({ href: '/sales/people', label: 'Back to Leads', viaHistory: false });
		// A notification link (/n/<id>) or an outside page is not a place to go back to.
		expect(backLink({ parent, previous: `${origin}/n/abc`, current: here, origin }).href).toBe('/sales/people');
		expect(backLink({ parent, previous: 'https://elsewhere.example/x', current: here, origin }).href).toBe('/sales/people');
	});
});

describe('the summary\'s next step', () => {
	it('never repeats the status chip', () => {
		expect(summaryNext('No response', 'No response')).toBe('None set');
		expect(summaryNext('', 'No response')).toBe('None set');
	});
	it('keeps a real next step', () => {
		expect(summaryNext('Call back today at 15:00', 'Call back')).toBe('Call back today at 15:00');
	});
});

describe("the lead page's place and market", () => {
	it('is the city and the country the location ends with', () => {
		expect(placeText('Lahore, Punjab, Pakistan')).toBe('Lahore, Pakistan');
		expect(placeText('San Francisco, California, United States')).toBe('San Francisco, United States');
	});
	it('is the location as written when it is short', () => {
		expect(placeText('Mumbai, India')).toBe('Mumbai, India');
		expect(placeText(' London ')).toBe('London');
		expect(placeText('Pune,, India')).toBe('Pune, India');
	});
	it('is empty without a location', () => {
		expect(placeText(null)).toBe('');
		expect(placeText(' , ')).toBe('');
	});
	it('names the market as a market, apart from the place', () => {
		expect(marketTag('india')).toBe('India market');
		expect(marketTag('international')).toBe('International market');
		// The viewer's only market says nothing; another one, or one of several, is named.
		expect(marketTag('india', ['india'])).toBe('');
		expect(marketTag('international', ['india'])).toBe('International market');
		expect(marketTag('india', ['india', 'international'])).toBe('India market');
		expect(marketTag('india', [])).toBe('India market');
		expect(marketTag(null)).toBe('');
	});
});

describe('the reply banner (audit 23 Dec)', () => {
	const now = Date.parse('2026-12-23T10:00:00Z');
	it('says how and when the lead replied, with its first words', () => {
		expect(replyBanner({ replied_on: 'whatsapp', replied_at: '2026-12-23T08:00:00Z', reply_preview: 'Call me  after lunch' }, now)).toEqual({
			text: 'Replied on WhatsApp 2 hours ago',
			preview: 'Call me after lunch'
		});
		expect(replyBanner({ replied_on: 'email', replied_at: '2026-12-23T09:59:30Z' }, now)?.text).toBe('Replied by email just now');
		expect(replyBanner({ replied_on: 'email', replied_at: '2026-12-21T09:00:00Z' }, now)?.text).toBe('Replied by email 2 days ago');
	});
	it('is not shown when no reply waits', () => {
		expect(replyBanner({}, now)).toBeNull();
		expect(replyBanner({ replied_on: null, replied_at: null }, now)).toBeNull();
	});
});
