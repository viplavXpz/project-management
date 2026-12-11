import { describe, expect, it } from 'vitest';
import { keyboardUp } from './keyboard';

describe("a phone's on-screen keyboard", () => {
	it('is up when the visual viewport is more than 150 px shorter than the window', () => {
		expect(keyboardUp(844, { height: 500, scale: 1 })).toBe(true);
		expect(keyboardUp(844, { height: 800, scale: 1 })).toBe(false);
	});
	it('is not a pinch zoom', () => {
		expect(keyboardUp(844, { height: 400, scale: 2 })).toBe(false);
	});
});
