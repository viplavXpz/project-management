import { describe, expect, it } from 'vitest';
import {
	addressKeeper,
	addressSay,
	bulkChange,
	bulkOwnerSentence,
	bulkTarget,
	companyMoveSentence,
	exportHref,
	legacyNote,
	oldAddressFilters,
	ownerMoveSentence,
	peopleQuery,
	refusalSentence,
	searchOf,
	toLegacyQuery
} from './query';

const TODAY = '2026-12-13';
const p = (s: string) => new URLSearchParams(s);

describe('oldAddressFilters: the old links open as the matching filters', () => {
	it('maps each old parameter', () => {
		expect(oldAddressFilters(p('status=CB'), TODAY, true)).toEqual([{ column: 'status', cond: 'any_of', values: ['CB'] }]);
		expect(oldAddressFilters(p('lane=working'), TODAY, true)).toEqual([{ column: 'stage', cond: 'any_of', values: ['working'] }]);
		expect(oldAddressFilters(p('country=in'), TODAY, true)).toEqual([{ column: 'country', cond: 'any_of', values: ['IN'] }]);
		expect(oldAddressFilters(p('owner_id=u1'), TODAY, true)).toEqual([{ column: 'owner', cond: 'any_of', values: ['u1'] }]);
		expect(oldAddressFilters(p('unassigned=true'), TODAY, true)).toEqual([{ column: 'owner', cond: 'empty', values: [] }]);
		expect(oldAddressFilters(p('list_id=l1'), TODAY, true)).toEqual([{ column: 'list', cond: 'any_of', values: ['l1'] }]);
		expect(oldAddressFilters(p('parked=true'), TODAY, true)).toEqual([{ column: 'parked', cond: 'yes', values: [] }]);
		expect(oldAddressFilters(p('parked=false'), TODAY, true)).toEqual([{ column: 'parked', cond: 'no', values: [] }]);
	});
	it('maps each follow-up word', () => {
		const one = (v: string) => oldAddressFilters(p(`follow_up=${v}`), TODAY, true);
		expect(one('late')).toEqual([{ column: 'follow_up', cond: 'late', values: [] }]);
		expect(one('today')).toEqual([{ column: 'follow_up', cond: 'today', values: [] }]);
		expect(one('none')).toEqual([{ column: 'follow_up', cond: 'empty', values: [] }]);
		expect(one('future')).toEqual([{ column: 'follow_up', cond: 'after', values: [TODAY] }]);
		expect(one('whenever')).toEqual([]);
	});
	it('the board link (owner and late) gives two filters', () => {
		expect(oldAddressFilters(p('owner_id=abc&follow_up=late'), TODAY, true).map((f) => f.column)).toEqual(['owner', 'follow_up']);
	});
	it('a rep has no Owner column, so an owner parameter opens nothing', () => {
		expect(oldAddressFilters(p('owner_id=u1&unassigned=true'), TODAY, false)).toEqual([]);
	});
	it('says nothing for an empty address', () => {
		expect(oldAddressFilters(p(''), TODAY, true)).toEqual([]);
	});
});

describe('addressSay', () => {
	it('keeps the new grammar and adds the old parameters after it', () => {
		const say = addressSay(p('sort=name:desc&f=tries:gte:3&status=CB'), TODAY, true);
		expect(say.sort).toEqual({ column: 'name', dir: 'desc' });
		expect(say.filters?.map((f) => f.column)).toEqual(['tries', 'status']);
	});
	it('says nothing at all when the address carries no sort, filter or old parameter (the saved view stays)', () => {
		expect(addressSay(p('q=anita'), TODAY, true)).toEqual({ sort: undefined, filters: undefined });
	});
	it('search words are trimmed and cut at 100 characters', () => {
		expect(searchOf(p('q=%20anita%20'))).toBe('anita');
		expect(searchOf(p(`q=${'a'.repeat(150)}`))).toHaveLength(100);
	});
});

