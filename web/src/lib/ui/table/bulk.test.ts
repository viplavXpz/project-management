import { describe, expect, it } from 'vitest';
import { bulkWords } from './bulk';

describe('the bulk bar buttons', () => {
	it('say what they do, with the words the field gives', () => {
		expect(bulkWords({ label: 'Status', actionLabel: 'Change status' })).toBe('Change status');
		expect(bulkWords({ label: 'Follow-up', actionLabel: 'Set follow-up' })).toBe('Set follow-up');
		expect(bulkWords({ label: 'Owner', actionLabel: 'Change owner' })).toBe('Change owner');
		expect(bulkWords({ label: 'List', actionLabel: 'Move to a list' })).toBe('Move to a list');
	});
	it('fall back to "Change" and the field in lower case, never a bare "Edit"', () => {
		expect(bulkWords({ label: 'Country' })).toBe('Change country');
	});
});
