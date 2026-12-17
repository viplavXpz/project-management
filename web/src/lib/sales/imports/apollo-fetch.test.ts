import { describe, expect, it } from 'vitest';
import { costSentence, fetchRefusal, moreLine, numberWaitLine, progressLine, resultLine, skippedLine, stopLine } from './apollo-fetch';

describe('the Apollo fetch words', () => {
	it('prices a press in the words of the design', () => {
		expect(costSentence({ need_email: 12, need_phone: 30, email_credits: 12, phone_credits: 240 })).toBe(
			'12 leads have no email, 30 have no number. Up to 12 email credits and 240 phone credits (Apollo charges only for what it finds).'
		);
		expect(costSentence({ need_email: 1, need_phone: 0, email_credits: 1, phone_credits: 0 })).toBe(
			'1 lead has no email, 0 have no number. Up to 1 email credit and 0 phone credits (Apollo charges only for what it finds).'
		);
		expect(costSentence({ need_email: 1200, need_phone: 0, email_credits: 1200, phone_credits: 0 })).toContain('1,200 leads');
	});

	it('shows progress as "30 of 42"', () => {
		expect(progressLine({ state: 'running', done: 30, total: 42 })).toBe('Finding numbers and emails… 30 of 42');
	});

	it('says why a fetch stopped', () => {
		expect(stopLine('out_of_credits')).toBe('Apollo is out of credits.');
		expect(stopLine('key_refused')).toBe('Check the Apollo key.');
		expect(stopLine('not_set_up')).toBe('Apollo is not set up.');
		expect(stopLine(null)).toBe('The search stopped.');
	});

	it('sums up a finished fetch', () => {
		expect(
			resultLine({ want_phone: true, emails_found: 3, numbers_found: 2, numbers_waiting: 5, numbers_none: 1 })
		).toBe('3 emails found. 2 numbers found, 5 on their way, 1 not found.');
		expect(resultLine({ want_phone: false, emails_found: 1, numbers_found: 0, numbers_waiting: 0, numbers_none: 0 })).toBe(
			'1 email found.'
		);
	});

	it('turns refusals into sentences', () => {
		expect(fetchRefusal('apollo_not_set_up')).toBe('Apollo is not set up.');
		expect(fetchRefusal('too_many')).toBe('That is more than 500 leads. Select fewer and try again.');
		expect(fetchRefusal('nothing_to_find')).toBe('These leads already have an email and a number, or are waiting for one.');
		expect(fetchRefusal('whatever')).toBe('Something went wrong. Try again.');
		// A copy Apollo cannot reach (review I-3): numbers would be paid for and never arrive.
		expect(fetchRefusal('apollo_webhook_unreachable')).toBe(
			'Numbers can only be found on the live portal: Apollo sends them to its public address. Emails only works here.'
		);
	});

	it('says what the lead is waiting for', () => {
		expect(numberWaitLine('waiting')).toBe('Number on its way from Apollo');
		expect(numberWaitLine('none')).toBe('Apollo found no number');
		expect(numberWaitLine(null)).toBe('');
	});

	it('says who is left out and what is left for later', () => {
		expect(skippedLine(0)).toBe('');
		expect(skippedLine(1)).toBe('1 lead is left out: it came from a file, is marked do not contact, or needs its Apollo list imported again.');
		expect(skippedLine(3)).toBe(
			'3 leads are left out: they came from a file, are marked do not contact, or need their Apollo list imported again.'
		);
		expect(moreLine(0)).toBe('');
		expect(moreLine(242)).toBe('The first 500 are taken now. Press again for the other 242.');
	});
});
