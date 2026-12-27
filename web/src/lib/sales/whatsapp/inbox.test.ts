import { describe, expect, it, vi } from 'vitest';
import { channelsText, filtersFor, listQuery, nextAfter, ownerTag, seenAtFor, waitLevel, waitingLine, waitingText } from './inbox';
import { emptyFor } from './InboxList.svelte';

// InboxList's own script navigates; only its module-level wording is tested here.
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
import { blankTemplate, healthLine, healthWarns, languageName, languageOptions, rowDetail, templateProblem } from './settings';

const item = (channels: { channel: 'whatsapp' | 'email' | 'call'; at: string; last_at: string }[]) => ({ channels });

describe('inbox rows', () => {
	it('names_every_waiting_channel', () => {
		expect(
			channelsText(
				item([
					{ channel: 'whatsapp', at: '', last_at: '' },
					{ channel: 'call', at: '', last_at: '' }
				])
			)
		).toBe('WhatsApp · Missed call');
	});

	it('says_how_long_a_row_has_waited', () => {
		const now = new Date('2026-12-01T12:00:00Z');
		expect(waitingText('2026-12-01T11:59:40Z', now)).toBe('just now');
		expect(waitingText('2026-12-01T11:48:00Z', now)).toBe('12 min');
		expect(waitingText('2026-12-01T09:00:00Z', now)).toBe('3 h');
		expect(waitingText('2026-11-30T11:00:00Z', now)).toBe('1 day');
		expect(waitingText('2026-11-28T11:00:00Z', now)).toBe('3 days');
	});

	it('done_compares_with_the_newest_wait_on_screen', () => {
		expect(
			seenAtFor(
				item([
					{ channel: 'whatsapp', at: '2026-12-01T09:00:00Z', last_at: '2026-12-01T10:00:00Z' },
					{ channel: 'email', at: '2026-12-01T09:30:00Z', last_at: '2026-12-01T11:00:00Z' }
				])
			)
		).toBe('2026-12-01T11:00:00Z');
	});

	it('the_list_query_holds_only_what_differs', () => {
		expect(listQuery('usual', null)).toBe('');
		expect(listQuery('mine', 'email')).toBe('?filter=mine&channel=email');
		expect(listQuery('usual', null, '123.abc')).toBe('?cursor=123.abc');
	});

	it('only_the_lead_may_ask_for_everyone', () => {
		expect(filtersFor(false)).not.toContain('all');
		expect(filtersFor(true)).toContain('all');
	});

	it('after_done_the_next_row_opens', () => {
		const rows = [{ person_id: 'a' }, { person_id: 'b' }, { person_id: 'c' }];
		expect(nextAfter(rows, 'a')).toBe('b');
		expect(nextAfter(rows, 'c')).toBe('b');
		expect(nextAfter([{ person_id: 'a' }], 'a')).toBeNull();
		expect(nextAfter(rows, 'zzz')).toBe('a');
	});
});

describe('the empty inbox', () => {
	it('a_filter_that_hides_waiting_messages_says_so', () => {
		// Round 7 (4.7): "You are all caught up" only when nothing is filtered out.
		expect(emptyFor('usual', null)).toEqual({ line: 'Nothing is waiting. You are all caught up.', showAll: null });
		expect(emptyFor('all', null).showAll).toBeNull();
		expect(emptyFor('usual', 'call')).toEqual({ line: 'Nothing waiting under Calls.', showAll: { filter: 'usual', channel: null } });
		expect(emptyFor('mine', null)).toEqual({ line: 'Nothing waiting under Mine.', showAll: { filter: 'usual', channel: null } });
		expect(emptyFor('unassigned', 'whatsapp').line).toBe('Nothing waiting under WhatsApp · Unassigned.');
		// Everyone stays Everyone: Show all only drops the channel.
		expect(emptyFor('all', 'email')).toEqual({ line: 'Nothing waiting under Email · Everyone.', showAll: { filter: 'all', channel: null } });
	});
});

