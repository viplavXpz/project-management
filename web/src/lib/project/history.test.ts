import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import type { Channel, HistoryEntryClient, HistoryEntryStudio } from './types';
import { CHANNELS, dayText, historyLine, viaPhrase } from './history';

const asha = { user_id: 'u-asha', name: 'Asha Rao' };
const lena = { user_id: 'u-lena', name: 'Lena Ortiz' };

function client(extra: Partial<HistoryEntryClient>): HistoryEntryClient {
	return {
		id: 'h1',
		kind: 'plan_confirmed',
		at: '2026-12-02T10:00:00Z',
		happened_on: '2026-12-02',
		by: { side: 'client', name: 'Asha Rao' },
		facts: { version: 1 },
		...extra
	};
}

function studio(extra: Partial<HistoryEntryStudio>): HistoryEntryStudio {
	return {
		id: 'h1',
		kind: 'plan_confirmed',
		at: '2026-12-02T10:00:00Z',
		happened_on: '2026-12-02',
		actor_side: 'client',
		by: asha,
		facts: { version: 1 },
		...extra
	};
}

const call = { via: 'call' as const, agreed_on: '2026-11-30', note: 'Asha agreed the dates on the Monday call.' };

const TODAY = '2026-12-05';
const line = (e: HistoryEntryClient | HistoryEntryStudio, who: 'client' | 'studio') => historyLine(e, who, TODAY);

