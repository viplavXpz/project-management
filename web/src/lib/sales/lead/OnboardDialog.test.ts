import { describe, expect, it } from 'vitest';
import { canSave, existingClient, existingText, preselected, readyToOnboard, requestBody } from './onboard';

const none = { existing_clients: [] };
const brightleaf = { existing_clients: [{ id: 'c1', name: 'Brightleaf' }] };

describe('the onboarding dialog', () => {
	it('offers the existing client with the same name', () => {
		expect(existingClient(none)).toBeNull();
		expect(existingClient(brightleaf)).toEqual({ id: 'c1', name: 'Brightleaf' });
		expect(existingText({ name: 'Brightleaf' })).toBe('Brightleaf is already a client. Use the existing client.');
	});

	it('cannot save without a project name or a contact', () => {
		expect(canSave({ projectName: '', contacts: ['p'], useExisting: false })).toBe(false);
		expect(canSave({ projectName: '   ', contacts: ['p'], useExisting: false })).toBe(false);
		expect(canSave({ projectName: 'Launch film', contacts: [], useExisting: false })).toBe(false);
		expect(canSave({ projectName: ' Launch film ', contacts: ['p'], useExisting: false })).toBe(true);
	});

	it('reuses the client only when it was chosen', () => {
		const s = { projectName: ' Launch film ', contacts: ['p1'], useExisting: false };
		expect(requestBody('co', s, brightleaf)).toEqual({ company_id: 'co', project_name: 'Launch film', contact_person_ids: ['p1'] });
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
