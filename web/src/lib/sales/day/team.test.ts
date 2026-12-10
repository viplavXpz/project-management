import { describe, expect, it } from 'vitest';
import { teamMenu } from './team';

describe('a team row menu', () => {
	const act = { cover: () => {}, move: () => {} };

	it('has_cover_move_and_open_their_day_in_that_order', () => {
		const items = teamMenu({ rep_id: 'abc', name: 'Ravi' }, act);
		expect(items.map((i) => ('label' in i ? i.label : i.type))).toEqual(['Cover for leave', 'Move their leads to…', 'Open their day']);
	});

	it('open_their_day_is_a_link_to_their_day', () => {
		const items = teamMenu({ rep_id: 'abc', name: 'Ravi' }, act);
		expect(items.find((i) => 'label' in i && i.label === 'Open their day')).toMatchObject({ href: '/sales/today?rep=abc' });
	});

	it('has_no_role_control_for_anyone', () => {
		const labels = teamMenu({ rep_id: 'abc', name: 'Ravi' }, act).map((i) => ('label' in i ? i.label : ''));
		expect(labels.join(' ')).not.toMatch(/role/i);
	});

	it('the_handlers_belong_to_the_row_chosen', () => {
		let seen = '';
		const items = teamMenu({ rep_id: 'abc', name: 'Ravi' }, { cover: (id) => (seen = `cover ${id}`), move: (id) => (seen = `move ${id}`) });
		const run = (label: string) => {
			const i = items.find((x) => 'label' in x && x.label === label);
			if (i && 'onselect' in i) i.onselect?.();
		};
		run('Cover for leave');
		expect(seen).toBe('cover abc');
		run('Move their leads to…');
		expect(seen).toBe('move abc');
	});
});