describe('history_lines_per_audience', () => {
	it('names the client who confirmed, as "the plan" (never a version, D34) and no repeated day', () => {
		expect(line(client({}), 'client')).toEqual({ text: 'Plan confirmed by Asha Rao' });
	});

	it('says the studio confirmed on the client’s behalf, how, with the note', () => {
		// Recorded the day it was agreed: nothing about when it was recorded.
		const entry = client({
			by: { side: 'studio' },
			at: '2026-11-30T10:00:00Z',
			happened_on: '2026-11-30',
			on_behalf: call
		});
		expect(line(entry, 'client')).toEqual({
			text: 'Plan confirmed on a call. Added by the studio',
			detail: '“Asha agreed the dates on the Monday call.”'
		});
	});

	it('says "recorded <day>" when the record was made on another day than the agreed one (P-4)', () => {
		const backdated = client({ by: { side: 'studio' }, at: '2026-12-02T10:00:00Z', happened_on: '2026-11-30', on_behalf: call });
		expect(line(backdated, 'client').text).toBe(
			'Plan confirmed on a call. Added by the studio, 2 Dec'
		);
		// IST: 21:00 UTC on the 30th is already the 1st in India.
		const late = client({ by: { side: 'studio' }, at: '2026-11-30T21:00:00Z', happened_on: '2026-11-30', on_behalf: call });
		expect(line(late, 'client').text).toContain('Added by the studio, 1 Dec');
		const sameIstDay = client({ by: { side: 'studio' }, at: '2026-11-30T18:00:00Z', happened_on: '2026-11-30', on_behalf: call });
		expect(line(sameIstDay, 'client').text).toMatch(/Added by the studio$/);
		const studioSide = studio({
			actor_side: 'studio',
			by: lena,
			at: '2026-12-02T10:00:00Z',
			happened_on: '2026-11-30',
			facts: { version: 2 },
			on_behalf: { ...call, recorded_by: lena, recorded_at: '2026-12-02T10:00:00Z' }
		});
		expect(line(studioSide, 'studio').text).toBe(
			'Plan update confirmed for the client by Lena Ortiz · agreed on a call · recorded 2 Dec'
		);
	});

	it('adds the year to days that are not in the current year', () => {
		expect(dayText('2026-12-02', TODAY)).toBe('2 Dec');
		expect(dayText('2025-12-02', TODAY)).toBe('2 Dec 2025');
		expect(dayText('2027-01-09', TODAY)).toBe('9 Jan 2027');
		const move = client({
			kind: 'date_change_approved',
			facts: { change_kind: 'move', milestone_name: 'Storyboard', from: '2026-12-28', to: '2027-01-04' }
		});
		expect(line(move, 'client').text).toBe('New date for Storyboard agreed: 28 Dec to 4 Jan 2027, by Asha Rao');
	});

	it('words a recorded date move for the client, with the reason before the note (P-5)', () => {
		const entry = client({
			kind: 'date_change_approved',
			by: { side: 'studio' },
			at: '2026-12-01T09:00:00Z',
			happened_on: '2026-12-01',
			on_behalf: { via: 'email', agreed_on: '2026-12-01', note: 'By email.' },
			facts: { change_kind: 'move', milestone_name: 'Storyboard', from: '2026-12-10', to: '2026-12-14', reason: 'More time for review' }
		});
		expect(line(entry, 'client')).toEqual({
			text: 'New date for Storyboard agreed: 10 Dec to 14 Dec, by email. Added by the studio',
			detail: 'Reason: “More time for review”\nNote: “By email.”'
		});
		// A reason with no note (the client decided in the portal) still shows.
		const portal = client({
			kind: 'date_change_declined',
			facts: { change_kind: 'remove', milestone_name: 'Storyboard', from: '2026-12-10', reason: 'Cut for budget' }
		});
		expect(line(portal, 'client').detail).toBe('Reason: “Cut for budget”');
	});

	it('words declined requests and other kinds of change', () => {
		const declined = client({
			kind: 'date_change_declined',
			happened_on: '2026-12-01',
			facts: { change_kind: 'remove', milestone_name: 'Storyboard', from: '2026-12-10' }
		});
		expect(line(declined, 'client').text).toBe('Removing Storyboard from the plan declined, by Asha Rao');
		const internal = client({
			kind: 'date_change_approved',
			happened_on: '2026-12-01',
			facts: { change_kind: 'make_internal', milestone_name: 'Lighting', from: '2026-12-10' }
		});
		expect(line(internal, 'client').text).toBe('Making Lighting studio-only agreed, by Asha Rao');
	});

	it('words releases and withdrawals for the client, never naming studio people', () => {
		const released = client({
			kind: 'finals_released',
			by: { side: 'studio' },
			happened_on: '2026-12-03',
			facts: { client_number: 1 }
		});
		// UX review 11.5: the client's words, "Final files (set 1)", and "replaced" rather than "taken back".
		expect(line(released, 'client')).toEqual({ text: 'Final files (set 1) delivered' });
		const withdrawn = client({
			kind: 'finals_withdrawn',
			by: { side: 'studio' },
			happened_on: '2026-12-04',
			facts: { client_number: 1, reason: 'Wrong colour grade, corrected files follow.' }
		});
		expect(line(withdrawn, 'client')).toEqual({
			text: 'Final files (set 1) were replaced',
			detail: '“Wrong colour grade, corrected files follow.”'
		});
		const labelled = client({ kind: 'finals_released', by: { side: 'studio' }, facts: { client_number: 2, label: 'Hero shots' } });
		expect(line(labelled, 'client').text).toBe('Final files (set 2): Hero shots delivered');
	});

	it('names the recorder for the studio and tells client people from studio people (P-11)', () => {
		const entry = studio({
			actor_side: 'studio',
			by: lena,
			at: '2026-11-30T12:00:00Z',
			happened_on: '2026-11-30',
			facts: { version: 2 },
			on_behalf: { via: 'whatsapp', agreed_on: '2026-11-30', note: 'OK on WhatsApp.', recorded_by: lena, recorded_at: '2026-11-30T12:00:00Z' }
		});
		expect(line(entry, 'studio')).toEqual({
			text: 'Plan update confirmed for the client by Lena Ortiz · agreed on WhatsApp',
			detail: '“OK on WhatsApp.”'
		});
		expect(line(studio({ facts: { version: 2 } }), 'studio')).toEqual({
			text: 'Plan update confirmed by Asha Rao (client)'
		});
		const byStudio = studio({ kind: 'finals_released', actor_side: 'studio', by: lena, facts: { client_number: 1 } });
		expect(line(byStudio, 'studio').text).toBe('Final 1 delivered by Lena Ortiz');
	});

	it('words studio date changes, releases and withdrawals', () => {
		const move = studio({
			kind: 'date_change_approved',
			actor_side: 'studio',
			by: { user_id: 'u-lena', name: 'Studio' },
			at: '2026-12-01T09:00:00Z',
			happened_on: '2026-12-01',
			facts: { change_kind: 'move', milestone_name: 'Storyboard', from: '2026-12-10', to: '2026-12-14' },
			on_behalf: { ...call, agreed_on: '2026-12-01', recorded_by: { user_id: 'u-lena', name: 'Studio' }, recorded_at: '2026-12-01T09:00:00Z' }
		});
		expect(line(move, 'studio').text).toBe(
			'New date for Storyboard agreed: 10 Dec → 14 Dec · for the client by Studio · agreed on a call'
		);
		const released = studio({ kind: 'finals_released', actor_side: 'studio', by: lena, happened_on: '2026-12-03', facts: { client_number: 1 } });
		expect(line(released, 'studio')).toEqual({ text: 'Final 1 delivered by Lena Ortiz' });
		const withdrawn = studio({
			kind: 'finals_withdrawn',
			actor_side: 'studio',
			by: null,
			happened_on: '2026-12-04',
			facts: { client_number: 1, reason: 'Wrong grade.' }
		});
		expect(line(withdrawn, 'studio')).toEqual({ text: 'Final 1 taken back by Studio', detail: '“Wrong grade.”' });
	});

	it('never uses the words override or proxy', () => {
		const lines = [
			line(client({ by: { side: 'studio' }, on_behalf: call }), 'client').text,
			line(studio({ actor_side: 'studio', by: lena, on_behalf: { ...call, recorded_by: lena, recorded_at: '' } }), 'studio').text
		];
		for (const l of lines) expect(l).not.toMatch(/override|proxy/i);
	});
});

