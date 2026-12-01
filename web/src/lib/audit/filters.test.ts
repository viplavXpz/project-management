import { describe, expect, it } from 'vitest';
import { NO_FILTERS, filtersFromParams, filtersToParams, isFiltered, toggleGroup } from './filters';

const ID = '0190f3a2-7b1c-7a55-9d3e-123456789abc';

describe('audit filters', () => {
	it('round-trips through the URL', () => {
		const f = {
			from: '2026-11-01',
			to: '2026-11-30',
			actor: ID,
			project: ID,
			groups: ['plans', 'schedule'],
			recorded: true,
			source: 'schedule'
		};
		const params = filtersToParams(f);
		expect(params.toString()).toBe(
			`from=2026-11-01&to=2026-11-30&actor=${ID}&project=${ID}&group=plans%2Cschedule&recorded=1&source=schedule`
		);
		expect(filtersFromParams(new URLSearchParams(params.toString()))).toEqual(f);
	});

	it('leaves empty filters out and reads an empty URL as no filters', () => {
		expect(filtersToParams(NO_FILTERS).toString()).toBe('');
		expect(filtersFromParams(new URLSearchParams(''))).toEqual(NO_FILTERS);
		expect(isFiltered(NO_FILTERS)).toBe(false);
		expect(isFiltered({ ...NO_FILTERS, recorded: true })).toBe(true);
	});

	it('drops anything malformed instead of passing it on', () => {
		const f = filtersFromParams(
			new URLSearchParams(
				'from=yesterday&to=2026-13-1&actor=not-an-id&project=%27%3B--&group=plans,bogus,plans&recorded=yes&source=a%20b'
			)
		);
		expect(f).toEqual({ ...NO_FILTERS, groups: ['plans'] });
	});

	it('opens pre-filtered from an alert link', () => {
		const f = filtersFromParams(new URLSearchParams('recorded=1&group=review&project=' + ID));
		expect(f.recorded).toBe(true);
		expect(f.groups).toEqual(['review']);
		expect(f.project).toBe(ID);
	});

	it('toggles group chips and keeps them in chip order', () => {
		let f = toggleGroup(NO_FILTERS, 'schedule');
		f = toggleGroup(f, 'plans');
		expect(f.groups).toEqual(['plans', 'schedule']);
		f = toggleGroup(f, 'schedule');
		expect(f.groups).toEqual(['plans']);
	});
});
