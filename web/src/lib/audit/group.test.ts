import { describe, expect, it } from 'vitest';
import { changeWords, groupLabel, groupRows, searchText } from './group';
import type { AuditRowView } from './types';

type Over = Partial<Omit<AuditRowView, 'data'>> & { data?: Record<string, unknown> };
const row = (id: number, over: Over = {}): AuditRowView =>
	({ id, action: 'sales.owner_changed', actor: { id: 'u1', name: 'Lata Lead' }, at: '2026-12-12T18:21:05Z', data: { to: 'r1' }, target_type: 'sales_person', target_id: null, project: null, on_behalf: null, group: 'other', via_assistant: false, preview_of: null, ...over }) as unknown as AuditRowView;
const names = new Map([['r1', 'Ravi'], ['r2', 'Meera']]);

describe('audit rows grouped', () => {
	it('twenty moves by one person in one minute to one rep are one line', () => {
		const rows = Array.from({ length: 20 }, (_, i) => row(i));
		const groups = groupRows(rows);
		expect(groups).toHaveLength(1);
		expect(groupLabel('Moved sales leads to another rep', groups[0], names)).toBe('Moved 20 sales leads to Ravi');
	});
	it('a different minute, person, action or receiver starts a new group', () => {
		const groups = groupRows([row(1), row(2, { at: '2026-12-12T18:22:00Z' }), row(3, { data: { to: 'r2' } }), row(4, { actor: { id: 'u2', name: 'X' } as never }), row(5, { action: 'user.deactivated' })]);
		expect(groups).toHaveLength(5);
	});
	it('a recorded decision is never folded into another', () => {
		const a = row(1, { on_behalf: { note: 'x' } as never });
		expect(groupRows([a, row(2, { on_behalf: { note: 'y' } as never })])).toHaveLength(2);
	});
	it('a company move counts the people that moved; an unknown receiver says another rep', () => {
		const g = groupRows([row(1, { data: { to: 'zz', people: 7 } })]);
		expect(groupLabel('x', g[0], names)).toBe('Moved 7 sales leads to another rep');
	});
	it('names the rep whose calling setup changed', () => {
		const g = groupRows([row(1, { action: 'sales.calling_user_changed', target_id: 'r2', data: {} })]);
		expect(groupLabel('Changed a rep\'s calling setup', g[0], names)).toBe('Changed calling setup for Meera');
		expect(groupLabel('L', groupRows([row(1, { action: 'x', data: {} })])[0], names)).toBe('L');
	});
	it('says from and to for the AI helper when the entry kept the old values, and nothing when not', () => {
		const r = row(1, { action: 'assistant.settings_changed', data: { enabled: true, daily_messages: 150, monthly_tokens: 20000000, before: { enabled: true, daily_messages: 100, monthly_tokens: 20000000 } } });
		expect(changeWords(r)).toBe('messages a day from 100 to 150');
		expect(changeWords(row(2, { action: 'assistant.settings_changed', data: { enabled: false } }))).toBeNull();
		expect(changeWords(row(3))).toBeNull();
	});
	it('search looks in the line, the person, the project and the note', () => {
		const r = row(1, { project: { id: 'p', code: 'A', name: 'Kestrel' } as never, data: { note: 'Agreed by phone' } });
		const t = searchText('Moved sales leads', r);
		expect(t).toContain('lata lead');
		expect(t).toContain('kestrel');
		expect(t).toContain('agreed by phone');
	});
});