describe('via_phrases_match_domain', () => {
	it('matches every phrase of domain::on_behalf::via_phrase', () => {
		const rust = readFileSync(
			fileURLToPath(new URL('../../../../crates/domain/src/on_behalf.rs', import.meta.url)),
			'utf8'
		);
		const body = rust.slice(rust.indexOf('pub fn via_phrase'));
		const pairs = [...body.slice(0, body.indexOf('\n}')).matchAll(/Channel::(\w+) => "([^"]+)"/g)];
		expect(pairs.length).toBe(5);
		const fromRust = Object.fromEntries(pairs.map(([, variant, phrase]) => [variant.toLowerCase(), phrase]));
		expect(Object.keys(fromRust).sort()).toEqual([...CHANNELS].sort());
		for (const c of CHANNELS) expect(viaPhrase(c as Channel)).toBe(fromRust[c]);
	});
});

describe('history_lines_review_kinds', () => {
	const hero = { milestone_name: 'Hero film', version_client_number: 2 };
	const riya = { side: 'client' as const, name: 'Riya Shah' };

	it('words a client send, approvals and an extra round for the client', () => {
		expect(line(client({ kind: 'feedback_sent', by: riya, facts: { ...hero, round: 2, comments: 3 } }), 'client')).toEqual({
			text: 'Feedback sent on Version 2 of Hero film (round 2) by Riya Shah'
		});
		expect(line(client({ kind: 'feedback_sent', by: riya, facts: { ...hero, round: 1, comments: 2, added: true } }), 'client')).toEqual({
			text: '2 comments added to round 1 on Version 2 of Hero film by Riya Shah'
		});
		expect(line(client({ kind: 'items_approved', by: riya, facts: { ...hero, round: 2, items_approved: 1 } }), 'client')).toEqual({
			text: '1 item approved on Version 2 of Hero film by Riya Shah'
		});
		expect(line(client({ kind: 'version_approved', by: riya, facts: { ...hero, items_approved: 3 } }), 'client')).toEqual({
			text: 'Version 2 of Hero film approved by Riya Shah'
		});
		expect(line(client({ kind: 'extra_round_requested', by: riya, facts: { ...hero, round: 4 } }), 'client')).toEqual({
			text: 'Extra round asked for on Version 2 of Hero film (round 4) by Riya Shah'
		});
	});

	it('says a recorded approval was the studio on the client’s behalf, with the note', () => {
		const recorded = client({
			kind: 'version_approved',
			by: { side: 'studio' },
			at: '2026-12-04T10:00:00Z',
			happened_on: '2026-12-04',
			on_behalf: { via: 'call', agreed_on: '2026-12-04', note: 'Riya approved it on the call.' },
			facts: { ...hero, items_approved: 3 }
		});
		expect(line(recorded, 'client')).toEqual({
			text: 'Version 2 of Hero film approved on a call. Added by the studio',
			detail: '“Riya approved it on the call.”'
		});
		// The project's contact is the one studio name a client reads.
		const how = { how: 'recorded' as const, via: 'call' as const, agreed_on: '2026-12-04', note: '', added_by: 'Lena' };
		expect(line({ ...recorded, approved_how: how }, 'client').text).toMatch(/ on a call\. Added by Lena$/);
		const forStudio = studio({
			kind: 'version_approved',
			actor_side: 'studio',
			by: lena,
			at: '2026-12-04T10:00:00Z',
			happened_on: '2026-12-04',
			on_behalf: {
				via: 'call',
				agreed_on: '2026-12-04',
				note: 'Riya approved it on the call.',
				recorded_by: lena,
				recorded_at: '2026-12-04T10:00:00Z'
			},
			facts: { ...hero, items_approved: 3 }
		});
		expect(line(forStudio, 'studio').text).toBe('Version 2 of Hero film approved for the client by Lena Ortiz · agreed on a call');
	});

	it('words an answer of checks only, the client’s own or recorded with the note verbatim (gate C-2, P-2)', () => {
		expect(line(client({ kind: 'changes_checked', by: riya, facts: { ...hero, checked: 2 } }), 'client')).toEqual({
			text: '2 changes checked on Version 2 of Hero film by Riya Shah'
		});
		const recorded = client({
			kind: 'changes_checked',
			by: { side: 'studio' },
			at: '2026-12-04T10:00:00Z',
			happened_on: '2026-12-04',
			on_behalf: { via: 'call', agreed_on: '2026-12-04', note: 'Riya said the cap looks right now.' },
			facts: { ...hero, checked: 1 }
		});
		expect(line(recorded, 'client')).toEqual({
			text: '1 change checked on Version 2 of Hero film on a call. Added by the studio',
			detail: '“Riya said the cap looks right now.”'
		});
	});

	it('words the studio’s own review events for both audiences', () => {
		const declined = { kind: 'extra_round_decided' as const, facts: { ...hero, round: 4, decision: 'declined', reason: 'Out of scope.' } };
		expect(line(client({ ...declined, by: { side: 'studio' } }), 'client')).toEqual({
			text: 'Extra round 4 not accepted by the studio',
			detail: '“Out of scope.”'
		});
		expect(line(studio({ ...declined, actor_side: 'studio', by: lena }), 'studio')).toEqual({
			text: 'Extra round 4 not accepted by Lena Ortiz',
			detail: '“Out of scope.”'
		});
		const accepted = { kind: 'extra_round_decided' as const, facts: { ...hero, round: 4, decision: 'approved' } };
		expect(line(client({ ...accepted, by: { side: 'studio' } }), 'client').text).toBe('Extra round 4 accepted by the studio');
		const reopened = { kind: 'review_reopened' as const, facts: { milestone_name: 'Hero film', reason: 'One more pass.' } };
		expect(line(client({ ...reopened, by: { side: 'studio' } }), 'client')).toEqual({
			text: 'Review of Hero film reopened by the studio',
			detail: '“One more pass.”'
		});
		expect(line(studio({ ...reopened, actor_side: 'studio', by: lena }), 'studio').text).toBe(
			'Review of Hero film reopened by Lena Ortiz'
		);
	});

	it('every kind has a sentence for both audiences', () => {
		const kinds = ['feedback_sent', 'items_approved', 'version_approved', 'extra_round_requested', 'extra_round_decided', 'review_reopened'] as const;
		for (const kind of kinds) {
			expect(line(client({ kind, by: riya, facts: { ...hero, round: 1, decision: 'approved' } }), 'client').text).not.toBe('');
			expect(line(studio({ kind, facts: { ...hero, round: 1, decision: 'approved' } }), 'studio').text).not.toBe('');
		}
	});
});

describe('a project picked up again (0128)', () => {
	const resumed = { kind: 'project_resumed' as const, facts: { paused_on: '2026-12-01', days: 3, moved: true, moves: [] } };
	it('tells the client of their own dates only', () => {
		expect(line(client(resumed), 'client').text).toBe('Back on, dates kept');
		expect(line(studio({ ...resumed, actor_side: 'studio', by: lena }), 'studio').text).toBe('Back on, dates moved by 3 working days · by Lena Ortiz');
		const moves = [{ milestone_name: 'Look review', kind: 'review', from: '2026-12-04', to: '2026-12-09' }];
		const told = line(client({ ...resumed, facts: { ...resumed.facts, moves } as HistoryEntryClient['facts'] }), 'client');
		expect(told.text).toBe('Back on, dates moved by 3 working days');
		expect(told.detail).toContain('Look review: ');
	});
});
