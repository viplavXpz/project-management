import { describe, expect, it } from 'vitest';
import { BROCHURE_SETTINGS_HREF, brochureBlock } from './brochure';

describe('send brochure with nothing to send', () => {
	it('a rep sees the reason only', () => {
		expect(brochureBlock(false, false)).toEqual({ why: 'The brochure has no file yet', href: null });
	});
	it('whoever can fix it gets a link to the brochure', () => {
		expect(brochureBlock(false, true)?.href).toBe(BROCHURE_SETTINGS_HREF);
	});
	it('nothing is said when there is a brochure', () => {
		expect(brochureBlock(true, false)).toBeNull();
	});
});
