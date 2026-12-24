import { describe, expect, it } from 'vitest';
import { fieldChanges, fieldsDirty } from './person-fields';

const saved = { name: 'Anita Rao', job_title: '', time_zone: 'Asia/Kolkata', country: 'IN', do_not_contact: false, email_opt_out: false };

describe("the lead's Edit dialog", () => {
	it('sends only what changed, trimmed', () => {
		expect(fieldChanges({ ...saved, job_title: ' CMO ' }, saved)).toEqual({ job_title: 'CMO' });
		expect(fieldChanges({ ...saved, name: 'Anita Rao ' }, saved)).toEqual({});
	});
	it('never sends a time zone or a country taken away', () => {
		expect(fieldChanges({ ...saved, time_zone: '', country: '' }, saved)).toEqual({});
	});
	it('holds unsaved work once a detail or a contact switch changed (round 2, 24 Dec)', () => {
		expect(fieldsDirty(saved, saved)).toBe(false);
		expect(fieldsDirty({ ...saved, do_not_contact: true }, saved)).toBe(true);
		expect(fieldsDirty({ ...saved, job_title: 'CMO' }, saved)).toBe(true);
		// Typed back to what it was: nothing to lose.
		expect(fieldsDirty({ ...saved, job_title: ' ' }, saved)).toBe(false);
	});
});
