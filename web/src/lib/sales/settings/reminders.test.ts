import { describe, expect, it } from 'vitest';
import { fromRow, newRow, rowProblem, toRow, whatsappLine, type Reminder } from './reminders';

const hour: Reminder = { id: 'a', when: { unit: 'minutes', minutes: 60 }, whatsapp: true, email: false, email_template_id: null, on: true };
const days: Reminder = { id: 'b', when: { unit: 'days', days: 3, time: '10:00' }, whatsapp: true, email: true, email_template_id: 't1', on: false };

describe('the meeting reminders form', () => {
	it('shows whole hours as hours and sends what was read', () => {
		expect(toRow(hour)).toMatchObject({ unit: 'hours', amount: 1 });
		expect(toRow({ ...hour, when: { unit: 'minutes', minutes: 90 } })).toMatchObject({ unit: 'minutes', amount: 90 });
		expect(toRow(days)).toMatchObject({ unit: 'days', amount: 3, time: '10:00', template: 't1' });
		for (const r of [hour, days]) expect(fromRow(toRow(r))).toEqual(r);
	});

	it('says what is wrong before it is sent', () => {
		const row = toRow(days);
		expect(rowProblem(row)).toBeNull();
		expect(rowProblem({ ...row, amount: 31 })).toContain('0 to 30');
		expect(rowProblem({ ...row, amount: null })).toContain('whole number');
		expect(rowProblem({ ...row, unit: 'minutes', amount: 1 })).toContain('5 to 2880');
		expect(rowProblem({ ...row, whatsapp: false, email: false })).toContain('WhatsApp, email or both');
	});

	it('gives a new reminder its own id', () => {
		const a = newRow('t1', () => 0.1);
		const b = newRow('t1', () => 0.2);
		expect(a.id).not.toBe(b.id);
		expect(a.id).toMatch(/^r-[a-z0-9]+$/);
	});

	it('says when WhatsApp is still waiting', () => {
		expect(whatsappLine('ready')).toBe('');
		expect(whatsappLine('waiting')).toContain('Meta approves');
	});
});
