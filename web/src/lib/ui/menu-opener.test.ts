import { describe, expect, it } from 'vitest';
import { menuOpener, noteMenuChoice } from './menu-opener';

/** An element as far as `menuOpener` reads it: whether it sits in a menu. */
const el = (inMenu: boolean) => ({ closest: (sel: string) => (inMenu && sel.includes('menu') ? {} : null) }) as unknown as Element;
const button = {} as HTMLElement;

describe('menuOpener', () => {
	it('gives the menu button for a window opened by a menu item just chosen', () => {
		noteMenuChoice(button, 1_000);
		expect(menuOpener(el(true), 1_500)).toBe(button);
		expect(menuOpener(null, 1_500)).toBe(button);
	});

	it('is nothing for a window opened from elsewhere, or long after', () => {
		noteMenuChoice(button, 1_000);
		expect(menuOpener(el(false), 1_500)).toBeNull();
		expect(menuOpener(el(true), 10_000)).toBeNull();
		noteMenuChoice(null);
		expect(menuOpener(el(true), 1_000)).toBeNull();
	});
});
