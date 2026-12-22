import { describe, expect, it } from 'vitest';
import { BROCHURE_SETTINGS_HREF, emailBrochure } from './brochure';

describe('Email the brochure (review, 17 Dec)', () => {
	it('is ready only with the Brochure template that has its PDF', () => {
		expect(emailBrochure({ brochure_template_id: 't1' }, false)).toEqual({ ready: true, why: null, href: null });
	});

	it('is greyed with the reason when there is no PDF, a link for whoever can add it', () => {
		expect(emailBrochure({ brochure_template_id: null }, true)).toEqual({
			ready: false,
			why: 'Add the brochure PDF in Sales settings > Email templates',
			href: BROCHURE_SETTINGS_HREF
		});
		expect(emailBrochure({}, false)).toEqual({ ready: false, why: 'No brochure PDF yet. Ask the sales manager to add it.', href: null });
	});
});