describe('peopleQuery', () => {
	it('is the sort, the filters and the search', () => {
		const q = peopleQuery({ sort: { column: 'follow_up', dir: 'asc' }, filters: [{ column: 'country', cond: 'any_of', values: ['IN', '_none'] }] }, ' anita ');
		const params = new URLSearchParams(q);
		expect(params.get('sort')).toBe('follow_up:asc');
		expect(params.getAll('f')).toEqual(['country:any_of:IN,_none']);
		expect(params.get('q')).toBe('anita');
	});
});

describe('toLegacyQuery: the same question in the old grammar', () => {
	it('turns the filters the old API knows into its parameters and drops sort', () => {
		const r = toLegacyQuery('sort=name:desc&f=status:any_of:CB&f=stage:any_of:working&f=country:any_of:IN&f=follow_up:late&q=anita', TODAY);
		const out = new URLSearchParams(r.query);
		expect(out.get('status')).toBe('CB');
		expect(out.get('lane')).toBe('working');
		expect(out.get('country')).toBe('IN');
		expect(out.get('follow_up')).toBe('late');
		expect(out.get('q')).toBe('anita');
		expect(out.has('sort')).toBe(false);
		expect(out.has('f')).toBe(false);
		expect(r.unsupported).toEqual([]);
	});
	it('owner, unassigned, list and parked', () => {
		const out = (f: string) => new URLSearchParams(toLegacyQuery(`f=${f}`, TODAY).query);
		expect(out('owner:any_of:u1').get('owner_id')).toBe('u1');
		expect(out('owner:empty').get('unassigned')).toBe('true');
		expect(out('owner:any_of:_none').get('unassigned')).toBe('true');
		expect(out('list:any_of:l1').get('list_id')).toBe('l1');
		expect(out('parked:yes').get('parked')).toBe('true');
		expect(out('parked:no').get('parked')).toBe('false');
		expect(out('follow_up:empty').get('follow_up')).toBe('none');
		expect(out(`follow_up:after:${TODAY}`).get('follow_up')).toBe('future');
	});
	it('says which filters it cannot apply (several values, other columns, a repeated parameter)', () => {
		const r = toLegacyQuery('f=status:any_of:CB,NI&f=tries:gte:3&f=country:any_of:IN&f=country:any_of:AE&f=follow_up:after:2026-01-01', TODAY);
		expect(r.unsupported.map((f) => f.column)).toEqual(['status', 'tries', 'country', 'follow_up']);
		expect(new URLSearchParams(r.query).get('country')).toBe('IN');
	});
	it('reads a percent-encoded value once', () => {
		expect(new URLSearchParams(toLegacyQuery('f=status:any_of:A%20B', TODAY).query).get('status')).toBe('A B');
	});
	it('the note names how many are left off', () => {
		expect(legacyNote([])).toBe('');
		expect(legacyNote([{ column: 'tries', cond: 'gte', values: ['3'] }])).toMatch(/^1 filter is not applied yet/);
		expect(legacyNote([{ column: 'a', cond: 'b', values: [] }, { column: 'c', cond: 'd', values: [] }])).toMatch(/^2 filters are not applied yet/);
	});
});

