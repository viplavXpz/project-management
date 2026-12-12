import { describe, expect, it } from 'vitest';
import { columnTemplate, headingCells } from './list-columns';

describe('list columns', () => {
	it('template_has_one_track_per_column_in_the_row_order', () => {
		expect(columnTemplate({})).toBe('minmax(0, 1.3fr)');
		expect(columnTemplate({ date: true }, '9rem', '11rem')).toBe('minmax(0, 1.3fr) minmax(0, 11rem)');
		expect(columnTemplate({ detail: true, date: true })).toBe('minmax(0, 1.3fr) minmax(0, 1.6fr) minmax(0, 7.5rem)');
		expect(columnTemplate({ lead: true, detail: true, date: true, status: true, action: true, menu: true })).toBe(
			'var(--hit) minmax(0, 1.3fr) minmax(0, 1.6fr) minmax(0, 7.5rem) minmax(0, 9rem) minmax(0, 11rem) var(--hit)'
		);
	});

	it('status_width_is_the_rows_own', () => {
		expect(columnTemplate({ status: true }, '12rem')).toBe('minmax(0, 1.3fr) minmax(0, 12rem)');
	});

	it('heading_cells_follow_the_same_tracks_as_the_rows', () => {
		const columns = { name: 'Person', detail: 'Next step', status: 'Status', action: '', lead: true, menu: true };
		const cells = headingCells(columns);
		const tracks = columnTemplate({ lead: true, detail: true, status: true, action: true, menu: true }).split(/ (?=minmax|var)/);
		expect(cells.length).toBe(tracks.length);
		expect(cells.map((c) => c.label)).toEqual(['', 'Person', 'Next step', 'Status', '', '']);
	});

	it('next_is_a_text_column_between_the_detail_and_the_date', () => {
		expect(columnTemplate({ detail: true, next: true, date: true, status: true })).toBe('minmax(0, 1.3fr) minmax(0, 1.6fr) minmax(0, 1.3fr) minmax(0, 7.5rem) minmax(0, 9rem)');
		expect(headingCells({ name: 'Project', detail: 'Company', next: 'Next', date: 'Delivery', status: 'State' }).map((c) => c.label)).toEqual(['Project', 'Company', 'Next', 'Delivery', 'State']);
	});

	it('a_column_without_a_label_prop_has_no_cell', () => {
		expect(headingCells({ name: 'Name', date: 'Due' }).map((c) => c.key)).toEqual(['name', 'date']);
	});
});
