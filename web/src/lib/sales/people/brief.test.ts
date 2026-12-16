import { describe, expect, it } from 'vitest';
import {
	callResultWord,
	cameFrom,
	clientLine,
	contactRules,
	groupNumber,
	industryText,
	lastCallLine,
	linkedinText,
	localTimeLine,
	sentLine,
	siteText,
	webHref,
	withUsLine
} from './brief';

const now = new Date('2026-12-16T08:32:00Z'); // 14:02 in India

describe('the call brief: numbers and times', () => {
	it('groups an Indian, a North American and a UK number; leaves others as stored', () => {
		expect(groupNumber('+919820144718')).toBe('+91 98201 44718');
		expect(groupNumber('+14155550134')).toBe('+1 415 555 0134');
		expect(groupNumber('+447911123456')).toBe('+44 7911 123456');
		expect(groupNumber('+971501234567')).toBe('+971501234567');
		expect(groupNumber(null)).toBe('');
	});

	it('says how the last call went and when, with the talk time when answered', () => {
		expect(lastCallLine({ at: '2026-12-15T12:10:00Z', connected: false, result: 'no_answer', talk_s: null, direction: 'out', outcome: null }, 'Asia/Kolkata', now)).toEqual({
			result: 'No answer',
			when: 'yesterday 17:40'
		});
		expect(lastCallLine({ at: '2026-12-14T10:50:00Z', connected: true, result: 'answered', talk_s: 360, direction: 'out', outcome: 'Call back' }, 'Asia/Kolkata', now)).toEqual({
			result: 'Answered',
			when: 'Mon 14 Dec, 16:20, 6 min'
		});
		expect(lastCallLine(null, 'Asia/Kolkata', now)).toBeNull();
	});

	it('words a missed incoming call and a busy line', () => {
		expect(callResultWord({ connected: null, result: 'missed', direction: 'in' })).toBe('Missed call');
		expect(callResultWord({ connected: false, result: 'busy', direction: 'out' })).toBe('Busy');
		expect(callResultWord({ connected: false, result: null, direction: null })).toBe('No answer');
	});

	it('says their time and how far it is from the rep', () => {
		expect(localTimeLine('Asia/Kolkata', 'Asia/Kolkata', now)).toBe('14:02 · same as you');
		expect(localTimeLine('Europe/London', 'Asia/Kolkata', now)).toBe('08:32 · 5 h 30 min behind you');
		expect(localTimeLine('Asia/Dubai', 'Asia/Kolkata', now)).toBe('12:32 · 1 h 30 min behind you');
		expect(localTimeLine('Asia/Tokyo', 'Asia/Kolkata', now)).toBe('17:32 · 3 h 30 min ahead of you');
		expect(localTimeLine(null, 'Asia/Kolkata', now)).toBe('');
	});
});

describe('the call brief: where the lead came from and what was sent', () => {
	it('names the source, the list and the day added', () => {
		expect(cameFrom({ data_source: 'Apollo', list_name: 'Pune appliance brands', lead_date: '2026-12-11' }, 'Asia/Kolkata', '2026-12-16')).toBe(
			'Apollo · list “Pune appliance brands” · added Fri 11 Dec'
		);
		expect(cameFrom({ data_source: null, list_name: null, added_at: '2026-12-08T05:00:00Z' }, 'Asia/Kolkata', '2026-12-16')).toMatch(/^added Tue 8 Dec/);
		expect(cameFrom({}, 'Asia/Kolkata')).toBe('');
	});

	it('lists the sends newest first in a few words', () => {
		const line = sentLine(
			[
				{ at: '2026-12-15T05:35:00Z', channel: 'whatsapp', what: 'kitchenly_reel', brochure: false },
				{ at: '2026-12-14T11:01:00Z', channel: 'email', what: 'Brochure (Studio reel)', brochure: true },
				{ at: '2026-12-13T11:01:00Z', channel: 'email', what: '“CGI films”', brochure: false }
			],
			'Asia/Kolkata',
			now
		);
		expect(line).toBe('kitchenly_reel on WhatsApp Tue 15 Dec · Brochure (Studio reel) by email Mon 14 Dec · Email “CGI films” Sun 13 Dec');
		expect(sentLine([], 'Asia/Kolkata', now)).toBe('');
	});

	it('says which ways to reach the lead are allowed, and why not', () => {
		const base = { do_not_contact: false, whatsapp_opt_out: false, email_opt_out: false, email_bounced: false, email: 'a@b.example' };
		expect(contactRules(base).map((r) => r.ok)).toEqual([true, true, true]);
		expect(contactRules({ ...base, whatsapp_opt_out: true })[1]).toEqual({ label: 'WhatsApp', ok: false, why: 'asked for no WhatsApp' });
		expect(contactRules({ ...base, email: null })[2].why).toBe('no address');
		expect(contactRules({ ...base, do_not_contact: true }).every((r) => !r.ok)).toBe(true);
	});
});

describe('the call brief: the company', () => {
	const co = {
		client_since: '2026-03-04T06:00:00Z',
		segment: null,
		sub_segment: null,
		industry: 'Household appliances',
		projects: [
			{ name: 'Mixer range launch film', state: 'delivered', delivery_on: '2026-04-20' },
			{ name: 'Chimney turntable', state: 'in_production', delivery_on: null }
		],
		project_count: 3
	};

	it('is a client since a month, or a prospect', () => {
		expect(clientLine(co, 'Asia/Kolkata')).toBe('Client since Mar 2026');
		expect(clientLine({ client_since: null }, 'Asia/Kolkata')).toBe('Prospect');
	});

	it('takes the typed industry first, then Apollo’s', () => {
		expect(industryText(co)).toBe('Household appliances');
		expect(industryText({ ...co, segment: 'Consumer appliances', sub_segment: 'Kitchen' })).toBe('Consumer appliances · Kitchen');
	});

	it('says what the studio made for them', () => {
		expect(withUsLine(co)).toBe('Mixer range launch film · delivered Apr 2026 · Chimney turntable · in production · 1 more');
		expect(withUsLine({ projects: [], project_count: 0 })).toBe('');
	});

	it('links only to web addresses and shows them short', () => {
		expect(webHref('brightleaf.in')).toBe('https://brightleaf.in/');
		expect(webHref('javascript:alert(1)')).toBeNull();
		expect(webHref('')).toBeNull();
		expect(siteText('https://www.brightleaf.in/')).toBe('brightleaf.in');
		expect(linkedinText('http://www.linkedin.com/in/priyanair-brand')).toBe('in/priyanair-brand');
		expect(linkedinText('https://linkedin.com/company/brightleaf/')).toBe('company/brightleaf');
	});
});
