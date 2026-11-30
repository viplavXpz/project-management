import { describe, expect, it } from 'vitest';
import { afterSentence, beforeSentence, listNames } from './people-notices';

describe('people_notices', () => {
	it('names the projects before the change', () => {
		expect(beforeSentence({ display_name: 'Riya', projects_left_without_decider: ['Alpha', { name: 'Beta' }] })).toBe(
			'Riya is the last person who can confirm or decide for Alpha and Beta. Nobody at the client will be able to do that in the portal there, so the studio records their decisions instead.'
		);
		expect(beforeSentence({ display_name: 'Riya', projects_left_without_decider: [] })).toBeUndefined();
		expect(beforeSentence({ display_name: 'Riya' })).toBeUndefined();
	});

	it('names the projects after the change, once each', () => {
		expect(
			afterSentence([
				{ code: 'no_client_confirmer', projects: ['Alpha', 'Beta'] },
				{ code: 'no_client_confirmer', projects: ['Beta', 'Gamma'] },
				{ code: 'other', projects: ['Zed'] }
			])
		).toBe('Nobody at the client can confirm or decide in the portal now on Alpha, Beta and Gamma. Record their decisions in each project.');
		expect(afterSentence(undefined)).toBe('');
		expect(afterSentence([])).toBe('');
	});

	it('joins names', () => {
		expect(listNames(['A'])).toBe('A');
		expect(listNames(['A', 'B', 'C'])).toBe('A, B and C');
	});
});
