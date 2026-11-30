import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import type { Channel, HistoryEntryClient, HistoryEntryStudio } from './types';
import { CHANNELS, historyLine, viaPhrase } from './history';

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

describe('history_lines_per_audience', () => {
	it('names the client who confirmed, with the day', () => {
		expect(historyLine(client({}), 'client')).toEqual({ text: 'Plan confirmed by Asha Rao · 2 Dec' });
	});

	it('says the studio confirmed on the client’s behalf, how and when, with the note', () => {
		const entry = client({ by: { side: 'studio' }, happened_on: '2026-11-30', on_behalf: call });
		expect(historyLine(entry, 'client')).toEqual({
			text: 'Plan confirmed by the studio on your behalf · agreed on a call, 30 Nov',
			detail: '“Asha agreed the dates on the Monday call.”'
		});
	});

	it('words a recorded date move for the client', () => {
		const entry = client({
			kind: 'date_change_approved',
			by: { side: 'studio' },
			happened_on: '2026-12-01',
			on_behalf: { via: 'email', agreed_on: '2026-12-01', note: 'By email.' },
			facts: { change_kind: 'move', milestone_name: 'Storyboard', from: '2026-12-10', to: '2026-12-14' }
		});
		expect(historyLine(entry, 'client')).toEqual({
			text: 'New date for Storyboard agreed: 10 Dec → 14 Dec · by the studio on your behalf · agreed by email, 1 Dec',
			detail: '“By email.”'
		});
	});

	it('words declined requests and other kinds of change', () => {
		const declined = client({
			kind: 'date_change_declined',
			happened_on: '2026-12-01',
			facts: { change_kind: 'remove', milestone_name: 'Storyboard', from: '2026-12-10' }
		});
		expect(historyLine(declined, 'client').text).toBe('Removing Storyboard from the plan declined · by Asha Rao · 1 Dec');
		const internal = client({
			kind: 'date_change_approved',
			happened_on: '2026-12-01',
			facts: { change_kind: 'make_internal', milestone_name: 'Lighting', from: '2026-12-10' }
		});
		expect(historyLine(internal, 'client').text).toBe('Making Lighting studio-only agreed · by Asha Rao · 1 Dec');
	});

	it('words releases and withdrawals for the client, never naming studio people', () => {
		const released = client({
			kind: 'finals_released',
			by: { side: 'studio' },
			happened_on: '2026-12-03',
			facts: { client_number: 1 }
		});
		expect(historyLine(released, 'client')).toEqual({ text: 'Final files released · Final 1 · 3 Dec' });
		const withdrawn = client({
			kind: 'finals_withdrawn',
			by: { side: 'studio' },
			happened_on: '2026-12-04',
			facts: { client_number: 1, reason: 'Wrong colour grade, corrected files follow.' }
		});
		expect(historyLine(withdrawn, 'client')).toEqual({
			text: 'Final 1 taken back by the studio · 4 Dec',
			detail: '“Wrong colour grade, corrected files follow.”'
		});
		const labelled = client({ kind: 'finals_released', by: { side: 'studio' }, facts: { client_number: 2, label: 'Hero shots' } });
		expect(historyLine(labelled, 'client').text).toBe('Final files released · Final 2: Hero shots · 2 Dec');
	});

	it('names the recorder for the studio and says it was for the client', () => {
		const entry = studio({
			actor_side: 'studio',
			by: lena,
			happened_on: '2026-11-30',
			facts: { version: 2 },
			on_behalf: { via: 'whatsapp', agreed_on: '2026-11-30', note: 'OK on WhatsApp.', recorded_by: lena, recorded_at: '2026-11-30T12:00:00Z' }
		});
		expect(historyLine(entry, 'studio')).toEqual({
			text: 'Plan v2 confirmed for the client by Lena Ortiz · agreed on WhatsApp, 30 Nov',
			detail: '“OK on WhatsApp.”'
		});
		expect(historyLine(studio({ facts: { version: 2 } }), 'studio')).toEqual({
			text: 'Plan v2 confirmed by Asha Rao · 2 Dec'
		});
	});

	it('words studio date changes, releases and withdrawals', () => {
		const move = studio({
			kind: 'date_change_approved',
			actor_side: 'studio',
			by: { user_id: 'u-lena', name: 'Studio' },
			happened_on: '2026-12-01',
			facts: { change_kind: 'move', milestone_name: 'Storyboard', from: '2026-12-10', to: '2026-12-14' },
			on_behalf: { ...call, agreed_on: '2026-12-01', recorded_by: { user_id: 'u-lena', name: 'Studio' }, recorded_at: '2026-12-01T09:00:00Z' }
		});
		expect(historyLine(move, 'studio').text).toBe(
			'New date for Storyboard agreed: 10 Dec → 14 Dec · for the client by Studio · agreed on a call, 1 Dec'
		);
		const released = studio({ kind: 'finals_released', actor_side: 'studio', by: lena, happened_on: '2026-12-03', facts: { client_number: 1 } });
		expect(historyLine(released, 'studio')).toEqual({ text: 'Final 1 released by Lena Ortiz · 3 Dec' });
		const withdrawn = studio({
			kind: 'finals_withdrawn',
			actor_side: 'studio',
			by: null,
			happened_on: '2026-12-04',
			facts: { client_number: 1, reason: 'Wrong grade.' }
		});
		expect(historyLine(withdrawn, 'studio')).toEqual({ text: 'Final 1 withdrawn by Studio · 4 Dec', detail: '“Wrong grade.”' });
	});

	it('never uses the words override or proxy', () => {
		const lines = [
			historyLine(client({ by: { side: 'studio' }, on_behalf: call }), 'client').text,
			historyLine(studio({ actor_side: 'studio', by: lena, on_behalf: { ...call, recorded_by: lena, recorded_at: '' } }), 'studio').text
		];
		for (const line of lines) expect(line).not.toMatch(/override|proxy/i);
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
