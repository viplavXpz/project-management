import { describe, expect, it } from 'vitest';
import { afterOnboard, canSave, missing, DIFFERENT_COMPANY, existingClient, existingText, ONBOARD_MESSAGES, preselected, readyToOnboard, requestBody, SAME_COMPANY } from './onboard';

const none = { existing_clients: [] };
const brightleaf = { existing_clients: [{ id: 'c1', name: 'Brightleaf' }] };

describe('the onboarding dialog', () => {
	it('offers the existing client with the same name', () => {
		expect(existingClient(none)).toBeNull();
		expect(existingClient(brightleaf)).toEqual({ id: 'c1', name: 'Brightleaf' });
		expect(existingText({ name: 'Brightleaf' })).toBe('A client called Brightleaf already exists.');
		expect(SAME_COMPANY).toBe('This is the same company');
		expect(DIFFERENT_COMPANY).toBe('It is a different company');
	});

	it('cannot save without a project name or a contact', () => {
		expect(canSave({ projectName: '', contacts: ['p'], useExisting: false })).toBe(false);
		expect(canSave({ projectName: '   ', contacts: ['p'], useExisting: false })).toBe(false);
		expect(canSave({ projectName: 'Launch film', contacts: [], useExisting: false })).toBe(false);
		expect(canSave({ projectName: ' Launch film ', contacts: ['p'], useExisting: false })).toBe(true);
	});

	it('needs an answer about a client of the same name before it saves', () => {
		const s = { projectName: 'Launch film', contacts: ['p'], useExisting: null };
		expect(canSave(s)).toBe(true);
		expect(canSave(s, true)).toBe(false);
		expect(canSave({ ...s, useExisting: true }, true)).toBe(true);
		expect(canSave({ ...s, useExisting: false }, true)).toBe(true);
	});

	it('says to rename when it is a different company, and where to go after', () => {
		expect(ONBOARD_MESSAGES.client_exists).toBe('Rename this company first, then onboard it.');
		expect(afterOnboard('c9')).toBe('/companies/c9');
	});

	it('merges into the client only when it was said to be the same company', () => {
		const s = { projectName: ' Launch film ', contacts: ['p1'], useExisting: false };
		expect(requestBody('co', s, brightleaf)).toEqual({ company_id: 'co', project_name: 'Launch film', contact_person_ids: ['p1'] });
		expect(requestBody('co', { ...s, useExisting: null }, brightleaf).use_client_company_id).toBeUndefined();
		expect(requestBody('co', { ...s, useExisting: true }, brightleaf).use_client_company_id).toBe('c1');
		expect(requestBody('co', { ...s, useExisting: true }, none).use_client_company_id).toBeUndefined();
	});

	it('ticks who is at DC or MS, or the only person', () => {
		expect(preselected([{ id: 'a', status: 'FU' }])).toEqual(['a']);
		expect(preselected([{ id: 'a', status: 'DC' }, { id: 'b', status: 'FU' }, { id: 'c', status: 'MS' }])).toEqual(['a', 'c']);
		expect(readyToOnboard([{ status: 'FU' }, { status: 'MS' }])).toBe(true);
		expect(readyToOnboard([{ status: 'FU' }])).toBe(false);
	});
});

describe('missing: what Mark onboarded says when pressed too soon (UI audit 23 Dec, no. 76)', () => {
	it('names the first thing missing, and nothing once it can be saved', () => {
		expect(missing({ projectName: ' ', contacts: ['p'], useExisting: null })).toBe('Name the project first.');
		expect(missing({ projectName: 'Hero', contacts: [], useExisting: null })).toBe('Tick at least one client contact.');
		expect(missing({ projectName: 'Hero', contacts: ['p'], useExisting: null }, true)).toBe('Say whether it is the same company.');
		expect(missing({ projectName: 'Hero', contacts: ['p'], useExisting: null })).toBeNull();
	});
});
