import { describe, expect, it } from 'vitest';
import type { StatusDef } from '../types';
import { TICK_WIDTH } from '$lib/ui/table/columns';
import { type PeopleContext, type PersonRow, bulkStatuses, choiceOptions, pickableStatuses, countryName, followUpText, isLate, nextActionPatch, nextActionValue, noteText, phoneSecondLine, peopleColumns, statusFitWidth, statusMinWidth, statusNeedsMore, statusOptions } from './columns';

const def = (code: string, over: Partial<StatusDef> = {}): StatusDef => ({
	code,
	label: code,
	lane: 'working',
	needs_follow_up: false,
	quick_button: false,
	hidden: false,
	position: 0,
	...over
});
const statuses: StatusDef[] = [
	def('NEW', { label: 'New lead', position: 1 }),
	def('CB', { label: 'Call back', needs_follow_up: true, position: 2 }),
	def('MS', { label: 'Meeting set', lane: 'meeting', position: 3 }),
	def('NI', { label: 'Not interested', lane: 'closed', position: 4 }),
	def('CO', { label: 'Company onboarded', lane: 'closed', position: 5 }),
	def('OLD', { label: 'Old status', hidden: true, position: 6 })
];
const ctx = (over: Partial<PeopleContext> = {}): PeopleContext => ({
	canSeeAll: false,
	canMove: false,
	editable: true,
	statuses,
	choices: { owner: [{ value: 'u1', label: 'Rina' }], list: [{ value: 'l1', label: 'Dubai Nov import' }] },
	triesMax: () => 5,
	today: () => '2026-12-13',
	...over
});
const row = (over: Partial<PersonRow> = {}): PersonRow => ({
	id: 'p1',
	name: 'Arjun',
	job_title: null,
	company_id: 'c1',
	company_name: 'Lumen Audio',
	status: 'CB',
	lane: 'working',
	follow_up_on: '2026-12-10',
	follow_up_time: null,
	main_phone: '+919800000000',
	country: 'IN',
	time_zone: null,
	tries: 2,
	parked: false,
	last_activity_at: null,
	owner_id: 'u1',
	owner_name: 'Rina',
	...over
});
const byId = (cols: ReturnType<typeof peopleColumns>, id: string) => cols.find((c) => c.id === id)!;

