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
			{ name: 'Modelling', kind: 'internal' as const, length_days: 8 },
			{ name: 'Lighting', kind: 'internal' as const, length_days: 5 },
			{ name: 'Final delivery', kind: 'delivery' as const, length_days: 1 }
		];
		// I set Modelling's dates on the template's plan; they put Neha on Lighting.
		const mine: ProjectDraft = { ...base, template_id: 't1', milestones: rows.map((r, i) => (i === 0 ? { ...r, start: '2027-01-04', end: '2027-01-08' } : r)) };
		const theirs: ProjectDraft = { ...base, assignments: [...base.assignments!, { row: 1, people: ['neha'] }] };
		const m = mergeDrafts(base, mine, theirs, () => ({ id: 't1', rows }));
		expect(m.kept).toEqual([]);
		expect(m.draft.milestones).toEqual([
			{ ...rows[0], start: '2027-01-04', end: '2027-01-08', people: ['asha'] },
			{ ...rows[1], people: ['neha'] },
			rows[2]
		]);
		// Other milestones on each side: mine stay, and it is said.
		const other = mergeDrafts(base, { ...mine, milestones: rows.slice(1) }, { ...theirs, template_id: 't1', milestones: rows.slice(0, 2) }, () => ({ id: 't1', rows }));
		expect(other.draft.milestones).toEqual(rows.slice(1));
		expect(other.kept).toEqual(['milestones']);
	});

	it('never puts anyone on another milestone when one side changed the plan', () => {
		// Both open the template's plan. They add Retopo after Modelling; here Neha goes on Lighting.
		const template = [
			{ name: 'Modelling', kind: 'internal' as const },
			{ name: 'Lighting', kind: 'internal' as const },
			{ name: 'Final delivery', kind: 'delivery' as const }
		];
		const from: ProjectDraft = { name: 'A' };
		const picked: ProjectDraft = { name: 'A', assignments: [{ row: 1, people: ['neha'] }] };
		const changed: ProjectDraft = { name: 'A', template_id: 't1', milestones: [template[0], { name: 'Retopo', kind: 'internal' }, template[1], template[2]] };
		const who = (d: ProjectDraft) => d.milestones?.map((m) => `${m.name}:${(m.people ?? []).join()}`);
		const want = ['Modelling:', 'Retopo:', 'Lighting:neha', 'Final delivery:'];
		const here = mergeDrafts(from, picked, changed, () => ({ id: 't1', rows: template }));
		expect(who(here.draft)).toEqual(want);
		expect(here.kept).toEqual([]);
		const there = mergeDrafts(from, changed, picked, () => ({ id: 't1', rows: template }));
		expect(who(there.draft)).toEqual(want);
		expect(there.kept).toEqual([]);
		// Not knowing the template's milestones, nothing is guessed: what is here stays, and it is said.
		const unknown = mergeDrafts(from, picked, changed);
		expect(unknown.draft).toEqual(picked);
		expect(unknown.kept).toEqual(['milestones']);
		// Someone put on a milestone the other side took out.
		const without: ProjectDraft = { name: 'A', template_id: 't1', milestones: [template[0], template[2]] };
		expect(mergeDrafts(from, picked, without, () => ({ id: 't1', rows: template }))).toEqual({ draft: picked, kept: ['milestones'] });
		expect(mergeDrafts(from, without, picked, () => ({ id: 't1', rows: template })).kept).toEqual(['milestones']);
		// Moved there, someone else put on here.
		const moved: ProjectDraft = { name: 'A', template_id: 't1', milestones: [template[1], { ...template[0], people: ['asha'] }, template[2]] };
		expect(who(mergeDrafts(from, picked, moved, () => ({ id: 't1', rows: template })).draft)).toEqual(['Lighting:neha', 'Modelling:asha', 'Final delivery:']);
	});

	it('names the template its rows came from, not the other side’s', () => {
		// They went back to the usual plan (Short social now); here someone was put on Product film's final delivery.
		const film = { id: 'film', rows: ['Modelling', 'Layout', 'Lighting', 'Final delivery'].map((name, i) => ({ name, kind: i === 3 ? ('delivery' as const) : ('internal' as const) })) };
		const social = { id: 'social', rows: [{ name: 'Animation', kind: 'internal' as const }, { name: 'Final delivery', kind: 'delivery' as const }] };
		const of = (d: ProjectDraft) => (d.template_id === 'film' ? film : social);
		const m = mergeDrafts({ template_id: 'film' }, { template_id: 'film', assignments: [{ row: 3, people: ['neha'] }] }, {}, of);
		expect(m).toEqual({ draft: { template_id: 'social', assignments: [{ row: 1, people: ['neha'] }] }, kept: [] });
	});

	it('a milestone added on both sides keeps who is on it here, and says so', () => {
		const added = (who: string): ProjectDraft => ({ template_id: null, milestones: [{ name: 'Grade', kind: 'internal', people: [who] }, { name: 'Final delivery', kind: 'delivery' }] });
		const none = () => ({ id: null, rows: [{ name: 'Final delivery', kind: 'delivery' as const }] });
		const m = mergeDrafts({ template_id: null }, added('asha'), added('neha'), none);
		expect(m.draft.milestones?.[0].people).toEqual(['asha']);
		expect(m.kept).toEqual(['milestones']);
	});

	it('says so when both changed the same person at the client', () => {
		const riya = (contact: string) => ({ ...base, client_people: [{ name: 'Riya', contact }] });
		const m = mergeDrafts(base, riya('mine@x.example'), riya('theirs@x.example'));
		expect(m.draft.client_people?.[0].contact).toBe('mine@x.example');
		expect(m.kept).toEqual(['client_people']);
		// Taken out here, corrected there.
		expect(mergeDrafts(base, { ...base, client_people: [] }, riya('theirs@x.example')).kept).toEqual(['client_people']);
	});

	it('a space being typed is not taken away', () => {
		expect(mergeDrafts(base, { ...base, name: 'Spring film ' }, { ...base, round_limit: 2 }).draft).toMatchObject({ name: 'Spring film ', round_limit: 2 });
	});

	it('no template is a choice, and nothing else empty is a difference', () => {
		expect(same({ template_id: null }, {})).toBe(false);
		expect(same({ name: ' A ', round_limit: null, client_people: [] }, { name: 'A' })).toBe(true);
		expect(storable({ name: 'A', helper_draft_id: 'd1', client_people: [{ name: '', contact: '' }] })).toEqual({ name: 'A', client_people: [] });
	});
});
