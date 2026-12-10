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
