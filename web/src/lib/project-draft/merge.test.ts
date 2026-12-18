import { describe, expect, it } from 'vitest';
import type { ProjectDraft } from './draft';
import { mergeDrafts, same, storable } from './merge';

const base: ProjectDraft = { name: 'Spring film', delivery_date: '2027-02-26', assignments: [{ row: 0, people: ['asha'] }], client_people: [{ name: 'Riya', contact: 'riya@kestrel.example' }] };

describe('two writers of one draft', () => {
	it('keeps both sides’ changes when they are to different parts', () => {
		const mine = { ...base, name: 'Spring launch film', client_people: [...base.client_people!, { name: 'Dev', contact: '+919876543210' }] };
		const theirs = { ...base, delivery_date: '2027-03-05', round_limit: 2 };
		expect(mergeDrafts(base, mine, theirs)).toEqual({
			draft: { ...base, name: 'Spring launch film', delivery_date: '2027-03-05', round_limit: 2, client_people: mine.client_people },
			kept: []
		});
	});

	it('keeps what is on the screen where both changed the same part, and names it', () => {
		const m = mergeDrafts(base, { ...base, name: 'Mine' }, { ...base, name: 'Theirs', round_limit: 2 });
		expect(m.draft).toMatchObject({ name: 'Mine', round_limit: 2 });
		expect(m.kept).toEqual(['name']);
		// The same change on both sides is no clash.
		expect(mergeDrafts(base, { ...base, name: 'One' }, { ...base, name: 'One' }).kept).toEqual([]);
	});

	it('a part emptied on one side is emptied', () => {
		const from = { ...base, brief_note: 'A jar turning' };
		expect(mergeDrafts(from, from, base).draft.brief_note).toBeUndefined();
		expect(mergeDrafts(from, { ...from, brief_note: undefined }, from).draft.brief_note).toBeUndefined();
	});

	it('puts people at the client from both sides together', () => {
		const add = (name: string) => ({ ...base, client_people: [...base.client_people!, { name, contact: `${name}@x.example` }] });
		expect(mergeDrafts(base, add('dev'), add('mira')).draft.client_people?.map((p) => p.name)).toEqual(['Riya', 'dev', 'mira']);
		// One they removed, and one I corrected.
		const mine = { ...base, client_people: [{ name: 'Riya', contact: 'riya.shah@kestrel.example' }] };
		expect(mergeDrafts(base, mine, { ...base, client_people: [] }).draft.client_people).toEqual(mine.client_people);
		expect(mergeDrafts(base, add('dev'), { ...base, client_people: [] }).draft.client_people?.map((p) => p.name)).toEqual(['dev']);
	});

	it('puts rows together when the milestones are the same', () => {
		const rows = [
			{ name: 'Modelling', kind: 'internal' as const },
			{ name: 'Lighting', kind: 'internal' as const },
			{ name: 'Final delivery', kind: 'delivery' as const }
		];
		// I set Modelling's dates on the template's plan; they put Neha on Lighting.
		const mine: ProjectDraft = { ...base, template_id: 't1', milestones: rows.map((r, i) => (i === 0 ? { ...r, start: '2027-01-04', end: '2027-01-08' } : r)) };
		const theirs: ProjectDraft = { ...base, assignments: [...base.assignments!, { row: 1, people: ['neha'] }] };
		const m = mergeDrafts(base, mine, theirs);
		expect(m.kept).toEqual([]);
		expect(m.draft.milestones?.[0]).toMatchObject({ start: '2027-01-04', end: '2027-01-08' });
		expect(m.draft.assignments).toEqual([
			{ row: 0, people: ['asha'] },
			{ row: 1, people: ['neha'] }
		]);
		// Other milestones on each side: mine stay, and it is said.
		const other = mergeDrafts(base, { ...mine, milestones: rows.slice(1) }, { ...theirs, template_id: 't1', milestones: rows.slice(0, 2) });
		expect(other.draft.milestones).toEqual(rows.slice(1));
		expect(other.kept).toEqual(['milestones']);
	});

	it('no template is a choice, and nothing else empty is a difference', () => {
		expect(same({ template_id: null }, {})).toBe(false);
		expect(same({ name: ' A ', round_limit: null, client_people: [] }, { name: 'A' })).toBe(true);
		expect(storable({ name: 'A', helper_draft_id: 'd1', client_people: [{ name: '', contact: '' }] })).toEqual({ name: 'A', client_people: [] });
	});
});