describe('peopleColumns', () => {
	it('a rep has no Owner and no Booked by', () => {
		const ids = peopleColumns(ctx()).map((c) => c.id);
		expect(ids).not.toContain('owner');
		expect(ids).not.toContain('booked_by');
		expect(ids).toHaveLength(33);
	});
	it('someone who sees the whole team has all 30 columns (and 5 filter-only filters, 35 in all), Owner in the default view and Job title not (B21)', () => {
		const cols = peopleColumns(ctx({ canSeeAll: true }));
		expect(cols).toHaveLength(35);
		expect(cols.filter((c) => !c.filterOnly)).toHaveLength(30);
		expect(cols.filter((c) => c.alwaysShown || c.defaultShown).map((c) => c.id)).toEqual(['name', 'company', 'status', 'follow_up', 'last_note', 'owner']);
		// Still one of the columns to switch on.
		expect(cols.some((c) => c.id === 'job_title' && !c.filterOnly)).toBe(true);
	});
	it("a rep's default view has no Job title either (29 Dec); it can be switched on", () => {
		const cols = peopleColumns(ctx());
		expect(cols.filter((c) => c.alwaysShown || c.defaultShown).map((c) => c.id)).toEqual(['name', 'company', 'status', 'follow_up', 'last_note']);
		expect(cols.some((c) => c.id === 'job_title' && !c.filterOnly)).toBe(true);
	});
	it('Name is always shown and first', () => {
		const cols = peopleColumns(ctx());
		expect(cols[0].id).toBe('name');
		expect(cols[0].alwaysShown).toBe(true);
	});
	it('Owner is editable only for someone who may move leads', () => {
		expect(byId(peopleColumns(ctx({ canSeeAll: true })), 'owner').editable).toBe(false);
		expect(byId(peopleColumns(ctx({ canSeeAll: true, canMove: true })), 'owner').editable).toBe(true);
	});
	it('a preview edits nothing', () => {
		const cols = peopleColumns(ctx({ canSeeAll: true, canMove: true, editable: false }));
		expect(cols.filter((c) => c.editable)).toEqual([]);
	});
	it('the values the tool works out are shown, not edited', () => {
		const cols = peopleColumns(ctx({ canSeeAll: true, canMove: true }));
		for (const id of ['stage', 'last_note', 'tries', 'last_activity', 'last_call', 'booked_by', 'their_time', 'source', 'added_on', 'parked', 'parked_on'])
			expect(byId(cols, id).editable, id).toBe(false);
		for (const id of ['name', 'company', 'job_title', 'status', 'follow_up', 'owner', 'country', 'main_number', 'email', 'list', 'do_not_contact', 'no_whatsapp', 'no_email', 'linkedin', 'location', 'time_zone'])
			expect(byId(cols, id).editable, id).toBe(true);
	});
	it('Their time now is neither sorted nor filtered', () => {
		const c = byId(peopleColumns(ctx()), 'their_time');
		expect(c.sortable).toBe(false);
		expect(c.filterable).toBe(false);
	});
	it('Status carries the statuses as its options, without the hidden one', () => {
		expect(byId(peopleColumns(ctx()), 'status').options?.map((o) => o.value)).toEqual(['NEW', 'CB', 'MS', 'NI', 'CO']);
	});
	it('Tries reads "2 of 5" once the limit is known', () => {
		expect(byId(peopleColumns(ctx()), 'tries').text!(row())).toBe('2 of 5');
		expect(byId(peopleColumns(ctx({ triesMax: () => null })), 'tries').text!(row())).toBe('2');
	});
	it('yes/no columns leave an unknown value empty (an older server does not send them)', () => {
		const c = byId(peopleColumns(ctx()), 'do_not_contact');
		expect(c.text!(row())).toBe('');
		expect(c.text!(row({ do_not_contact: true }))).toBe('Yes');
		expect(c.text!(row({ do_not_contact: false }))).toBe('No');
	});
	it('Market sits after Time zone, says India or International and is not edited in a cell', () => {
		const cols = peopleColumns(ctx());
		const ids = cols.map((c) => c.id);
		expect(ids[ids.indexOf('time_zone') + 1]).toBe('market');
		const market = byId(cols, 'market');
		expect(market.kind).toBe('choice');
		expect(market.editable).toBe(false);
		expect(market.options?.map((o) => o.label)).toEqual(['India', 'International']);
		expect(market.text!(row({ market: 'international' }))).toBe('International');
		expect(market.text!(row())).toBe('');
	});
	it('Fits its market is a yes/no filter only', () => {
		const fit = byId(peopleColumns(ctx()), 'market_fit');
		expect([fit.label, fit.kind, fit.filterOnly]).toEqual(['Fits its market', 'yes_no', true]);
	});
	it('LinkedIn writes linkedin_url and No WhatsApp writes whatsapp_opt_out', () => {
		const cols = peopleColumns(ctx());
		expect(byId(cols, 'linkedin').field).toBe('linkedin_url');
		expect(byId(cols, 'no_whatsapp').field).toBe('whatsapp_opt_out');
	});
});

describe('filter-only columns', () => {
	it('Has email, Has number and Needs email are yes/no filters, not sortable', () => {
		const cols = peopleColumns(ctx());
		for (const id of ['has_email', 'has_number', 'needs_email']) {
			const c = byId(cols, id);
			expect(c.filterOnly).toBe(true);
			expect(c.filterable).toBe(true);
			expect(c.sortable).toBe(false);
			expect(c.kind).toBe('yes_no');
			expect(c.editable).toBe(false);
		}
	});
});

