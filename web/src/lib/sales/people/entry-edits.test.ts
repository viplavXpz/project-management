import { describe, expect, it } from 'vitest';
import { deleteQuestion, editableText, entryActions } from './entry-edits';
import type { TimelineItem } from './types';

const item = (over: Partial<TimelineItem>): TimelineItem => ({
	id: 'e1',
	at: '2026-12-14T10:00:00Z',
	actor_id: 'u1',
	actor_name: 'Ravi',
	kind: 'note',
	summary: 'Called, busy',
	data: {},
	ref_id: null,
	mine: true,
	...over
});

describe('what you may do with an entry', () => {
	it('your own note: edit and delete', () => {
		expect(entryActions(item({}))).toEqual({ editText: true, change: false, delete: true });
	});
	it('someone else’s entry: nothing', () => {
		expect(entryActions(item({ mine: false }))).toEqual({ editText: false, change: false, delete: false });
	});
	it('your latest phone outcome: everything; an older one: its note only', () => {
		expect(entryActions(item({ kind: 'call', can_undo: true, data: { source: 'phone' } }))).toEqual({ editText: true, change: true, delete: true });
		expect(entryActions(item({ kind: 'call', can_undo: false }))).toEqual({ editText: true, change: false, delete: false });
	});
	it('a browser call really rang: changed, never deleted', () => {
		expect(entryActions(item({ kind: 'call', can_undo: true, data: { source: 'browser' } })).delete).toBe(false);
	});
	it('an email, a meeting or a next action: nothing', () => {
		for (const kind of ['email', 'meeting', 'next_action'] as const) expect(entryActions(item({ kind })).editText).toBe(false);
	});
	it('the words and the question', () => {
		expect(editableText(item({ kind: 'call', data: { remark: 'No pickup' } }))).toBe('No pickup');
		expect(deleteQuestion(item({ kind: 'call' }))).toBe('Delete this outcome? The lead goes back to how it was before it.');
	});
});
