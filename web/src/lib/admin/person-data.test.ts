import { describe, expect, it } from 'vitest';
import { anonymousName, exportHref, isErased } from './person-data';

describe('person data', () => {
	it('names the erased by side', () => {
		expect(anonymousName('client')).toBe('Former client member');
		expect(anonymousName('studio')).toBe('Former studio member');
	});

	it('tells erased people from deactivated ones', () => {
		expect(isErased({ status: 'deactivated', email: null, phone: null })).toBe(true);
		expect(isErased({ status: 'deactivated', email: 'a@b.in' })).toBe(false);
		expect(isErased({ status: 'active' })).toBe(false);
	});

	it('links the export', () => {
		expect(exportHref('0190d6a2-0000-7000-8000-000000000000')).toBe(
			'/api/admin/people/0190d6a2-0000-7000-8000-000000000000/data-export'
		);
	});
});