describe('the sentences', () => {
	it('Owner says what moves', () => {
		expect(ownerMoveSentence(4, 'Brightleaf', 'Rina')).toBe('Moves 4 people at Brightleaf to Rina');
		expect(ownerMoveSentence(1, 'Brightleaf', 'Rina')).toBe('Moves 1 person at Brightleaf to Rina');
		expect(ownerMoveSentence(1, null, null)).toBe('Moves 1 person to nobody (unassigned)');
	});
	it('a bulk move names the company, or counts several', () => {
		expect(bulkOwnerSentence(4, [{ name: 'Brightleaf', people: 4 }], 1, 'Rina')).toBe('Moves 4 people at Brightleaf to Rina');
		expect(bulkOwnerSentence(9, [{ name: 'A', people: 3 }, { name: 'B', people: 3 }, { name: 'C', people: 3 }], 3, 'Rina')).toBe('Moves 9 people to Rina, with 3 companies (A, B and 1 more)');
		expect(bulkOwnerSentence(2, [], 0, 'Rina')).toBe('Moves 2 people to Rina');
	});
	it('a company another rep owns moves the lead to that rep, and says so first (R1)', () => {
		expect(companyMoveSentence('Arjun', 'Kavi', 'Rina', 'Lumen Audio')).toBe('Arjun moves to Rina, who owns Lumen Audio');
		expect(companyMoveSentence('Arjun', 'Rina', 'Rina', 'Lumen Audio')).toBeNull();
		expect(companyMoveSentence('Arjun', null, 'Rina', 'Lumen Audio')).toBe('Arjun moves to Rina, who owns Lumen Audio');
		// A company nobody owns leaves the lead unassigned: said first.
		expect(companyMoveSentence('Arjun', 'Kavi', null, 'Lumen Audio')).toBe('Arjun becomes unassigned, because Lumen Audio has no owner');
		expect(companyMoveSentence('Arjun', null, null, 'Lumen Audio')).toBeNull();
	});
	it('a refusal is the server message, else the contract sentence, else the fallback', () => {
		expect(refusalSentence({ code: 'stale', message: 'Own words.' })).toBe('Own words.');
		expect(refusalSentence({ code: 'stale' })).toBe('This changed while you were looking. It has been reloaded; try again.');
		expect(refusalSentence({ error: 'follow_up_date_required' })).toBe('This status needs a follow-up date.');
		expect(refusalSentence({ code: 'who_knows' }, 'Try again.')).toBe('Try again.');
		expect(refusalSentence(null, 'Try again.')).toBe('Try again.');
	});
});

describe('bulk', () => {
	it('builds each change', () => {
		expect(bulkChange('status', { code: 'NI', lost_reason: 'No budget' })).toEqual({ kind: 'status', code: 'NI', lost_reason: 'No budget' });
		expect(bulkChange('follow_up', '2026-12-20')).toEqual({ kind: 'follow_up', follow_up_on: '2026-12-20', follow_up_time: null });
		expect(bulkChange('follow_up', null)).toEqual({ kind: 'follow_up', follow_up_on: null, follow_up_time: null });
		expect(bulkChange('owner', 'u1')).toEqual({ kind: 'owner', user_id: 'u1' });
		expect(bulkChange('owner', '')).toEqual({ kind: 'owner', user_id: null });
		expect(bulkChange('list', '')).toEqual({ kind: 'list', list_id: null });
	});
	it('the target is the ticked ids, or every row matching the same filters and search', () => {
		const view = { filters: [{ column: 'country', cond: 'any_of', values: ['IN'] }] };
		expect(bulkTarget(['a', 'b'], false, view, 'x')).toEqual({ ids: ['a', 'b'] });
		expect(bulkTarget(['a'], true, view, ' anita ')).toEqual({ all_matching: { f: ['country:any_of:IN'], q: 'anita' } });
		expect(bulkTarget([], true, { filters: [] }, '')).toEqual({ all_matching: { f: [] } });
	});
});

describe('export', () => {
	it('asks for the shown columns in order with the same sort, filters and search', () => {
		const href = exportHref({ sort: { column: 'name', dir: 'asc' }, filters: [{ column: 'tries', cond: 'gte', values: ['3'] }], columns: [{ id: 'name' }, { id: 'their_time' }, { id: 'status' }] }, 'anita');
		expect(href.startsWith('/api/sales/people/export?')).toBe(true);
		const q = new URLSearchParams(href.split('?')[1]);
		expect(q.get('columns')).toBe('name,status');
		expect(q.get('sort')).toBe('name:asc');
		expect(q.getAll('f')).toEqual(['tries:gte:3']);
		expect(q.get('q')).toBe('anita');
	});
});

describe('addressKeeper', () => {
	it('keeps the filters of the address, not those of a saved view', () => {
		const say = addressSay(p('country=FR'), TODAY, true);
		const keep = addressKeeper(say);
		expect(keep({ column: 'country', cond: 'any_of', values: ['FR'] })).toBe(true);
		expect(keep({ column: 'country', cond: 'any_of', values: ['IN'] })).toBe(false);
		expect(addressKeeper({ filters: undefined })({ column: 'a', cond: 'b', values: [] })).toBe(false);
	});
});
