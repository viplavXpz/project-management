import { describe, expect, it } from 'vitest';
import {
	anonymousName,
	clearLockHref,
	exportHref,
	isErased,
	lockClearedText,
	redactNoteHref
} from './person-data';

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

	it('links the note removal and the lock clearing (gates C-12, P-2)', () => {
		expect(redactNoteHref('u1', 'n1')).toBe('/api/admin/people/u1/notes/n1/redact');
		expect(clearLockHref('u1')).toBe('/api/admin/people/u1/clear-sign-in-lock');
	});

	it('says whether there was a lock to clear', () => {
		expect(lockClearedText('Riya', 4)).toBe('Riya can sign in again: their wrong codes were cleared.');
		expect(lockClearedText('Riya', 0)).toBe('Riya had no wrong codes to clear.');
	});
});
