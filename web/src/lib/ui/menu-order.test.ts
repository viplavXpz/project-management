import { describe, expect, it } from 'vitest';
import { moveEntries } from './menu-order';

describe('moveEntries: "Move up" and "Move down" in a row menu', () => {
	it('offers_both_in_the_middle_and_reports_the_direction', () => {
		const calls: number[] = [];
		const [up, down] = moveEntries(1, 3, (by) => calls.push(by));
		expect(up).toMatchObject({ label: 'Move up', disabled: false });
		expect(down).toMatchObject({ label: 'Move down', disabled: false });
		(up as { onselect: () => void }).onselect();
		(down as { onselect: () => void }).onselect();
		expect(calls).toEqual([-1, 1]);
	});

	it('the_first_cannot_go_up_and_the_last_cannot_go_down', () => {
		expect(moveEntries(0, 3, () => {})[0]).toMatchObject({ disabled: true });
		expect(moveEntries(2, 3, () => {})[1]).toMatchObject({ disabled: true });
		expect(moveEntries(0, 1, () => {}).map((e) => (e as { disabled: boolean }).disabled)).toEqual([true, true]);
	});
});
