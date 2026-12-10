import { describe, expect, it } from 'vitest';
import { roleConfirm, teamMenu } from './team';

describe('giving a sales role', () => {
	it('giving_sales_lead_says_it_sees_everything', () => {
		const ask = roleConfirm('Asha', 'sales_rep', 'sales_lead');
		expect(ask?.title).toBe('Make Asha Sales lead?');
		expect(ask?.body).toContain('every sales record');
		expect(ask?.confirmLabel).toBe('Make Sales lead');
	});

	it('giving_sales_rep_and_taking_a_role_away_are_asked_too', () => {
		expect(roleConfirm('Asha', '', 'sales_rep')?.confirmLabel).toBe('Make Sales rep');
		const away = roleConfirm('Asha', 'sales_rep', '');
		expect(away?.title).toBe('Take away Asha’s sales role?');
		expect(away?.confirmLabel).toBe('Take it away');
	});

	it('the_same_role_asks_nothing', () => {
		expect(roleConfirm('Asha', 'sales_rep', 'sales_rep')).toBeNull();
		expect(roleConfirm('Asha', '', '')).toBeNull();
	});
});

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
