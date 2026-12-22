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

describe('the meeting reminders form at the server’s bounds', () => {
	const row = toRow(days);

	it('takes exactly what the server takes', () => {
		for (const ok of [
			{ unit: 'days', amount: 0 },
			{ unit: 'days', amount: 30 },
			{ unit: 'hours', amount: 1 },
			{ unit: 'hours', amount: 48 },
			{ unit: 'minutes', amount: 5 },
			{ unit: 'minutes', amount: 2880 }
		] as const)
			expect(rowProblem({ ...row, ...ok }), JSON.stringify(ok)).toBeNull();
		for (const bad of [
			{ unit: 'days', amount: -1 },
			{ unit: 'days', amount: 1.5 },
			{ unit: 'hours', amount: 0 },
			{ unit: 'hours', amount: 49 },
			{ unit: 'minutes', amount: 4 },
			{ unit: 'minutes', amount: 2881 },
			{ unit: 'days', amount: 1, time: '24:00' },
			{ unit: 'days', amount: 1, time: '9:00' },
			{ unit: 'days', amount: 1, time: '' }
		] as const)
			expect(rowProblem({ ...row, ...bad }), JSON.stringify(bad)).not.toBeNull();
	});

	it('sends hours as minutes and keeps the default template as none', () => {
		expect(fromRow({ ...row, unit: 'hours', amount: 2, template: '' })).toMatchObject({ when: { unit: 'minutes', minutes: 120 }, email_template_id: null });
		expect(toRow({ ...hour, when: { unit: 'minutes', minutes: 2880 } })).toMatchObject({ unit: 'hours', amount: 48 });
		expect(toRow({ ...days, when: { unit: 'days', days: 0, time: '09:00' } })).toMatchObject({ unit: 'days', amount: 0 });
	});

	it('says which template is missing', () => {
		expect(whatsappLine('missing')).toContain('missing');
	});
});