describe('what a saved cell changes at once', () => {
	it('Status sets the status, its label and stage, and the day when it came with one', () => {
		const c = byId(peopleColumns(ctx()), 'status');
		expect(c.toPatch!({ code: 'MS' }, row())).toMatchObject({ status: 'MS', status_label: 'Meeting set', lane: 'meeting' });
		expect(c.toPatch!({ code: 'MS' }, row())).not.toHaveProperty('follow_up_on');
		expect(c.toPatch!({ code: 'CB', follow_up_on: '2026-12-20', follow_up_time: '10:30' }, row())).toMatchObject({ follow_up_on: '2026-12-20', follow_up_time: '10:30' });
	});
	it('Status gives back what Undo sends: the code and the day', () => {
		expect(byId(peopleColumns(ctx()), 'status').value!(row())).toEqual({ code: 'CB', follow_up_on: '2026-12-10', follow_up_time: null });
	});
	it('Owner sets the id and the name; nobody clears both', () => {
		const c = byId(peopleColumns(ctx({ canSeeAll: true, canMove: true })), 'owner');
		expect(c.toPatch!('u1', row())).toEqual({ owner_id: 'u1', owner_name: 'Rina' });
		expect(c.toPatch!('', row())).toEqual({ owner_id: null, owner_name: null });
	});
	it('Company sets the id and the name; none clears both', () => {
		const c = byId(peopleColumns(ctx()), 'company');
		expect(c.toPatch!({ id: 'c2', name: 'Tidepool' }, row())).toEqual({ company_id: 'c2', company_name: 'Tidepool' });
		expect(c.toPatch!({ id: null, name: 'New Co' }, row())).toEqual({ company_id: null, company_name: 'New Co' });
		expect(c.toPatch!(null, row())).toEqual({ company_id: null, company_name: null });
		expect(c.value!(row())).toEqual({ id: 'c1', name: 'Lumen Audio' });
		expect(c.value!(row({ company_id: null, company_name: null }))).toBeNull();
	});
	it('Next action sets the day and the time together', () => {
		const c = byId(peopleColumns(ctx()), 'follow_up');
		expect(c.label).toBe('Next action');
		expect(c.toPatch!({ follow_up_on: '2026-12-20', follow_up_time: '09:00' }, row())).toEqual({ follow_up_on: '2026-12-20', follow_up_time: '09:00' });
		expect(c.describe!({ follow_up_on: null, follow_up_time: null }, row())).toBe('no date');
	});
	it('Next action also sets what to do and what we wait for, as the lead page does (17 Dec)', () => {
		const r: Pick<PersonRow, 'follow_up_on' | 'follow_up_time' | 'follow_up_action' | 'waiting_for'> = { follow_up_on: '2026-12-18', follow_up_time: null, follow_up_action: 'call', waiting_for: null };
		// Nothing changed: nothing to save.
		expect(nextActionValue(r, { day: '2026-12-18', time: '', action: 'call', waitingFor: '' })).toBeNull();
		// Only the day: Do and Waiting for are not sent (a closed lead's day still moves).
		expect(nextActionValue(r, { day: '2026-12-19', time: '10:30', action: 'call', waitingFor: '' })).toEqual({ follow_up_on: '2026-12-19', follow_up_time: '10:30' });
		// What to do and what we wait for, when they change.
		const v = nextActionValue(r, { day: '2026-12-18', time: '', action: 'email', waitingFor: ' A reply ' });
		expect(v).toEqual({ follow_up_on: '2026-12-18', follow_up_time: null, follow_up_action: 'email', waiting_for: 'A reply' });
		expect(nextActionPatch(v!)).toEqual({ follow_up_on: '2026-12-18', follow_up_time: null, follow_up_action: 'email', waiting_for: 'A reply' });
		// Waiting for nothing any more.
		expect(nextActionValue({ ...r, waiting_for: 'A reply' }, { day: '2026-12-18', time: '', action: 'call', waitingFor: '' })).toEqual({ follow_up_on: '2026-12-18', follow_up_time: null, waiting_for: null });
		// A removed day sends the day alone (the server clears the rest with it).
		expect(nextActionValue(r, { day: '', time: '10:00', action: 'email', waitingFor: 'x' })).toEqual({ follow_up_on: null, follow_up_time: null });
		expect(nextActionPatch({ follow_up_on: null, follow_up_time: null, follow_up_action: 'email', waiting_for: 'x' })).toEqual({ follow_up_on: null, follow_up_time: null });
	});
	it('List and Country put empty as null', () => {
		const cols = peopleColumns(ctx());
		expect(byId(cols, 'list').toPatch!('l1', row())).toEqual({ list_id: 'l1', list_name: 'Dubai Nov import' });
		expect(byId(cols, 'list').toPatch!('', row())).toEqual({ list_id: null, list_name: null });
		expect(byId(cols, 'country').toPatch!('', row())).toEqual({ country: null });
	});
});