describe('the whatsapp settings', () => {
	it('says_how_the_number_is_doing', () => {
		expect(healthLine({ rating: null, checked_at: null })).toContain('not been checked');
		expect(healthLine({ rating: 'GREEN', checked_at: null })).toContain('good');
		expect(healthLine({ rating: 'RED', checked_at: null })).toContain('sign-in codes');
		expect(healthWarns({ rating: 'YELLOW', checked_at: null })).toBe(true);
		expect(healthWarns({ rating: 'GREEN', checked_at: null })).toBe(false);
	});

	it('checks_a_template_before_it_is_saved', () => {
		const ok = { ...blankTemplate(), name: 'intro', label: 'Intro', params: ['first_name'] };
		expect(templateProblem(ok, [ok])).toBeNull();
		expect(templateProblem({ ...ok, name: 'Bad Name' }, [ok])).toContain('exact name');
		expect(templateProblem({ ...ok, label: ' ' }, [ok])).toContain('name your team');
		expect(templateProblem(ok, [ok, { ...ok }])).toContain('Another template');
		expect(templateProblem({ ...ok, param_names: ['a', 'b'] }, [ok])).toContain('every field');
	});
});

describe('WhatsApp templates as rows (UI review finding 11)', () => {
	it('names_a_language_not_its_code', () => {
		expect(languageName('en')).toBe('English');
		expect(languageName('en_US')).toBe('English (US)');
		expect(languageName('hi')).toBe('Hindi');
		expect(languageName('xx_YY')).toBe('xx_YY');
	});

	it('offers_languages_by_name_and_keeps_a_code_it_does_not_know', () => {
		const o = languageOptions('en');
		expect(o.find((x) => x.value === 'hi')).toEqual({ value: 'hi', label: 'Hindi' });
		expect(o.some((x) => x.value === 'xx_YY')).toBe(false);
		expect(languageOptions('xx_YY').at(-1)).toEqual({ value: 'xx_YY', label: 'xx_YY' });
	});

	it('a_row_says_the_language_and_the_fields_it_fills', () => {
		const t = { ...blankTemplate(), name: 'intro', label: 'Intro', language: 'hi', params: ['first_name', 'company'] };
		expect(rowDetail(t)).toBe('Hindi · fills first name, company');
		expect(rowDetail({ ...t, params: [] })).toBe('Hindi');
	});
});

describe('who a row belongs to and how long it has waited (screen review 09, Inbox 1 and 2)', () => {
	const now = new Date('2026-12-01T12:00:00Z');
	it('says_unassigned_yours_or_the_reps_name', () => {
		expect(ownerTag({ unassigned: true, owner_id: null }, 'me')).toEqual({ text: 'Unassigned', kind: 'open' });
		expect(ownerTag({ unassigned: false, owner_id: 'me' }, 'me')).toEqual({ text: 'Yours', kind: 'mine' });
		expect(ownerTag({ unassigned: false, owner_id: 'r1', owner_name: 'Ravi' }, 'me')).toEqual({ text: 'Ravi', kind: 'other' });
		expect(ownerTag({ unassigned: false, owner_id: 'r1' }, 'me').text).toBe('With another rep');
	});
	it('turns_a_wait_late_after_an_hour_and_overdue_after_a_day_and_says_so_in_words', () => {
		expect(waitLevel('2026-12-01T11:30:00Z', now)).toBe('ok');
		expect(waitLevel('2026-12-01T10:00:00Z', now)).toBe('late');
		expect(waitLevel('2026-11-29T10:00:00Z', now)).toBe('overdue');
		expect(waitingLine('2026-12-01T10:00:00Z', now)).toBe('2 h, waiting');
		expect(waitingLine('2026-11-29T12:00:00Z', now)).toBe('2 days, overdue');
		expect(waitingLine('2026-12-01T11:48:00Z', now)).toBe('12 min');
	});
});
