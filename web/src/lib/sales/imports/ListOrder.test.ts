import { describe, expect, it } from 'vitest';
import { move, moveTo } from './order';

describe('ordering lists', () => {
	it('up_and_down_move_one_place_and_stop_at_the_ends', () => {
		expect(move(['a', 'b', 'c'], 1, -1)).toEqual(['b', 'a', 'c']);
		expect(move(['a', 'b', 'c'], 1, 1)).toEqual(['a', 'c', 'b']);
		expect(move(['a', 'b', 'c'], 0, -1)).toEqual(['a', 'b', 'c']);
		expect(move(['a', 'b', 'c'], 2, 1)).toEqual(['a', 'b', 'c']);
		expect(move(['a'], 0, 1)).toEqual(['a']);
	});

	it('a_drop_puts_the_list_where_it_was_dropped', () => {
		expect(moveTo(['a', 'b', 'c', 'd'], 0, 2)).toEqual(['b', 'c', 'a', 'd']);
		expect(moveTo(['a', 'b', 'c', 'd'], 3, 0)).toEqual(['d', 'a', 'b', 'c']);
		expect(moveTo(['a', 'b'], 1, 1)).toEqual(['a', 'b']);
		expect(moveTo(['a', 'b'], 5, 0)).toEqual(['a', 'b']);
	});
});
