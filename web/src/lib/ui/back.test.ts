import { describe, expect, it } from 'vitest';
import { backLink } from './back';

const ORIGIN = 'https://portal.example';
const parent = { label: 'People', href: '/sales/people' };
const here = 'https://portal.example/sales/people/p1';

describe('backLink', () => {
	it('opened_directly_goes_to_the_parent', () => {
		// A new tab, a pasted link, an email: nothing was visited before this page.
		const b = backLink({ parent, previous: null, current: here, origin: ORIGIN });
		expect(b).toEqual({ href: '/sales/people', label: 'Back to People', viaHistory: false });
	});

	it('came_from_the_parent_uses_history_and_names_it', () => {
		const b = backLink({ parent, previous: `${ORIGIN}/sales/people?q=ann`, current: here, origin: ORIGIN });
		expect(b).toEqual({ href: '/sales/people?q=ann', label: 'Back to People', viaHistory: true });
	});

	it('came_from_another_app_page_goes_back_there_with_a_plain_label', () => {
		const b = backLink({ parent, previous: `${ORIGIN}/sales/today`, current: here, origin: ORIGIN });
		expect(b).toEqual({ href: '/sales/today', label: 'Back', viaHistory: true });
	});

	it('an_external_previous_page_goes_to_the_parent', () => {
		const b = backLink({ parent, previous: 'https://mail.example/inbox', current: here, origin: ORIGIN });
		expect(b.href).toBe('/sales/people');
		expect(b.viaHistory).toBe(false);
	});

	it('a_look_alike_origin_is_external', () => {
		const b = backLink({ parent, previous: 'https://portal.example.evil.test/sales/today', current: here, origin: ORIGIN });
		expect(b.viaHistory).toBe(false);
	});

	it('a_sign_in_page_or_the_api_is_not_a_place_to_go_back_to', () => {
		for (const p of ['/sign-in', '/sign-in?next=/x', '/api/sales/today', '/unsubscribe']) {
			expect(backLink({ parent, previous: ORIGIN + p, current: here, origin: ORIGIN }).viaHistory, p).toBe(false);
		}
	});

	it('the_same_page_is_not_a_place_to_go_back_to', () => {
		const b = backLink({ parent, previous: here, current: here, origin: ORIGIN });
		expect(b.viaHistory).toBe(false);
		expect(b.href).toBe('/sales/people');
	});

	it('an_unreadable_previous_goes_to_the_parent', () => {
		expect(backLink({ parent, previous: 'not a url', current: here, origin: ORIGIN }).viaHistory).toBe(false);
	});

	it('an_unnamed_parent_still_reads_as_back', () => {
		const b = backLink({ parent: { label: '', href: '/' }, previous: null, current: here, origin: ORIGIN });
		expect(b.label).toBe('Back');
	});
});

import { backAction, nextTrail, type Trail } from './back';

describe('nextTrail: what the tab remembers after each navigation', () => {
	const none: Trail = { previous: null, extra: 0 };
	const nav = (type: string, from: string | null, to: string) => ({ type, from: from && ORIGIN + from, to: ORIGIN + to });

	it('first_load_has_no_previous_page_so_back_goes_to_the_parent', () => {
		const t = nextTrail(none, nav('enter', null, '/sales/people/p1'));
		expect(t).toEqual(none);
		expect(backLink({ parent, previous: t.previous, current: here, origin: ORIGIN }).viaHistory).toBe(false);
	});

	it('a_link_to_another_page_remembers_where_it_came_from', () => {
		expect(nextTrail(none, nav('link', '/sales/today', '/sales/people/p1'))).toEqual({ previous: ORIGIN + '/sales/today', extra: 0 });
	});

	it('browser_back_or_forward_forgets_the_previous_page', () => {
		const t = nextTrail({ previous: ORIGIN + '/x', extra: 2 }, nav('popstate', '/a', '/b'));
		expect(t).toEqual(none);
	});

	it('a_change_on_the_same_page_keeps_the_previous_and_counts_the_extra_entry', () => {
		let t = nextTrail(none, nav('link', '/sales/today', '/sales/people/p1'));
		t = nextTrail(t, nav('goto', '/sales/people/p1', '/sales/people/p1?tab=calls'));
		t = nextTrail(t, nav('goto', '/sales/people/p1?tab=calls', '/sales/people/p1?tab=notes'));
		expect(t).toEqual({ previous: ORIGIN + '/sales/today', extra: 2 });
	});

	it('moving_to_another_page_starts_the_count_again', () => {
		const t = nextTrail({ previous: ORIGIN + '/x', extra: 3 }, nav('link', '/y', '/z'));
		expect(t).toEqual({ previous: ORIGIN + '/y', extra: 0 });
	});

	it('an_external_or_sign_in_previous_page_goes_to_the_parent', () => {
		for (const p of ['/sign-in', '/n/abc']) {
			const t = nextTrail(none, nav('link', p, '/sales/people/p1'));
			expect(backLink({ parent, previous: t.previous, current: here, origin: ORIGIN }).viaHistory, p).toBe(false);
		}
		const ext = nextTrail(none, { type: 'link', from: 'https://mail.example/x', to: here });
		expect(backLink({ parent, previous: ext.previous, current: here, origin: ORIGIN }).viaHistory).toBe(false);
	});

	it('a_notification_redirect_then_the_detail_page_goes_back_to_the_page_the_bell_was_on', () => {
		// The bell on Today opened /n/<id>, which redirected to the person: one navigation, from Today.
		const t = nextTrail(none, nav('link', '/sales/today', '/sales/people/p1'));
		expect(backLink({ parent, previous: t.previous, current: here, origin: ORIGIN })).toMatchObject({ href: '/sales/today', viaHistory: true });
	});
});

describe('backAction: how a click gets there', () => {
	it('steps_back_in_history_only_when_no_extra_entries_were_pushed_since', () => {
		expect(backAction(true, 0)).toBe('history');
		expect(backAction(true, 2)).toBe('goto');
		expect(backAction(false, 0)).toBe('link');
		expect(backAction(false, 3)).toBe('link');
	});
});
