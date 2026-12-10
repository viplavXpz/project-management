import { describe, expect, it } from 'vitest';
import { move } from './order';

describe('ordering lists', () => {
	it('up_and_down_move_one_place_and_stop_at_the_ends', () => {
		expect(move(['a', 'b', 'c'], 1, -1)).toEqual(['b', 'a', 'c']);
		expect(move(['a', 'b', 'c'], 1, 1)).toEqual(['a', 'c', 'b']);
		expect(move(['a', 'b', 'c'], 0, -1)).toEqual(['a', 'b', 'c']);
		expect(move(['a', 'b', 'c'], 2, 1)).toEqual(['a', 'b', 'c']);
		expect(move(['a'], 0, 1)).toEqual(['a']);
	});
});
