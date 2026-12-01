import { describe, expect, it } from 'vitest';
import { RECENT_HISTORY, latestSeenLine, nextFromUsLine, withdrawnFinalLine } from './standing';
import type { ClientProgress } from '$lib/home/types';

const TODAY = '2026-12-01';

type Next = NonNullable<ClientProgress['next_from_us']>;
type Seen = NonNullable<ClientProgress['latest_seen']>;
type Final = ClientProgress['withdrawn_finals'][number];

const next = (extra: Partial<Next> = {}): Next => ({
	milestone_name: 'Layout review',
	kind: 'review',
	agreed: false,
	due_on: '2026-12-12',
	...extra
});

const seen = (extra: Partial<Seen> = {}): Seen => ({
	version_id: 'v2',
	client_number: 2,
	milestone_name: 'Hero film',
	shared_on: '2026-12-01',
	state: 'with_client',
	...extra
});

describe('nextFromUsLine', () => {
	it('names the milestone and its weekday date', () => {
		expect(nextFromUsLine(next(), TODAY)).toBe('Next from us: Layout review · Sat 12 Dec');
	});
	it('marks an agreed date with a diamond', () => {
		expect(nextFromUsLine(next({ agreed: true }), TODAY)).toBe('Next from us: Layout review · ◆ Sat 12 Dec');
	});
	it('says the date is to be agreed when none is visible', () => {
		expect(nextFromUsLine(next({ due_on: undefined }), TODAY)).toBe(
			'Next from us: Layout review · date to be agreed'
		);
	});
	it('adds the year when the date is not this year', () => {
		expect(nextFromUsLine(next({ due_on: '2027-01-08' }), TODAY)).toBe('Next from us: Layout review · Fri 8 Jan 2027');
	});
});

describe('latestSeenLine', () => {
	it('waiting on the client', () => {
		expect(latestSeenLine(seen(), TODAY)).toBe('Latest seen: Version 2 of Hero film, shared 1 Dec · waiting on you');
	});
	it('with the studio', () => {
		expect(latestSeenLine(seen({ state: 'with_studio' }), TODAY)).toBe(
			'Latest seen: Version 2 of Hero film, shared 1 Dec · with the studio'
		);
	});
	it('an extra round the studio has not accepted yet', () => {
		expect(latestSeenLine(seen({ state: 'extra_pending' }), TODAY)).toBe(
			'Latest seen: Version 2 of Hero film, shared 1 Dec · waiting for the studio to accept your extra round'
		);
	});
	it('approved', () => {
		expect(latestSeenLine(seen({ state: 'approved', approved_on: '2026-12-04' }), TODAY)).toBe(
			'Latest seen: Version 2 of Hero film, shared 1 Dec · approved 4 Dec'
		);
	});
	it('approved by the studio on the client’s behalf, with how and the agreed day', () => {
		const line = latestSeenLine(
			seen({ state: 'approved', approved_on: '2026-12-04', on_behalf: { via: 'call', agreed_on: '2026-12-04' } }),
			TODAY
		);
		expect(line).toBe(
			'Latest seen: Version 2 of Hero film, shared 1 Dec · approved by the studio on your behalf · agreed on a call, 4 Dec'
		);
		expect(line).not.toMatch(/proxy|override/i);
	});
	it('years follow the day rule of dayText', () => {
		expect(latestSeenLine(seen({ shared_on: '2025-12-30' }), TODAY)).toContain('shared 30 Dec 2025');
	});
	it('a version without a client number names the milestone only', () => {
		expect(latestSeenLine(seen({ client_number: undefined }), TODAY)).toBe(
			'Latest seen: the latest version of Hero film, shared 1 Dec · waiting on you'
		);
	});
});

describe('withdrawnFinalLine', () => {
	const f = (extra: Partial<Final> = {}): Final => ({
		client_number: 1,
		label: 'Hero cut',
		withdrawn_on: '2026-12-03',
		reason: 'The colour grade was wrong.',
		...extra
	});
	it('says the studio took it back, when and why', () => {
		expect(withdrawnFinalLine(f(), TODAY)).toBe(
			'Final 1: Hero cut, taken back by the studio on 3 Dec: “The colour grade was wrong.”'
		);
	});
	it('works without a label', () => {
		expect(withdrawnFinalLine(f({ label: undefined }), TODAY)).toBe(
			'Final 1, taken back by the studio on 3 Dec: “The colour grade was wrong.”'
		);
	});
});

describe('wording', () => {
	it('never tells the client they are late', () => {
		const all = [
			nextFromUsLine(next(), TODAY),
			latestSeenLine(seen(), TODAY),
			withdrawnFinalLine({ client_number: 1, withdrawn_on: TODAY, reason: 'x' }, TODAY)
		].join(' ');
		expect(all).not.toMatch(/overdue|\blate\b/i);
	});
	it('recent history is five', () => {
		expect(RECENT_HISTORY).toBe(5);
	});
});

describe('nextFromUsLine for a date that has passed (P-5)', () => {
	it('says it was planned, never late', () => {
		expect(nextFromUsLine(next({ due_on: '2026-11-28', agreed: true }), TODAY)).toBe(
			'Next from us: Layout review · was planned for Sat 28 Nov'
		);
	});
	it('today is not past', () => {
		expect(nextFromUsLine(next({ due_on: TODAY }), TODAY)).toContain('Tue 1 Dec');
	});
});