describe('words', () => {
	it('statusNeedsMore follows the lead page rules', () => {
		expect(statusNeedsMore(statuses[0], 'CB')).toBe(false);
		expect(statusNeedsMore(statuses[1], 'NEW')).toBe(true); // a day
		expect(statusNeedsMore(statuses[2], 'NEW')).toBe(true); // a meeting time
		expect(statusNeedsMore(statuses[3], 'MS')).toBe(false); // D3: the closed status is the reason
		expect(statusNeedsMore(statuses[3], 'CB')).toBe(false);
		expect(statusNeedsMore(statuses[4], 'MS')).toBe(false); // onboarded needs none
	});
	it('statusOptions keeps a hidden status only when it is the current one', () => {
		expect(statusOptions(statuses).map((o) => o.value)).not.toContain('OLD');
		expect(statusOptions(statuses, 'OLD').map((o) => o.value)).toContain('OLD');
	});
	it('the pickers do not offer "Company onboarded" (it is set by onboarding the company), the filter still can', () => {
		expect(pickableStatuses(statuses).map((o) => o.value)).not.toContain('CO');
		expect(pickableStatuses(statuses, 'CO').map((o) => o.value)).toContain('CO');
		expect(byId(peopleColumns(ctx()), 'status').options?.map((o) => o.value)).toContain('CO');
	});
	it('followUpText gives the day, and the time when there is one', () => {
		expect(followUpText({ follow_up_on: null, follow_up_time: null }, '2026-12-13')).toBe('');
		expect(followUpText({ follow_up_on: '2026-12-14', follow_up_time: null }, '2026-12-13')).toBe('Mon 14 Dec');
		expect(followUpText({ follow_up_on: '2026-12-14', follow_up_time: '10:30:00' }, '2026-12-13')).toBe('Mon 14 Dec, 10:30');
	});
	it('leaves the year out this year and for the next six months, not further or back (29 Dec)', () => {
		const at = (on: string) => followUpText({ follow_up_on: on, follow_up_time: null }, '2026-12-13');
		expect(at('2027-01-02')).toBe('Sat 2 Jan');
		expect(at('2027-06-14')).toBe('Mon 14 Jun');
		expect(at('2027-06-15')).toBe('Tue 15 Jun 2027');
		expect(at('2025-12-31')).toBe('Wed 31 Dec 2025');
	});
	it('a follow-up is late only for a lead being worked', () => {
		expect(isLate({ follow_up_on: '2026-12-10', lane: 'working' }, '2026-12-13')).toBe(true);
		expect(isLate({ follow_up_on: '2026-12-10', lane: 'closed' }, '2026-12-13')).toBe(false);
		expect(isLate({ follow_up_on: '2026-12-14', lane: 'working' }, '2026-12-13')).toBe(false);
		expect(isLate({ follow_up_on: null, lane: 'working' }, '2026-12-13')).toBe(false);
	});
	it('the last note is its first line, from a text or an object', () => {
		expect(noteText(row({ last_note: 'Asked for a quote\nand a call' }))).toBe('Asked for a quote');
		expect(noteText(row({ last_note: { text: 'Hello' } }))).toBe('Hello');
		expect(noteText(row())).toBe('');
	});
	it('a country by name, the code when unknown, empty for none', () => {
		expect(countryName('in')).toBe('India');
		expect(countryName('')).toBe('');
		expect(countryName(null)).toBe('');
	});
	it('choice options: a rep who left is shown and cannot be picked; countries by name', () => {
		const owner = choiceOptions('owner', { column: 'owner', options: [{ id: 'u1', label: 'Rina' }, { id: 'u2', label: 'Kavi', gone: true }] });
		expect(owner).toEqual([{ value: 'u1', label: 'Rina' }, { value: 'u2', label: 'Kavi', hint: 'no longer takes leads', disabled: true }]);
		expect(choiceOptions('country', { column: 'country', options: [{ id: 'IN', label: 'IN' }] })).toEqual([{ value: 'IN', label: 'India' }]);
	});

	it('the phone second line starts with the next action day, named, and keeps the space before every dot', () => {
		const row = { company_name: 'Nord Home', job_title: null, follow_up_on: '2026-12-15', follow_up_time: null, lane: 'working' } as PersonRow;
		expect(phoneSecondLine(row, '2026-12-13', 'Lata Lead')).toBe('Next Tue 15 Dec · Nord Home · Lata Lead');
		expect(phoneSecondLine({ ...row, company_name: null, follow_up_on: null } as PersonRow, '2026-12-13')).toBe('No company');
		// The time stays with the day; the action and what we wait for come after the company (round 3, ui no. 2).
		const email = { ...row, follow_up_time: '10:30:00', follow_up_action: 'email', waiting_for: 'A reply to my email' } as PersonRow;
		expect(phoneSecondLine(email, '2026-12-13')).toBe('Next Tue 15 Dec, 10:30 · Nord Home · Email · waiting for a reply to my email');
	});
	it('a late next action says Due, as its Late pill does (round 4, ux no. 10)', () => {
		const row = { company_name: 'Nord Home', job_title: 'CEO', follow_up_on: '2026-12-11', follow_up_time: null, lane: 'working' } as PersonRow;
		expect(phoneSecondLine(row, '2026-12-13')).toBe('Due Fri 11 Dec · Nord Home · CEO');
		// Today's is not late yet; a closed lead's old day is not due.
		expect(phoneSecondLine({ ...row, follow_up_on: '2026-12-13' } as PersonRow, '2026-12-13')).toBe('Next Sun 13 Dec · Nord Home · CEO');
		expect(phoneSecondLine({ ...row, lane: 'closed' } as PersonRow, '2026-12-13')).toBe('Next Fri 11 Dec · Nord Home · CEO');
	});
});

describe('the next action in the Next action cell (CRM feedback, 14 Dec)', () => {
	it('shows an email action and what we wait for after the day', () => {
		expect(
			followUpText(
				{ follow_up_on: '2026-12-18', follow_up_time: null, follow_up_action: 'email', waiting_for: 'A reply to my email' },
				'2026-12-13'
			)
		).toMatch(/ · Email · waiting for a reply to my email$/);
	});
	it('a plain call reads as before', () => {
		expect(followUpText({ follow_up_on: '2026-12-18', follow_up_time: null, follow_up_action: 'call' }, '2026-12-13')).not.toContain('·');
	});
});

describe('the bulk bar’s statuses (sdr #36, 23 Dec)', () => {
	it('leave out Meeting scheduled, Discovery call done and Company onboarded', () => {
		const defs = ['FU', 'CB', 'MS', 'DC', 'CO', 'NI'].map((c) => def(c));
		expect(bulkStatuses(defs).map((o) => o.value)).toEqual(['FU', 'CB', 'NI']);
	});
});

describe('the Status column (UI round 2, no. 11)', () => {
	it('is never narrower than its longest shown status name', () => {
		const long = [def('FU', { label: 'Fresh Unqualified Lead' }), def('CB', { label: 'Call back' })];
		expect(statusMinWidth(long)).toBe(Math.ceil(22 * 7.2 + 52));
		expect(statusMinWidth([def('CB', { label: 'Call back' })])).toBe(150);
		// A hidden status does not widen it.
		expect(statusMinWidth([def('X', { label: 'A very long hidden status name here', hidden: true })])).toBe(150);
		const cols = peopleColumns(ctx({ statuses: long }));
		expect(cols.find((c) => c.id === 'status')?.minWidth).toBe(statusMinWidth(long));
	});
	it('on the Leads page, is as wide as the longest status on screen, measured (round 4, ui no. 1)', () => {
		const m = (t: string) => t.length * 6;
		expect(statusFitWidth(['New lead', 'New lead'], m)).toBe(8 * 6 + 48);
		expect(statusFitWidth(['New lead', 'Fresh Unqualified Lead'], m)).toBe(22 * 6 + 48);
		// Unmeasured: 7.2 px a letter.
		expect(statusFitWidth(['New lead'])).toBe(Math.ceil(8 * 7.2 + 48));
		expect(statusFitWidth([])).toBe(48);
	});
	it('starts no wider than its longest name: no room is kept for a "Late" pill (29 Dec)', () => {
		const long = [def('FU', { label: 'Fresh Unqualified Lead' })];
		expect(byId(peopleColumns(ctx({ statuses: long })), 'status').width).toBe(statusMinWidth(long));
		expect(byId(peopleColumns(ctx()), 'status').width).toBe(Math.ceil(17 * 7.2 + 52));
	});
});

describe('the widths at 1366 (round 4, ui no. 1)', () => {
	it('keeps Name and Company at 160 or more, and Rep at 120, so "Unassigned" is whole (round 5, 8.7)', () => {
		const cols = peopleColumns(ctx({ canSeeAll: true }));
		const min = (id: string) => cols.find((c) => c.id === id)?.minWidth;
		expect(min('name')).toBe(160);
		expect(min('owner')).toBe(120);
		const rep = peopleColumns(ctx());
		expect(rep.find((c) => c.id === 'company')?.minWidth).toBe(160);
		expect(rep.find((c) => c.id === 'last_note')?.minWidth).toBe(120);
	});
	it("keeps the manager's Company at 180 and Last note at 140, so seven columns fit at 1280 (round 7, 6.4)", () => {
		const cols = peopleColumns(ctx({ canSeeAll: true }));
		const min = (id: string) => cols.find((c) => c.id === id)?.minWidth ?? 0;
		expect(min('company')).toBe(180);
		expect(min('last_note')).toBe(140);
		const shown = cols.filter((c) => c.alwaysShown || c.defaultShown).map((c) => c.id);
		expect(['company', 'last_note'].every((id) => shown.includes(id))).toBe(true);
		// The default view's least widths (and the tick column, 44) in the 963 px the table has at
		// 1280 with the menu open: 993 before, 30 too many.
		const least = shown.reduce((a, id) => a + min(id), TICK_WIDTH);
		expect(least).toBeLessThanOrEqual(963);
	});
});

describe('email columns (29 Dec)', () => {
	const cols = peopleColumns(ctx());
	it('say the day, with the sender and subject on hover, and are not default columns', () => {
		const last = byId(cols, 'last_email');
		const r = row({ emails_sent: 2, last_email_at: '2026-12-10T06:00:00Z', last_email_from: 'Rina', last_email_subject: 'Brochure' });
		expect(last.text!(r)).not.toBe('');
		expect(last.hint!(r)).toBe('Rina: Brochure');
		expect(byId(cols, 'emails_sent').text!(r)).toBe('2');
		expect(last.hint!(row())).toBeUndefined();
		expect(last.defaultShown || byId(cols, 'emails_sent').defaultShown).toBeFalsy();
		expect(byId(cols, 'never_emailed').filterOnly).toBe(true);
	});
});
